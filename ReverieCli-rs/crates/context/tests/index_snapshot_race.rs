use reverie_context::ContextEngine;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    fs,
    io::{Error, ErrorKind},
};

#[test]
fn stale_inventory_cannot_delete_a_concurrent_publication() {
    // Exercise an otherwise unchanged scan, a genuinely changed scan, and
    // cancellation at the same boundary. No sleeps or background watcher.
    for (edit_late, cancel_at_barrier) in [(false, false), (true, false), (false, true)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let early = root.join("a-early");
        fs::create_dir_all(&early).unwrap();
        fs::write(early.join("anchor.md"), "# Existing\n").unwrap();
        let late = root.join("z-late.md");
        fs::write(&late, "# Late start\n").unwrap();
        let db = dir.path().join("context.sqlite3");
        let mut older = ContextEngine::open(&root, &db).unwrap();
        assert_eq!(older.index(false).unwrap()["revision"], 1);
        let newer = RefCell::new(ContextEngine::open(&root, &db).unwrap());

        // Hold a real read snapshot across the independent writer commits.
        let reader = rusqlite::Connection::open(&db).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let revision = || {
            reader
                .query_row("SELECT revision FROM state", [], |row| row.get::<_, i64>(0))
                .unwrap()
        };
        assert_eq!(revision(), 1);
        if edit_late {
            fs::write(&late, "# Late changed\n").unwrap();
        }
        let added = early.join("published.md");
        let polls = Cell::new(0);
        let published = Cell::new(false);
        let result = older.index_with_cancel(false, &|| {
            polls.set(polls.get() + 1);
            // The ordered walk yields root, a-early, anchor.md, z-late.md.
            // At its fourth callback the early directory is exhausted.
            if polls.get() == 4 {
                fs::write(&added, "# Published section\nFresh writes survive.\n").unwrap();
                let before_retry = newer.borrow_mut().index(false).unwrap();
                assert_eq!(before_retry["revision"], 2);
                assert_eq!(before_retry["indexed"], if edit_late { 2 } else { 1 });
                assert_eq!(revision(), 1);
                published.set(true);
                return cancel_at_barrier;
            }
            false
        });
        assert!(published.get());
        assert!(added.is_file());
        assert_eq!(revision(), 1, "open reader must keep its snapshot");
        reader.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            revision(),
            2,
            "older inventory must not publish a false removal"
        );
        assert_eq!(
            older.paths("a-early/published", 10).unwrap(),
            ["a-early/published.md"]
        );
        let failure = result.unwrap_err();
        if cancel_at_barrier {
            assert!(failure.to_string().contains("cancelled"), "{failure}");
        } else {
            let failure = failure.downcast_ref::<Error>().expect("typed interruption");
            assert_eq!(failure.kind(), ErrorKind::Interrupted);
        }

        // An explicit retry sees both real files without undoing publication.
        let retry = older.index(false).unwrap();
        assert_eq!(retry["revision"], 2);
        assert_eq!(retry["removed"], 0);
        drop(older);
        let cold = ContextEngine::from_database(&db).unwrap();
        let section = cold
            .lookup(&json!({
                "query_type":"file","query":"a-early/published.md#published-section"
            }))
            .unwrap();
        assert_eq!(section["revision"], 2);
        assert_eq!(
            section["evidence"][0]["content"],
            "# Published section\nFresh writes survive."
        );
    }
}
