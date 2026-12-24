use reverie_context::{ContextEngine, database_status};
use rusqlite::{Connection, ErrorCode};
use std::{
    cell::Cell,
    fs,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const FIXTURE_ROOT: &str = "REVERIE_CONTEXT_CRASH_FIXTURE_ROOT";
const FIXTURE_POINT: &str = "REVERIE_CONTEXT_CRASH_FIXTURE_POINT";

#[test]
#[ignore = "only the parent crash test launches this helper"]
fn crash_worker() {
    let dir = std::path::PathBuf::from(std::env::var_os(FIXTURE_ROOT).expect("fixture root"));
    let database = dir.join("index.sqlite3");
    let mut engine = ContextEngine::open(&dir.join("project"), &database).unwrap();
    let probe = Connection::open(&database).unwrap();
    probe.busy_timeout(Duration::ZERO).unwrap();
    let checkpoint: usize = std::env::var(FIXTURE_POINT).unwrap().parse().unwrap();
    let locked_checkpoints = Cell::new(0);
    engine
        .index_with_cancel(false, &|| {
            match probe.execute_batch("BEGIN IMMEDIATE") {
                Ok(()) => probe.execute_batch("ROLLBACK").unwrap(),
                Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => {
                    let n = locked_checkpoints.get() + 1;
                    locked_checkpoints.set(n);
                    if n == checkpoint {
                        fs::write(dir.join("mid-transaction"), b"ready").unwrap();
                        thread::sleep(Duration::from_secs(30));
                        panic!("parent did not terminate its fixture worker");
                    }
                }
                Err(error) => panic!("unexpected lock probe result: {error}"),
            }
            false
        })
        .unwrap();
    panic!("worker committed without reaching the in-transaction checkpoint");
}

struct FixtureChild(Child);
impl Drop for FixtureChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn catalog_contents(database: &Path) -> Vec<(String, String)> {
    let conn = Connection::open(database).unwrap();
    assert_eq!(
        conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    conn.prepare("SELECT path, body FROM files ORDER BY path")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[test]
fn killed_worker_preserves_generation_and_can_retry() {
    // The first locked check is before removing a.txt. Kill the fixture after
    // that removal, after one replacement, and after both incoming documents.
    for checkpoint in 2..=4 {
        verify_crash_at(checkpoint);
    }
}

fn verify_crash_at(checkpoint: usize) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = root.join("project");
    fs::create_dir(&project).unwrap();
    let database = root.join("index.sqlite3");
    let text_old = "anchorold archived";
    let han_old = "\u{65e7}\u{6863}\u{661f}\u{56fe}\u{5b8c}\u{6574}";
    let han_new = "\u{65b0}\u{7248}\u{661f}\u{56fe}\u{66f4}\u{65b0}\u{5b8c}\u{6210}";
    fs::write(project.join("a.txt"), text_old).unwrap();
    fs::write(project.join("b.txt"), han_old).unwrap();
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    let rev = engine.index(false).unwrap()["revision"].as_i64().unwrap();
    let original = catalog_contents(&database);
    assert_eq!(original.len(), 2);
    drop(engine);

    fs::remove_file(project.join("a.txt")).unwrap();
    fs::write(project.join("b.txt"), han_new).unwrap();
    fs::write(project.join("c.txt"), "anchornew result").unwrap();
    let mut child = FixtureChild(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_worker", "--ignored", "--nocapture"])
            .env(FIXTURE_ROOT, root)
            .env(FIXTURE_POINT, checkpoint.to_string())
            .stdin(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !root.join("mid-transaction").is_file() {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "fixture exited before checkpoint"
        );
        assert!(
            Instant::now() < deadline,
            "fixture did not reach checkpoint {checkpoint}"
        );
        thread::sleep(Duration::from_millis(10));
    }
    // New readers must still see the complete committed generation before the crash.
    assert_eq!(database_status(&database).unwrap()["revision"], rev);
    assert_eq!(catalog_contents(&database), original);
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());

    assert_eq!(database_status(&database).unwrap()["revision"], rev);
    assert_eq!(catalog_contents(&database), original);
    let mut reopened = ContextEngine::open(&project, &database).unwrap();
    let retried = reopened.index(false).unwrap();
    assert_eq!(retried["revision"], rev + 1);
    assert_eq!(retried["removed"], 1);
    assert_eq!(retried["indexed"], 2);
    let hits = reopened.query("anchornew", 10, 12000).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].file_path, "c.txt");
    assert_eq!(hits[0].revision, rev + 1);
    assert!(reopened.query("anchorold", 10, 12000).unwrap().is_empty());
    assert_eq!(reopened.index(false).unwrap()["revision"], rev + 1);
    assert_eq!(
        catalog_contents(&database),
        vec![
            ("b.txt".into(), han_new.into()),
            ("c.txt".into(), "anchornew result".into()),
        ]
    );
}
