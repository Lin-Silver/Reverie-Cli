use super::*;
use std::{fs, path::PathBuf};

fn database(app: &Path, relative: &str) -> PathBuf {
    let data = app.join(relative);
    fs::create_dir_all(&data).unwrap();
    let db = data.join("conversations.sqlite3");
    fs::write(&db, b"unchanged").unwrap();
    db
}

fn seed(db: &Path, id: &str, session: &str, time: &str) -> PathBuf {
    let dir = db.parent().unwrap().join("checkpoints").join(id);
    fs::create_dir_all(&dir).unwrap();
    let meta = json!({"id":id,"session_id":session,"created_at":time,"message_count":1,
        "description":"Before question: private data...", "file_checkpoints":[]});
    fs::write(
        dir.join("meta.json"),
        serde_json::to_vec_pretty(&meta).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("messages.json"),
        br#"[{"role":"user","content":"private source"}]"#,
    )
    .unwrap();
    dir
}

const EARLY: &str = "2026-01-01T09:04:05";
const LATE: &str = "2026-01-01T09:04:05.023401";

#[test]
fn diagnostics_are_read_only_ordered_and_isolated_by_database_and_session() {
    let app = tempfile::tempdir().unwrap();
    let db = database(app.path(), ".reverie/projects/first");
    assert_eq!(inspect(app.path(), &db, "one"), None);
    assert!(!db.parent().unwrap().join("checkpoints").exists());
    let original = seed(&db, "aabbccdd", "one", EARLY);
    seed(&db, "fedcba98", "one", LATE);
    seed(&db, "deadbeef", "two", LATE);
    for relative in [".reverie/projects/second", ".reverie/aio"] {
        let other = database(app.path(), relative);
        seed(&other, "12121212", "one", LATE);
        let isolated = inspect(app.path(), &other, "one").unwrap();
        assert_eq!(isolated["checkpoints"].as_array().unwrap().len(), 1);
        assert_eq!(isolated["checkpoints"][0]["id"], "12121212");
    }
    assert_eq!(inspect(app.path(), &db, "missing"), None);
    assert_eq!(inspect(app.path(), &db, ""), None);
    let meta = fs::read(original.join("meta.json")).unwrap();
    let messages = fs::read(original.join("messages.json")).unwrap();
    let result = inspect(app.path(), &db, "one").unwrap();
    assert_eq!(inspect(app.path(), &db, "one").unwrap(), result);
    assert_eq!(result["session_id"], "one");
    assert_eq!(result["recoverable"], false);
    assert_eq!(result["truncated"], false);
    let records = result["checkpoints"].as_array().unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["id"], "fedcba98");
    assert_eq!(records[1]["id"], "aabbccdd");
    assert_eq!(
        records[1]["source_sha256"],
        json!({"meta":digest(&meta), "messages":digest(&messages)})
    );
    assert_eq!(
        records[1]["diagnostics"],
        json!([
            "legacy_operation_chain_unverified",
            "legacy_file_association_missing"
        ])
    );
    assert!(records.iter().all(|row| row["recoverable"] == false));
    for private in ["private", "deadbeef", "12121212", "conversations.sqlite3"] {
        assert!(!result.to_string().contains(private));
    }
    assert_eq!(fs::read(&db).unwrap(), b"unchanged");
    assert_eq!(fs::read(original.join("meta.json")).unwrap(), meta);
    assert_eq!(fs::read(original.join("messages.json")).unwrap(), messages);
    assert!(!app.path().join(".reverie/recovery").exists());
}

#[test]
fn missing_invalid_oversize_and_unassociated_records_cannot_grant_rollback() {
    let app = tempfile::tempdir().unwrap();
    let db = database(app.path(), ".reverie/projects/fixture");
    let dir = seed(&db, "1234abcd", "one", EARLY);
    let messages = dir.join("messages.json");
    let meta = dir.join("meta.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    value["file_checkpoints"] = json!(["../../never-read.before"]);
    fs::write(&meta, value.to_string()).unwrap();
    let verify = |code: &str| {
        let result = inspect(app.path(), &db, "one").unwrap();
        let checkpoint = &result["checkpoints"][0];
        assert_eq!(checkpoint["recoverable"], false);
        assert_eq!(
            checkpoint["diagnostics"],
            json!([
                "legacy_operation_chain_unverified",
                "legacy_file_snapshots_unverified",
                code
            ])
        );
        assert!(!result.to_string().contains("never-read"));
    };
    fs::write(&messages, "[]").unwrap();
    verify("legacy_message_count_mismatch");
    for invalid in ["{", "{}", "[null]", r#"[{"role":" "}]"#] {
        fs::write(&messages, invalid).unwrap();
        verify("legacy_messages_invalid");
    }
    fs::File::create(&messages)
        .unwrap()
        .set_len(MESSAGES_LIMIT + 1)
        .unwrap();
    verify("legacy_messages_oversize");
    fs::remove_file(&messages).unwrap();
    verify("legacy_messages_missing");
    let other = app.path().join("private");
    fs::write(&other, b"sensitive").unwrap();
    fs::hard_link(&other, &messages).unwrap();
    verify("legacy_messages_unsafe");
    assert_eq!(fs::read(&other).unwrap(), b"sensitive");
    value["id"] = json!("ffffffff");
    fs::write(&meta, value.to_string()).unwrap();
    assert_eq!(inspect(app.path(), &db, "one"), None);
    fs::write(&meta, "invalid").unwrap();
    assert_eq!(inspect(app.path(), &db, "one"), None);
}

#[test]
fn unrelated_roots_and_links_are_never_traversed() {
    let app = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let redirected = database(other.path(), ".reverie/projects/fixture");
    seed(&redirected, "87654321", "one", EARLY);
    let resolved = redirected.canonicalize().unwrap();
    assert!(inspect(other.path(), &resolved, "one").is_some());
    assert_eq!(inspect(app.path(), &resolved, "one"), None);
    let outside = database(app.path(), "outside");
    seed(&outside, "ab12cd34", "one", EARLY);
    assert_eq!(inspect(app.path(), &outside, "one"), None);
    let db = database(app.path(), ".reverie/projects/fixture");
    let checkpoints = db.parent().unwrap().join("checkpoints");
    let target = outside.parent().unwrap().join("checkpoints");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &checkpoints).unwrap();
    #[cfg(windows)]
    {
        // cmd.exe parses the forward slashes in the fixture path as switches.
        let status = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(checkpoints.components().collect::<PathBuf>())
            .arg(target.components().collect::<PathBuf>())
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
        assert_eq!(
            checkpoints.canonicalize().unwrap(),
            target.canonicalize().unwrap()
        );
    }
    assert_eq!(inspect(app.path(), &db, "one"), None);
}

#[test]
fn budget_limits_and_sdk_view_cap_are_explicit() {
    let app = tempfile::tempdir().unwrap();
    let db = database(app.path(), ".reverie/projects/fixture");
    for index in 0..=REPORT_LIMIT {
        seed(&db, &format!("{index:08x}"), "one", EARLY);
    }
    let result = inspect(app.path(), &db, "one").unwrap();
    assert_eq!(result["truncated"], true);
    assert_eq!(
        result["checkpoints"].as_array().unwrap().len(),
        REPORT_LIMIT
    );
    assert_eq!(result["checkpoints"][0]["id"], "00000000");
    let root = checkpoint_root(app.path(), &db).unwrap();
    let dir = directory(&root, Path::new("00000000")).unwrap();
    assert_eq!(
        read_record(&dir, "meta.json", META_LIMIT, &mut 1),
        Err("budget")
    );
}
