use reverie_core::memory::{MemoryIndexer, MemoryOs};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

fn fixture() -> (PathBuf, PathBuf, PathBuf, MemoryIndexer) {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/history-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("项目");
    let data = root.join("data");
    fs::create_dir_all(&project).unwrap();
    let index = MemoryIndexer::new(&data, &project).unwrap();
    #[cfg(windows)]
    assert!(
        index.database_path.to_string_lossy().starts_with("\\\\?\\"),
        "Windows history storage retains the filesystem's extended canonical path"
    );
    (root, project, data, index)
}

fn contents(result: &Value) -> String {
    serde_json::to_string(result).unwrap()
}

#[test]
fn history_revision_and_cached_sources_share_one_read_snapshot_during_wal_rebuild() {
    let (_, project, data, index) = fixture();
    let sources = ["first", "second"].map(|id| {
        index.snapshot(
            id,
            1,
            "2026-12-05T00:00:00Z",
            (0..if id == "first" { 1 } else { 2 })
                .map(|number| json!({"role":"user","content":format!("Verified {id} renderer source {number}.")}))
                .collect(),
        )
    });
    index.rebuild(&sources[..1], 0, &|| false).unwrap();
    // Exercise overlapping SQLite snapshots without DELETE-journal writer starvation.
    // This changes only this fixture, not the product's journal-mode contract.
    let database = rusqlite::Connection::open(&index.database_path).unwrap();
    let mode: String = database
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // Attach the keeper to WAL before writers begin; the mode pragma alone
    // still allows last-writer cleanup to race newly opened readers.
    let initial_revision: String = database
        .query_row(
            "SELECT value FROM history_meta WHERE key='revision'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(initial_revision, "1");
    let writer_sources = sources.clone();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let writer_barrier = barrier.clone();
    let writer = std::thread::spawn(move || {
        let writer = MemoryIndexer::new(&data, &project).unwrap();
        writer_barrier.wait();
        for current in 1..=128 {
            writer
                .rebuild(
                    std::slice::from_ref(&writer_sources[current as usize % 2]),
                    current,
                    &|| false,
                )
                .unwrap();
        }
    });
    barrier.wait();
    let mut mismatches = Vec::new();
    let mut reads = 0;
    while !writer.is_finished() || reads == 0 {
        let result = index
            .query(&sources, "renderer", 8, 2000, &[], &|| false)
            .unwrap();
        let revision = result["revision"].as_u64().unwrap();
        let missing = &result["diagnostics"]["unindexed_sessions"];
        let expected = json!([if revision % 2 == 1 { "second" } else { "first" }]);
        if missing != &expected {
            mismatches.push(json!({"revision":revision,"missing":missing,"expected":expected}));
        }
        let status = index.status().unwrap();
        let revision = status["revision"].as_u64().unwrap();
        let expected_count = if revision % 2 == 1 { 1 } else { 2 };
        if status["fragments"] != expected_count {
            mismatches.push(json!({"status":status,"expected_fragments":expected_count}));
        }
        reads += 1;
    }
    writer.join().unwrap();
    drop(database);
    assert!(
        mismatches.is_empty(),
        "mixed cache generations over {reads} reads: {mismatches:?}"
    );
}

#[test]
fn history_busy_index_is_explicit_and_the_previous_generation_survives() {
    let (_, _, _, index) = fixture();
    let source = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"Committed renderer source."})],
    );
    index
        .rebuild(std::slice::from_ref(&source), 0, &|| false)
        .unwrap();
    let writer = rusqlite::Connection::open(&index.database_path).unwrap();
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let error = index
        .query(
            std::slice::from_ref(&source),
            "renderer",
            8,
            2000,
            &[],
            &|| false,
        )
        .unwrap_err();
    let error = error.downcast_ref::<rusqlite::Error>().unwrap();
    assert_eq!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy)
    );
    writer.execute_batch("ROLLBACK").unwrap();
    assert_eq!(index.status().unwrap()["revision"], 1);
    let result = index
        .query(&[source], "renderer", 8, 2000, &[], &|| false)
        .unwrap();
    assert_eq!(result["cache_status"], "ready");
    assert_eq!(
        result["fragments"][0]["content"],
        "Committed renderer source."
    );
}

#[test]
fn history_fallback_excludes_corrected_soft_deleted_and_hard_deleted_original_sources_after_restart()
 {
    let (_, project, data, index) = fixture();
    let memory = MemoryOs::open(&data, &project).unwrap();
    let removed = [
        "Obsolete copper rendering route.",
        "Retired violet storage route.",
        "Erased silver transport route.",
    ];
    let mut ids = Vec::new();
    for content in removed {
        let item = memory
            .manage(
                &json!({"action":"remember","content":content}),
                "s1",
                &|| false,
            )
            .unwrap();
        ids.push(item["memory"]["id"].as_str().unwrap().to_owned());
    }
    memory.manage(&json!({"action":"correct","memory_id":ids[0],"content":"Current golden rendering route."}), "s1", &||false).unwrap();
    memory
        .manage(
            &json!({"action":"delete","memory_id":ids[1]}),
            "s1",
            &|| false,
        )
        .unwrap();
    memory
        .manage(
            &json!({"action":"delete","memory_id":ids[2],"hard":true}),
            "s1",
            &|| false,
        )
        .unwrap();
    drop(memory);
    let memory = MemoryOs::open_existing(&data, &project).unwrap().unwrap();
    let source = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        removed
            .into_iter()
            .chain(["Unrelated amber route stays searchable."])
            .map(|content| json!({"role":"user","content":content}))
            .collect(),
    );
    let result = memory
        .query_session_history(
            &json!({"query":"route","limit":20,"max_tokens":3000}),
            "s1",
            &index,
            &[source],
            &|| false,
        )
        .unwrap();
    let text = contents(&result);
    for old in removed {
        assert!(
            !text.contains(old),
            "ineffective memory source reappeared: {old}"
        );
    }
    assert!(text.contains("Unrelated amber route stays searchable."));
    let db = rusqlite::Connection::open_with_flags(
        &memory.store.database_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let erased: i64 = db
        .query_row(
            "SELECT count(*) FROM memories WHERE id=?1",
            [&ids[2]],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(erased, 0);
    let raw: i64 = db.query_row("SELECT count(*) FROM memory_events WHERE payload LIKE '%Erased silver transport route.%'",[],|row|row.get(0)).unwrap();
    assert_eq!(
        raw, 1,
        "original source event must remain while derived history is suppressed"
    );
}

#[test]
fn history_fallback_rejects_foreign_index_cancel_and_invalid_fields_without_creating_a_cache() {
    let (_, project, data, index) = fixture();
    let memory = MemoryOs::open(&data, &project).unwrap();
    let other_project = project.with_file_name("other");
    fs::create_dir(&other_project).unwrap();
    let other = MemoryIndexer::new(&data, &other_project).unwrap();
    assert!(
        memory
            .query_session_history(&json!({"query":"route"}), "s1", &other, &[], &|| false)
            .is_err()
    );
    assert!(
        memory
            .query_session_history(&json!({"query":"route"}), "s1", &index, &[], &|| true)
            .is_err()
    );
    for invalid in [
        json!({"query":"route","limit":0}),
        json!({"query":"route","max_tokens":"1000"}),
        json!({"query":null}),
    ] {
        assert!(
            memory
                .query_session_history(&invalid, "s1", &index, &[], &|| false)
                .is_err()
        );
    }
    assert!(!index.database_path.exists());
}

#[test]
fn history_fallback_refuses_unverifiable_preexisting_hard_delete_instead_of_resurrecting_unknown_content()
 {
    let (_, project, data, index) = fixture();
    let memory = MemoryOs::open(&data, &project).unwrap();
    let connection = rusqlite::Connection::open(&memory.store.database_path).unwrap();
    connection.execute("INSERT INTO memory_tombstones(id,deleted_at) VALUES('old-erased-memory','2026-12-05T00:00:00Z')",[]).unwrap();
    let source = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"Unknown original archive content."})],
    );
    let result = memory.query_session_history(
        &json!({"query":"archive"}),
        "s1",
        &index,
        &[source],
        &|| false,
    );
    assert!(
        result.is_err(),
        "missing source linkage cannot be treated as permission to re-inject old content"
    );
    assert!(!index.database_path.exists());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM memory_tombstones", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

fn with_record_identities(
    snapshot: &reverie_core::memory::HistorySnapshot,
    identities: Value,
) -> reverie_core::memory::HistorySnapshot {
    let mut value = serde_json::to_value(snapshot).unwrap();
    value["record_identities"] = identities;
    serde_json::from_value(value).unwrap()
}

#[test]
fn history_preserves_original_record_identity_separately_from_projected_message_digest() {
    let (_, _, _, index) = fixture();
    let original = index.snapshot(
        "s1",
        4,
        "2026-12-05T00:00:00Z",
        vec![
            json!({"role":"system","content":"excluded"}),
            json!({"role":"tool","name":"mcp_fixture","content":"Public projected Vulkan result."}),
        ],
    );
    let raw_digest = "a".repeat(64);
    let source = with_record_identities(
        &original,
        json!([
            {"record_id":"row-system","sequence":0,"digest":"b".repeat(64)},
            {"record_id":"row-tool","sequence":7,"digest":raw_digest},
        ]),
    );
    let result = index
        .query(&[source], "Vulkan", 8, 2000, &[], &|| false)
        .unwrap();
    let fragment = &result["fragments"][0];
    assert_eq!(fragment["source_record_id"], "row-tool");
    assert_eq!(fragment["source_record_sequence"], 7);
    assert_eq!(fragment["source_record_digest"], raw_digest);
    assert_eq!(fragment["message_index"], 1);
    assert_ne!(fragment["message_sha256"], raw_digest);
    assert_eq!(fragment["model_message_sha256"], fragment["message_sha256"]);
    assert_eq!(
        fragment["message_identity_kind"],
        "host_bound_original_record"
    );
}

#[test]
fn history_rejects_misaligned_duplicate_reordered_and_invalid_original_record_identities() {
    let (_, _, data, index) = fixture();
    let original = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![
            json!({"role":"user","content":"Vulkan renderer."}),
            json!({"role":"assistant","content":"Vulkan result."}),
        ],
    );
    let first = json!({"record_id":"row-1","sequence":0,"digest":"a".repeat(64)});
    let second = json!({"record_id":"row-2","sequence":3,"digest":"b".repeat(64)});
    let mut duplicate = second.clone();
    duplicate["record_id"] = first["record_id"].clone();
    let mut reordered = second.clone();
    reordered["sequence"] = json!(0);
    let mut invalid = second.clone();
    invalid["digest"] = json!("not-a-digest");
    let mut negative = first.clone();
    negative["sequence"] = json!(-1);
    for identities in [
        json!([first.clone()]),
        json!([first.clone(), duplicate]),
        json!([first.clone(), reordered]),
        json!([first.clone(), invalid]),
        json!([negative, second]),
    ] {
        let snapshot = with_record_identities(&original, identities);
        assert!(
            index
                .query(
                    std::slice::from_ref(&snapshot),
                    "Vulkan",
                    8,
                    2000,
                    &[],
                    &|| false
                )
                .is_err()
        );
        assert!(index.rebuild(&[snapshot], 0, &|| false).is_err());
        assert!(
            !data.exists(),
            "invalid source identity must fail before any write"
        );
    }
}

#[test]
fn history_legacy_snapshot_identity_remains_explicit_and_raw_record_change_invalidates_cache() {
    let (_, _, _, index) = fixture();
    let original = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"Vulkan renderer."})],
    );
    let result = index
        .query(
            std::slice::from_ref(&original),
            "Vulkan",
            8,
            2000,
            &[],
            &|| false,
        )
        .unwrap();
    assert_eq!(
        result["fragments"][0]["message_identity_kind"],
        "snapshot_message"
    );
    assert!(result["fragments"][0]["source_record_id"].is_null());
    let first = with_record_identities(
        &original,
        json!([
            {"record_id":"row-1","sequence":2,"digest":"a".repeat(64)},
        ]),
    );
    index.rebuild(&[first], 0, &|| false).unwrap();
    let changed = with_record_identities(
        &original,
        json!([
            {"record_id":"row-1","sequence":2,"digest":"b".repeat(64)},
        ]),
    );
    let result = index
        .query(&[changed], "Vulkan", 8, 2000, &[], &|| false)
        .unwrap();
    assert_eq!(result["cache_status"], "stale");
    assert_eq!(result["diagnostics"]["stale_sessions"], json!(["s1"]));
    assert_eq!(
        result["fragments"][0]["source_record_digest"],
        "b".repeat(64)
    );
    assert_eq!(index.status().unwrap()["revision"], 1);
}

#[test]
fn history_read_and_pre_cancel_never_initialize_or_migrate_storage() {
    let (_, _, data, index) = fixture();
    assert_eq!(index.status().unwrap()["status"], "missing");
    let source = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"Remember the Vulkan rendering interface."})],
    );
    let result = index
        .query(
            std::slice::from_ref(&source),
            "Vulkan",
            8,
            1200,
            &[],
            &|| false,
        )
        .unwrap();
    assert_eq!(result["status"], "ready");
    assert_eq!(result["cache_status"], "missing");
    assert_eq!(result["fragments"].as_array().unwrap().len(), 1);
    assert!(!data.exists());
    assert!(index.rebuild(&[source], 0, &|| true).is_err());
    assert!(!data.exists());
}

#[test]
fn history_rebuild_and_backup_support_windows_sqlite_paths_beyond_max_path() {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/history-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let base = root;
    let desired_data_length = 218usize;
    let component_length =
        desired_data_length.saturating_sub(base.to_string_lossy().chars().count() + 1);
    assert!(
        (1..=240).contains(&component_length),
        "Choose an isolated base path which permits a MAX_PATH boundary fixture: base={}",
        base.display()
    );
    let data = base.join("d".repeat(component_length));
    fs::create_dir_all(&data).unwrap();
    let index = MemoryIndexer::new(&data, &project).unwrap();
    assert!(index.database_path.to_string_lossy().chars().count() < 260);
    let source=index.snapshot("long-path",1,"2026-12-05T00:00:00Z",vec![json!({"role":"user","content":"Retain the renderer history across a Windows MAX_PATH boundary fixture."})]);
    let first = index
        .rebuild(std::slice::from_ref(&source), 0, &|| false)
        .unwrap();
    assert_eq!(first["revision"], 1);
    #[cfg(windows)]
    assert!(
        index.database_path.to_string_lossy().starts_with("\\\\?\\"),
        "Windows SQLite files need the same extended canonical path used by the project MemoryStore"
    );
    let second = index.rebuild(&[source], 1, &|| false).unwrap();
    assert_eq!(second["revision"], 2);
    let backup = second["backup_path"].as_str().unwrap();
    assert!(
        backup.chars().count() > 260,
        "the fixture must exercise the extended backup path too: {backup}"
    );
    let backup_db =
        rusqlite::Connection::open_with_flags(backup, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    assert_eq!(
        backup_db
            .query_row(
                "SELECT value FROM history_meta WHERE key='revision'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "1"
    );
    drop(backup_db);
    let readback=index.snapshot("long-path",1,"2026-12-05T00:00:00Z",vec![json!({"role":"user","content":"Retain the renderer history across a Windows MAX_PATH boundary fixture."})]);
    let result = index
        .query(
            std::slice::from_ref(&readback),
            "renderer",
            8,
            2000,
            &[],
            &|| false,
        )
        .unwrap();
    assert_eq!(result["cache_status"], "ready");
}

#[test]
fn history_rebuild_is_source_bound_redacted_backed_up_and_restart_readable() {
    let (_, project, data, index) = fixture();
    fs::create_dir_all(data.join("indexes")).unwrap();
    let legacy = b"original unrelated legacy cache\r\n";
    fs::write(data.join("indexes/memory_fragments.jsonl"), legacy).unwrap();
    let source = index.snapshot("s1", 3, "2026-12-05T00:00:00Z", vec![json!({"id":"m1","role":"Reverie","content":"Use RenderGraph for Vulkan. sk-abcdefghijklmnopqrstuvwx","tool_calls":[{"function":{"name":"read_file"}}]})]);
    let first = index
        .rebuild(std::slice::from_ref(&source), 0, &|| false)
        .unwrap();
    assert_eq!(first["revision"], 1);
    assert_eq!(first["fragments"], 1);
    let restarted = MemoryIndexer::new(&data, &project).unwrap();
    let result = restarted
        .query(
            std::slice::from_ref(&source),
            "RenderGraph",
            8,
            1200,
            &[],
            &|| false,
        )
        .unwrap();
    let fragment = &result["fragments"][0];
    assert_eq!(fragment["source_kind"], "session_history");
    assert_eq!(fragment["session_id"], "s1");
    assert_eq!(fragment["message_index"], 0);
    assert_eq!(fragment["message_id"], "m1");
    assert_eq!(fragment["session_revision"], 3);
    assert_eq!(fragment["role"], "assistant");
    assert_eq!(fragment["source_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(fragment["fragment_sha256"].as_str().unwrap().len(), 64);
    assert!(contents(&result).contains("[REDACTED]"));
    assert!(!contents(&result).contains("sk-abcdefghijklmnopqrstuvwx"));
    assert_eq!(fragment["tool_calls"], json!(["read_file"]));
    let second = restarted.rebuild(&[source], 1, &|| false).unwrap();
    assert_eq!(second["revision"], 2);
    let backup = second["backup_path"].as_str().unwrap();
    let conn =
        rusqlite::Connection::open_with_flags(backup, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT value FROM history_meta WHERE key='revision'",
            [],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "1"
    );
    assert_eq!(
        fs::read(data.join("indexes/memory_fragments.jsonl")).unwrap(),
        legacy
    );
    let conn = rusqlite::Connection::open_with_flags(
        &index.database_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let stored: String = conn
        .query_row("SELECT payload FROM history_fragments LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(!stored.contains("sk-abcdefghijklmnopqrstuvwx"));
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM history_fts WHERE history_fts MATCH 'rendergraph'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[test]
fn history_queries_refresh_changed_sources_and_drop_deleted_sessions_without_writing() {
    let (_, _, _, index) = fixture();
    let old = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"The old renderer uses Vulkan."})],
    );
    index
        .rebuild(std::slice::from_ref(&old), 0, &|| false)
        .unwrap();
    // Same native revision and metadata still requires a source-content digest check.
    let mut changed = old;
    changed.messages[0]["content"] = json!("The current renderer uses Direct3D.");
    let result = index
        .query(&[changed], "renderer", 8, 1200, &[], &|| false)
        .unwrap();
    assert!(contents(&result).contains("Direct3D"));
    assert!(!contents(&result).contains("Vulkan"));
    assert_eq!(index.status().unwrap()["revision"], 1);
    let deleted = index
        .query(&[], "renderer", 8, 1200, &[], &|| false)
        .unwrap();
    assert_eq!(deleted["fragments"], json!([]));
    assert_eq!(deleted["auto_memory"], json!([]));
    assert_eq!(index.status().unwrap()["revision"], 1);
}

#[test]
fn history_scope_and_memory_tombstones_do_not_leak_or_resurrect() {
    let (_, _, _, index) = fixture();
    let source = index.snapshot(
        "s1",
        4,
        "2026-12-05T00:00:00Z",
        vec![
            json!({"role":"system","content":"PRIVATE_SYSTEM_FACT"}),
            json!({"role":"tool","name":"memory_manager","content":"OLD_TOOL_MEMORY"}),
            json!({"role":"tool","name":"codebase-retrieval","content":"OLD_CODE_MEMORY"}),
            json!({"role":"user","content":"Keep the old preferred Vulkan renderer."}),
            json!({"role":"user","content":"The active renderer uses Direct3D."}),
        ],
    );
    let result = index
        .query(
            std::slice::from_ref(&source),
            "renderer",
            8,
            1500,
            &["old preferred Vulkan".into()],
            &|| false,
        )
        .unwrap();
    let text = contents(&result);
    for rejected in [
        "PRIVATE_SYSTEM_FACT",
        "OLD_TOOL_MEMORY",
        "OLD_CODE_MEMORY",
        "Vulkan",
    ] {
        assert!(!text.contains(rejected), "{text}");
    }
    assert!(text.contains("Direct3D"));
    let mut foreign = source.clone();
    foreign.workspace_id = "another-project".into();
    assert!(
        index
            .query(
                std::slice::from_ref(&foreign),
                "renderer",
                8,
                1500,
                &[],
                &|| false
            )
            .is_err()
    );
    assert!(index.rebuild(&[foreign], 0, &|| false).is_err());
    let mut aio = source;
    aio.session_id = "aio-mainline".into();
    assert!(
        index
            .query(&[aio], "renderer", 8, 1500, &[], &|| false)
            .is_err()
    );
}

#[test]
fn history_unicode_full_package_budget_and_deterministic_learning_are_bounded() {
    let (_, _, _, index) = fixture();
    let text = "默认渲染工作区应该使用 RenderGraph，修复 Vulkan 调用和上下文记忆，必须保留 source.ts 的测试以及原始来源信息。";
    let source = index.snapshot(
        "s1",
        2,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":text})],
    );
    let first = index
        .query(
            std::slice::from_ref(&source),
            "渲染工作区",
            8,
            1000,
            &[],
            &|| false,
        )
        .unwrap();
    let second = index
        .query(
            std::slice::from_ref(&source),
            "渲染工作区",
            8,
            1000,
            &[],
            &|| false,
        )
        .unwrap();
    assert_eq!(first, second);
    assert!(!first["auto_memory"].as_array().unwrap().is_empty());
    assert_eq!(first["auto_memory"][0]["source_kind"], "auto_memory");
    assert_eq!(
        first["auto_memory"][0]["provenance"],
        "derived_from_session_history"
    );
    let tiny = index
        .query(
            std::slice::from_ref(&source),
            "渲染工作区",
            8,
            8,
            &[],
            &|| false,
        )
        .unwrap();
    assert!(serde_json::to_string(&tiny).unwrap().chars().count() / 4 <= 8);
    let zero = index
        .query(&[source], "渲染工作区", 8, 0, &[], &|| false)
        .unwrap();
    assert!(serde_json::to_string(&zero).unwrap().chars().count() / 4 == 0);
}

#[test]
fn history_cancelled_rebuild_and_stale_revision_preserve_the_active_generation() {
    let (_, _, _, index) = fixture();
    let old = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"Old committed RenderGraph source."})],
    );
    index
        .rebuild(std::slice::from_ref(&old), 0, &|| false)
        .unwrap();
    let next = index.snapshot(
        "s2",
        2,
        "2026-12-05T00:00:00Z",
        (0..200)
            .map(|i| json!({"role":"user","content":format!("New work item {i} RenderGraph")}))
            .collect(),
    );
    let calls = std::cell::Cell::new(0);
    assert!(
        index
            .rebuild(std::slice::from_ref(&next), 1, &|| {
                let n = calls.get() + 1;
                calls.set(n);
                n > 40
            })
            .is_err()
    );
    assert_eq!(index.status().unwrap()["revision"], 1);
    assert!(index.rebuild(&[next], 0, &|| false).is_err());
    let result = index
        .query(&[old], "RenderGraph", 8, 1000, &[], &|| false)
        .unwrap();
    assert!(contents(&result).contains("Old committed"));
}

#[test]
fn history_valid_sqlite_payload_tampering_is_rejected_against_original_source() {
    let (_, _, _, index) = fixture();
    let source = index.snapshot(
        "s1",
        1,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"The verified renderer is Vulkan."})],
    );
    index
        .rebuild(std::slice::from_ref(&source), 0, &|| false)
        .unwrap();
    let db = rusqlite::Connection::open(&index.database_path).unwrap();
    let text: String = db
        .query_row("SELECT payload FROM history_fragments LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    let mut payload: Value = serde_json::from_str(&text).unwrap();
    payload["content"] = json!("Forged renderer memory.");
    db.execute(
        "UPDATE history_fragments SET payload=?1",
        [serde_json::to_string(&payload).unwrap()],
    )
    .unwrap();
    drop(db);
    assert!(
        index
            .query(&[source], "renderer", 8, 1200, &[], &|| false)
            .is_err()
    );
}

#[test]
fn history_invalidated_cache_cannot_supply_fts_relevance_for_replacement_content() {
    let (_, _, _, index) = fixture();
    let old = index.snapshot(
        "s1",
        1,
        "1900-01-01T00:00:00Z",
        vec![json!({"role":"user","content":"RenderGraph"})],
    );
    index
        .rebuild(std::slice::from_ref(&old), 0, &|| false)
        .unwrap();
    let mut changed = old;
    changed.messages[0]["content"] = json!("Nothing related here");
    let result = index
        .query(&[changed], "RenderGraph", 8, 1200, &[], &|| false)
        .unwrap();
    assert_eq!(result["cache_status"], "stale");
    assert_eq!(result["fragments"], json!([]));
}

#[test]
fn history_session_summaries_remain_derived_versioned_and_correctable() {
    let (_, _, _, index) = fixture();
    let mut source = index.snapshot(
        "s1",
        5,
        "2026-12-05T00:00:00Z",
        vec![json!({"role":"user","content":"Hello"})],
    );
    source.summary=Some("The workspace uses RenderGraph and should retain all source.ts validation before changing the Vulkan renderer.".into());
    let first = index
        .query(
            std::slice::from_ref(&source),
            "RenderGraph",
            8,
            1500,
            &[],
            &|| false,
        )
        .unwrap();
    let item = &first["auto_memory"][0];
    assert_eq!(item["provenance"], "derived_from_session_summary");
    assert_eq!(item["session_revision"], 5);
    assert_eq!(item["source_sha256"].as_str().unwrap().len(), 64);
    source.summary=Some("The workspace now uses Direct3D and must retain the source.ts validation and original revision evidence.".into());
    let second = index
        .query(
            &[source],
            "renderer",
            8,
            1500,
            &["Direct3D".into()],
            &|| false,
        )
        .unwrap();
    assert!(!contents(&second).contains("Vulkan"));
    assert!(!contents(&second).contains("Direct3D"));
}

#[test]
fn history_fallback_suppresses_long_hard_deleted_sources_after_restart() {
    let (_, project, data, index) = fixture();
    let memory = MemoryOs::open(&data, &project).unwrap();
    let marker = "m08obsolete";
    let obsolete = format!(
        "{marker} default route. {}archive.",
        "ordinary words ".repeat(80)
    );
    assert!(obsolete.chars().count() > 1000);

    let remembered = memory
        .manage(
            &json!({"action":"remember","content":obsolete}),
            "s1",
            &|| false,
        )
        .unwrap();
    assert_eq!(remembered["memory"]["content"], obsolete);
    let id = remembered["memory"]["id"].as_str().unwrap();
    let control = "Unrelated amber control remains searchable.";
    let sources = [index.snapshot(
        "s1",
        1,
        "1900-01-01T00:00:00Z",
        vec![
            json!({"role":"user","content":obsolete}),
            json!({"role":"user","content":control}),
        ],
    )];
    index.rebuild(&sources, 0, &|| false).unwrap();

    // A wider index-API budget proves both derivations exist before suppression.
    // The MemoryOs wrapper has its own 900-token cap and can trim auto_memory.
    let full_baseline = index
        .query(&sources, marker, 1, 4096, &[], &|| false)
        .unwrap();
    for field in ["fragments", "auto_memory"] {
        assert!(
            full_baseline[field].as_array().unwrap().iter().any(|item| {
                item["content"]
                    .as_str()
                    .is_some_and(|content| content.contains(marker))
            }),
            "positive baseline must expose the obsolete marker in {field}"
        );
    }

    let arguments = json!({"query":marker,"limit":1,"max_tokens":900});
    let baseline = memory
        .query_session_history(&arguments, "s1", &index, &sources, &|| false)
        .unwrap();
    assert_eq!(baseline["cache_status"], "ready");
    assert_eq!(baseline["fragments"][0]["truncated"], true);
    assert!(
        baseline["fragments"][0]["content"]
            .as_str()
            .is_some_and(|content| content.contains(marker)),
        "the capped public fallback must expose the marker before hard deletion"
    );

    memory
        .manage(
            &json!({"action":"delete","memory_id":id,"hard":true}),
            "s1",
            &|| false,
        )
        .unwrap();
    drop(memory);
    drop(index);

    let memory = MemoryOs::open_existing(&data, &project).unwrap().unwrap();
    let index = MemoryIndexer::new(&data, &project).unwrap();
    let before = fs::read(&index.database_path).unwrap();
    let revision = index.status().unwrap()["revision"].clone();

    let result = memory
        .query_session_history(&arguments, "s1", &index, &sources, &|| false)
        .unwrap();
    let retained = memory
        .query_session_history(
            &json!({"query":"amber","limit":1,"max_tokens":900}),
            "s1",
            &index,
            &sources,
            &|| false,
        )
        .unwrap();

    assert_eq!(index.status().unwrap()["revision"], revision);
    assert_eq!(fs::read(&index.database_path).unwrap(), before);
    assert_eq!(retained["fragments"][0]["content"], control);
    assert_eq!(result["cache_status"], "ready");
    assert_eq!(result["fragments"], json!([]));
    assert_eq!(result["auto_memory"], json!([]));
    assert!(!contents(&result).contains(marker));
}

#[test]
fn history_suppression_uses_full_sources_without_collapsing_equal_prefixes() {
    let (_, _, _, index) = fixture();
    let prefix = format!("m08boundary {}", "shared prose ".repeat(100));
    let obsolete = format!("{prefix}obsolete ending.");
    let retained = format!("{prefix}retained ending.");
    let tail = format!("m08boundary {}tail_exclusion", "padding ".repeat(150));
    let source = index.snapshot(
        "s1",
        1,
        "1900-01-01T00:00:00Z",
        vec![
            json!({"role":"user","content":obsolete}),
            json!({"role":"user","content":retained}),
            json!({"role":"user","content":tail}),
        ],
    );
    let sources = [source];
    index.rebuild(&sources, 0, &|| false).unwrap();
    let before = fs::read(&index.database_path).unwrap();
    let baseline = index
        .query(&sources, "m08boundary", 3, 16000, &[], &|| false)
        .unwrap();
    assert_eq!(baseline["fragments"].as_array().unwrap().len(), 2);
    let mut baseline_indices = baseline["fragments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fragment| fragment["message_index"].as_u64().unwrap())
        .collect::<Vec<_>>();
    baseline_indices.sort_unstable();
    assert_eq!(baseline_indices, vec![0, 2]);
    assert_eq!(baseline["fragments"][0]["truncated"], true);
    assert_eq!(baseline["fragments"][1]["truncated"], true);

    let result = index
        .query(
            &sources,
            "m08boundary",
            3,
            16000,
            &[obsolete, "tail_exclusion".into()],
            &|| false,
        )
        .unwrap();
    assert_eq!(result["fragments"].as_array().unwrap().len(), 1);
    assert_eq!(result["fragments"][0]["message_index"], 1);
    assert_eq!(result["cache_status"], "ready");
    assert_eq!(index.status().unwrap()["revision"], 1);
    assert_eq!(fs::read(&index.database_path).unwrap(), before);
}

#[test]
fn history_suppression_preserves_unicode_matches_at_fragment_boundaries() {
    let mut leaks = Vec::new();
    for summary in [false, true] {
        for cached in [false, true] {
            let (_, _, _, index) = fixture();
            let excluded = format!("{}Σ", "Ο".repeat(if summary { 319 } else { 999 }));
            let full = format!("{excluded}Α");
            assert!(excluded.to_lowercase().ends_with('ς'));
            assert!(full.to_lowercase().ends_with("σα"));
            let mut source = index.snapshot(
                "s1",
                1,
                "1900-01-01T00:00:00Z",
                if summary {
                    vec![]
                } else {
                    vec![json!({"role":"user","content":full})]
                },
            );
            if summary {
                source.summary = Some(full);
            }
            let sources = [source];
            if cached {
                index.rebuild(&sources, 0, &|| false).unwrap();
            }
            let before = if cached {
                Some(fs::read(&index.database_path).unwrap())
            } else {
                assert!(!index.database_path.try_exists().unwrap());
                None
            };
            let revision = index.status().unwrap()["revision"].clone();
            let baseline = index.query(&sources, "", 1, 16000, &[], &|| false).unwrap();
            if summary {
                assert_eq!(baseline["fragments"], json!([]));
                assert_eq!(baseline["auto_memory"][0]["content"], excluded);
                assert_eq!(
                    baseline["auto_memory"][0]["provenance"],
                    "derived_from_session_summary"
                );
            } else {
                assert_eq!(baseline["fragments"][0]["content"], excluded);
                assert_eq!(baseline["fragments"][0]["truncated"], true);
            }
            let result = index
                .query(&sources, "", 1, 16000, &[excluded], &|| false)
                .unwrap();
            for field in ["fragments", "auto_memory"] {
                if result[field] != json!([]) {
                    leaks.push((summary, cached, field));
                }
            }
            assert_eq!(index.status().unwrap()["revision"], revision);
            if let Some(bytes) = before {
                assert_eq!(fs::read(&index.database_path).unwrap(), bytes);
            } else {
                assert!(!index.database_path.try_exists().unwrap());
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "fragment-boundary exclusions leaked (summary, cached, field): {leaks:?}"
    );
}
