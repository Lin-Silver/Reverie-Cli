use super::*;

fn fixture() -> Result<(PathBuf, PathBuf, PathBuf, MemoryStore)> {
    let root = std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?.join(".runtime/memory-native-tests"))
        .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    let data = root.join("data");
    fs::create_dir_all(&project)?;
    let memory = MemoryStore::open(&data, &project)?;
    Ok((root, project, data, memory))
}

#[test]
fn memory_restart_correction_tombstone_and_revision() -> Result<()> {
    let (_, project, data, memory) = fixture()?;
    let item = memory.upsert(
        MemoryItem::new("Use Vulkan.", "preference", "user", "explicit_statement")?,
        &|| false,
    )?;
    drop(memory);
    let memory = MemoryStore::open(&data, &project)?;
    assert_eq!(memory.get(&item.id, false)?.unwrap().content, "Use Vulkan.");
    let replacement = memory
        .correct(&item.id, "Use Direct3D 12.", &[], &|| false)?
        .unwrap();
    assert_eq!(replacement.version, 2);
    assert_eq!(replacement.supersedes, vec![item.id.clone()]);
    assert_eq!(replacement.provenance, "explicit_correction");
    assert!(memory.get(&item.id, false)?.is_none());
    assert_eq!(memory.get(&item.id, true)?.unwrap().status, "superseded");
    assert!(memory.delete(&replacement.id, false, &|| false)?);
    assert!(memory.get(&replacement.id, false)?.is_none());
    assert_eq!(
        memory.get(&replacement.id, true)?.unwrap().status,
        "deleted"
    );
    assert_eq!(memory.revision()?, 3);
    assert_eq!(memory.history(&item.id)?.len(), 2);
    assert_eq!(memory.history(&replacement.id)?.len(), 2);
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn memory_owner_binding_rejects_reuse_without_modifying_store() -> Result<()> {
    let (root, _, data, memory) = fixture()?;
    let bytes = fs::read(&memory.database_path)?;
    let other = root.join("other");
    fs::create_dir_all(&other)?;
    assert!(MemoryStore::open(&data, &other).is_err());
    assert_eq!(fs::read(&memory.database_path)?, bytes);
    let other_memory = MemoryStore::open(&root.join("other-data"), &other)?;
    let mut foreign = MemoryItem::new("foreign", "fact", "user", "explicit_statement")?;
    foreign
        .metadata
        .insert("workspace_id".into(), json!(other_memory.workspace_id));
    assert!(memory.upsert(foreign, &|| false).is_err());
    assert_eq!(memory.revision()?, 0);
    Ok(())
}

#[test]
fn memory_cancellation_rolls_back_both_sides_of_correction() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let item = memory.upsert(
        MemoryItem::new("original", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let calls = std::cell::Cell::new(0);
    let result = memory.correct(&item.id, "replacement", &[], &|| {
        let next = calls.get() + 1;
        calls.set(next);
        next >= 3
    });
    assert!(result.is_err());
    assert_eq!(memory.revision()?, 1);
    assert_eq!(memory.get(&item.id, false)?.unwrap().content, "original");
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        1
    );
    assert_eq!(memory.history(&item.id)?.len(), 1);
    Ok(())
}

#[test]
fn memory_context_honors_exact_zero_tiny_budget_and_provenance() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let mut item = MemoryItem::new(
        "Summary inferred from tool output; not the original observation.",
        "prompt_digest",
        "tool-output",
        "inferred_from_event",
    )?;
    item.evidence = vec![json!({"event_id":"evt_synthetic","artifact":"proof.txt"})];
    item.source_event_ids = vec!["evt_synthetic".into()];
    let item = memory.upsert(item, &|| false)?;
    let count = |text: &str| text.chars().count();
    assert_eq!(
        memory
            .context("Summary", "s1", 0, &count, &|| false)?
            .content,
        ""
    );
    assert_eq!(
        memory
            .context("Summary", "s1", 10, &count, &|| false)?
            .content,
        ""
    );
    let all = memory.context("Summary", "s1", 100_000, &count, &|| false)?;
    assert_eq!(all.records[0].provenance, "inferred_from_event");
    assert_eq!(all.memory_ids, vec![item.id]);
    assert!(all.content.contains("evt_synthetic"));
    let exact = memory.context("Summary", "s1", all.token_estimate, &count, &|| false)?;
    assert_eq!(exact.content, all.content);
    assert!(
        memory
            .context("Summary", "s1", all.token_estimate - 1, &count, &|| false)?
            .content
            .is_empty()
    );
    Ok(())
}

fn legacy_fixture(memory: &MemoryStore, items: &[MemoryItem]) -> Result<Connection> {
    let connection = Connection::open(memory.data_dir.join("memory/memory.sqlite3"))?;
    connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        CREATE TABLE memory_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        INSERT INTO memory_meta VALUES('schema_version','2'),('revision','7');
        CREATE TABLE memories(id TEXT PRIMARY KEY,fingerprint TEXT NOT NULL,scope TEXT NOT NULL,memory_type TEXT NOT NULL,status TEXT NOT NULL,content TEXT NOT NULL,tags TEXT NOT NULL,confidence REAL NOT NULL,updated_at TEXT NOT NULL,payload TEXT NOT NULL);")?;
    for item in items {
        connection.execute(
            "INSERT INTO memories VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                item.id,
                item.fingerprint(),
                item.scope,
                item.memory_type,
                item.status,
                item.content,
                serde_json::to_string(&item.tags)?,
                item.confidence,
                item.updated_at,
                serde_json::to_string(item)?
            ],
        )?;
    }
    Ok(connection)
}

#[test]
fn memory_initialization_cancel_does_not_publish_an_incomplete_database() -> Result<()> {
    let (root, project, _, _) = fixture()?;
    let data = root.join("fresh");
    let directory = data.join("memory");
    let error = MemoryStore::open_with_cancel(&data, &project, &|| {
        directory.read_dir().is_ok_and(|mut entries| {
            entries.any(|entry| entry.is_ok_and(|entry| entry.file_name() != ".rust-3.0.lock"))
        })
    })
    .unwrap_err();
    assert!(error.to_string().contains("cancelled"));
    assert!(MemoryStore::open_existing(&data, &project)?.is_none());
    assert_eq!(MemoryStore::open(&data, &project)?.revision()?, 0);
    Ok(())
}

#[test]
fn memory_management_withholds_unverified_and_partial_legacy_payloads() -> Result<()> {
    let (_, project, data, memory) = fixture()?;
    let mut item = MemoryItem::new("private fixture", "fact", "user", "explicit_statement")?;
    item.metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let mut foreign = item.clone();
    foreign.id = "other".into();
    foreign
        .metadata
        .insert("workspace_id".into(), json!("elsewhere"));
    for last in [serde_json::to_value(foreign)?, json!({"id":"incomplete"})] {
        fs::write(
            data.join("memory/memory_items.json"),
            serde_json::to_vec(&json!({"items":[item,last]}))?,
        )?;
        let preview = MemoryStore::legacy_management_preview(&data, &project, &|| false)?;
        assert!(!preview.diagnostic.issues.is_empty());
        assert!(preview.diagnostic.record_count > 0);
        assert!(preview.records.is_empty());
        assert!(
            memory
                .management_snapshot(&|| false)?
                .legacy
                .records
                .is_empty()
        );
        let plan = memory.legacy_import_dry_run(&|| false)?;
        assert!(!plan.can_import);
        assert_eq!(plan.would_import, 0);
    }
    Ok(())
}

#[test]
fn memory_json_rejects_unknown_schema_and_invalid_explicit_ownership() -> Result<()> {
    let (root, project, data, memory) = fixture()?;
    fs::write(
        data.join("project_metadata.json"),
        serde_json::to_vec(&json!({"project_path":project}))?,
    )?;
    let mut item = MemoryItem::new("old fixture", "fact", "user", "explicit_statement")?;
    item.metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let source = data.join("memory/memory_items.json");
    let mut malformed = serde_json::to_value(&item)?;
    malformed["metadata"]["workspace_id"] = json!(false);
    for input in [
        json!({"schema_version":99,"items":[item]}),
        json!({"schema_version":"unknown","items":[item]}),
        json!({"items":[malformed]}),
    ] {
        let bytes = serde_json::to_vec(&input)?;
        fs::write(&source, &bytes)?;
        let plan = memory.legacy_import_dry_run(&|| false)?;
        assert!(!plan.can_import, "{input}");
        assert!(!plan.diagnostic.issues.is_empty());
        assert!(memory.get(&item.id, false)?.is_none());
        let backup = root.join("blocked.json");
        assert!(
            memory
                .import_legacy(&plan.diagnostic.source_digest, &backup, &|| false)
                .is_err()
        );
        assert!(!backup.exists());
        assert_eq!(fs::read(&source)?, bytes);
    }
    Ok(())
}

#[test]
fn memory_sqlite_duplicate_ids_and_missing_version_block_the_entire_snapshot() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let mut item = MemoryItem::new("duplicate", "fact", "user", "explicit_statement")?;
    item.metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let db = legacy_fixture(&memory, &[item])?;
    db.execute_batch(
        "ALTER TABLE memories RENAME TO original;
        CREATE TABLE memories AS SELECT * FROM original UNION ALL SELECT * FROM original;",
    )?;
    for change in ["", "DELETE FROM memory_meta WHERE key='schema_version'"] {
        db.execute_batch(change)?;
        let plan = memory.legacy_import_dry_run(&|| false)?;
        assert!(!plan.can_import);
        assert!(!plan.diagnostic.issues.is_empty());
        assert!(
            memory
                .management_snapshot(&|| false)?
                .legacy
                .records
                .is_empty()
        );
    }
    assert_eq!(memory.revision()?, 0);
    Ok(())
}

#[test]
fn memory_verified_python_is_readonly_compatible_and_reports_unknown_owner() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let mut legacy = MemoryItem::new(
        "Original schema2 preference",
        "preference",
        "user",
        "explicit_statement",
    )?;
    legacy
        .metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let connection = legacy_fixture(&memory, &[legacy.clone()])?;
    let original = fs::read(memory.data_dir.join("memory/memory.sqlite3"))?;
    assert_eq!(memory.inspect_legacy(&|| false)?.ownership, "verified");
    assert!(memory.legacy_import_dry_run(&|| false)?.can_import);
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        1
    );
    assert_eq!(
        memory.get(&legacy.id, false)?.unwrap().content,
        legacy.content
    );
    assert!(
        memory
            .correct(&legacy.id, "Do not import automatically", &[], &|| false)
            .is_err()
    );
    assert_eq!(memory.revision()?, 0);
    assert_eq!(
        fs::read(memory.data_dir.join("memory/memory.sqlite3"))?,
        original
    );
    let mut unknown = legacy.clone();
    unknown.metadata.clear();
    connection.execute(
        "UPDATE memories SET payload=?1 WHERE id=?2",
        params![serde_json::to_string(&unknown)?, unknown.id],
    )?;
    assert_eq!(memory.inspect_legacy(&|| false)?.ownership, "unknown");
    assert!(!memory.legacy_import_dry_run(&|| false)?.can_import);
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn memory_explicit_json_import_preserves_original_backup_fields_and_restart() -> Result<()> {
    if let Some(raw) = std::env::var_os("REVERIE_JSON_IMPORT_READBACK") {
        let input: Value = serde_json::from_str(&raw.to_string_lossy())?;
        let store = MemoryStore::open(
            Path::new(input["data"].as_str().unwrap()),
            Path::new(input["project"].as_str().unwrap()),
        )?;
        let item = store.get(input["id"].as_str().unwrap(), false)?.unwrap();
        assert_eq!(item.version, 7);
        assert_eq!(item.extra["future_vendor"]["raw"], "保留");
        assert_eq!(item.evidence[0]["digest"], "original-evidence");
        assert_eq!(
            hex(&sha2::Sha256::digest(fs::read(
                store.data_dir.join("memory/memory_items.json")
            )?)),
            input["source_sha256"]
        );
        println!("JSON_IMPORT_INDEPENDENT_READBACK_OK");
        return Ok(());
    }
    let (root, project, data, memory) = fixture()?;
    let mut item = MemoryItem::new("JSON迁移来源😀", "preference", "user", "explicit_statement")?;
    item.version = 7;
    item.metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    item.extra
        .insert("future_vendor".into(), json!({"raw":"保留"}));
    item.evidence
        .push(json!({"path":"notes.md","line":3,"digest":"original-evidence"}));
    let source = data.join("memory/memory_items.json");
    let bytes =
        serde_json::to_vec_pretty(&json!({"items":[item.clone()],"vendor":"original root"}))?;
    fs::write(&source, &bytes)?;
    let before = fs::read(&memory.database_path)?;
    assert_eq!(memory.inspect_legacy(&|| false)?.ownership, "verified");
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        1
    );
    let plan = memory.legacy_import_dry_run(&|| false)?;
    assert!(plan.can_import, "{plan:?}");
    assert!(!plan.automatic_import);
    assert_eq!(
        plan.diagnostic.schema_version, None,
        "JSON is not SQLite schema2"
    );
    assert_eq!(memory.revision()?, 0);
    assert_eq!(fs::read(&memory.database_path)?, before);
    let backup = root.join("original-memory-items.json");
    let imported = memory.import_legacy(&plan.diagnostic.source_digest, &backup, &|| false)?;
    assert_eq!(imported["imported"], 1);
    assert_eq!(fs::read(&backup)?, bytes);
    assert_eq!(fs::read(&source)?, bytes);
    let independent =
        Connection::open_with_flags(&memory.database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let payload: String = independent.query_row(
        "SELECT payload FROM memories WHERE id=?1",
        [&item.id],
        |row| row.get(0),
    )?;
    assert_eq!(decode(&payload)?, memory.prepare(item.clone())?);
    assert_eq!(
        independent.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?,
        "ok"
    );
    drop(independent);
    drop(memory);
    let child = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "memory::tests::memory_explicit_json_import_preserves_original_backup_fields_and_restart", "--nocapture"])
        .env("REVERIE_JSON_IMPORT_READBACK", serde_json::to_string(&json!({"data":data,"project":project,"id":item.id,"source_sha256":hex(&sha2::Sha256::digest(&bytes))}))?)
        .output()?;
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("JSON_IMPORT_INDEPENDENT_READBACK_OK"));
    fs::write(root.join("independent-rust-readback.log"), &child.stdout)?;
    let restarted = MemoryStore::open(&data, &project)?;
    assert_eq!(restarted.get(&item.id, false)?.unwrap().version, 7);
    assert_eq!(
        restarted.get(&item.id, false)?.unwrap().extra["future_vendor"]["raw"],
        "保留"
    );
    let correction = restarted
        .correct(&item.id, "当前更正", &[], &|| false)?
        .unwrap();
    assert_eq!(correction.version, 8);
    assert!(restarted.delete(&correction.id, false, &|| false)?);
    assert!(
        restarted
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    assert_eq!(fs::read(&source)?, bytes);
    assert!(!restarted.legacy_import_dry_run(&|| false)?.can_import);
    Ok(())
}

#[test]
fn memory_json_import_preview_binds_raw_bytes_and_blocks_unknown_or_invalid_owners() -> Result<()> {
    let (root, _, data, memory) = fixture()?;
    let mut item = MemoryItem::new("verified source", "fact", "user", "explicit_statement")?;
    item.metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let source = data.join("memory/memory_items.json");
    let original = serde_json::to_vec(&json!({"items":[item.clone()]}))?;
    fs::write(&source, &original)?;
    let plan = memory.legacy_import_dry_run(&|| false)?;
    assert!(plan.can_import);
    let mut whitespace_changed = original.clone();
    whitespace_changed.push(b'\n');
    fs::write(&source, &whitespace_changed)?;
    assert_ne!(
        plan.diagnostic.source_digest,
        memory.inspect_legacy(&|| false)?.source_digest
    );
    let backup = root.join("must-not-be-created.json");
    assert!(
        memory
            .import_legacy(&plan.diagnostic.source_digest, &backup, &|| false)
            .is_err()
    );
    assert!(!backup.exists());
    let mut unknown = serde_json::to_value(&item)?;
    unknown["metadata"] = json!({});
    let mut foreign = serde_json::to_value(&item)?;
    foreign["metadata"]["workspace_id"] = json!("foreign-project");
    let mut incomplete = serde_json::to_value(&item)?;
    incomplete.as_object_mut().unwrap().remove("version");
    for (value, ownership) in [
        (json!({"items":[unknown]}), "unknown"),
        (json!({"items":[foreign]}), "conflict"),
        (json!({"items":[incomplete]}), "unreadable"),
        (json!({"items":[item.clone(),item.clone()]}), "unreadable"),
    ] {
        let bytes = serde_json::to_vec(&value)?;
        fs::write(&source, &bytes)?;
        let blocked = memory.legacy_import_dry_run(&|| false)?;
        assert_eq!(blocked.diagnostic.ownership, ownership);
        assert!(!blocked.can_import);
        assert!(
            memory
                .import_legacy(&blocked.diagnostic.source_digest, &backup, &|| false)
                .is_err()
        );
        assert!(!backup.exists());
        assert_eq!(fs::read(&source)?, bytes);
    }
    fs::write(&source, &original)?;
    let sql = legacy_fixture(&memory, &[item])?;
    let blocked = memory.legacy_import_dry_run(&|| false)?;
    assert!(!blocked.can_import);
    assert!(
        !blocked.diagnostic.issues.is_empty(),
        "Both sources require the existing explicit precedence decision"
    );
    let preview = MemoryStore::legacy_management_preview(&data, &memory.project_root, &|| false)?;
    assert_eq!(preview.diagnostic.ownership, blocked.diagnostic.ownership);
    assert_eq!(
        preview.diagnostic.source_digest,
        blocked.diagnostic.source_digest
    );
    assert!(
        preview
            .diagnostic
            .issues
            .iter()
            .any(|issue| issue.contains("Both legacy SQLite and JSON exist"))
    );
    assert_eq!(preview.records, blocked.diagnostic.records);
    assert!(
        memory
            .import_legacy(&blocked.diagnostic.source_digest, &backup, &|| false)
            .is_err()
    );
    assert_eq!(fs::read(&source)?, original);
    assert_eq!(
        sql.query_row("SELECT COUNT(*) FROM memories", [], |row| row
            .get::<_, i64>(0))?,
        1
    );
    assert_eq!(memory.revision()?, 0);
    Ok(())
}

#[test]
fn memory_json_import_retains_backups_and_rolls_back_cancel_source_or_destination_races()
-> Result<()> {
    for mutation in ["cancel", "source", "destination", "backup_exists"] {
        let (root, _, data, memory) = fixture()?;
        let mut item =
            MemoryItem::new("reviewed JSON memory", "fact", "user", "explicit_statement")?;
        item.metadata
            .insert("workspace_id".into(), json!(memory.workspace_id));
        let source = data.join("memory/memory_items.json");
        let bytes = serde_json::to_vec_pretty(&json!({"items":[item.clone()]}))?;
        fs::write(&source, &bytes)?;
        let plan = memory.legacy_import_dry_run(&|| false)?;
        let backup = root.join("attempt.json");
        if mutation == "backup_exists" {
            fs::write(&backup, b"reserved backup")?;
        }
        let injected = std::cell::Cell::new(false);
        let outcome = memory.import_legacy(&plan.diagnostic.source_digest, &backup, &|| {
            if backup.exists() && !injected.replace(true) {
                match mutation {
                    "cancel" => return true,
                    "source" => {
                        let mut changed = item.clone();
                        changed.content = "concurrent source".into();
                        fs::write(
                            &source,
                            serde_json::to_vec(&json!({"items":[changed]})).unwrap(),
                        )
                        .unwrap();
                    }
                    "destination" => {
                        memory
                            .import_legacy(
                                &plan.diagnostic.source_digest,
                                &root.join("competing-import.json"),
                                &|| false,
                            )
                            .unwrap();
                    }
                    _ => {}
                }
            }
            mutation == "cancel" && injected.get()
        });
        assert!(outcome.is_err(), "{mutation}");
        assert!(backup.exists(), "{mutation}");
        assert_eq!(
            fs::read(&backup)?,
            if mutation == "backup_exists" {
                b"reserved backup".to_vec()
            } else {
                bytes.clone()
            }
        );
        if mutation != "source" {
            assert_eq!(fs::read(&source)?, bytes);
        } else {
            assert!(String::from_utf8(fs::read(&source)?)?.contains("concurrent source"));
        }
        assert_eq!(
            memory.revision()?,
            if mutation == "destination" { 1 } else { 0 },
            "{mutation}"
        );
        if mutation == "destination" {
            assert_eq!(fs::read(root.join("competing-import.json"))?, bytes);
        }
        let independent =
            Connection::open_with_flags(&memory.database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        assert_eq!(
            independent.query_row("SELECT COUNT(*) FROM memories", [], |row| row
                .get::<_, i64>(0))?,
            if mutation == "destination" { 1 } else { 0 },
            "{mutation}"
        );
        assert_eq!(
            independent.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?,
            "ok"
        );
    }
    Ok(())
}

#[test]
fn memory_explicit_import_backs_up_wal_and_lifecycle_shadows_legacy() -> Result<()> {
    let (root, project, data, memory) = fixture()?;
    let mut legacy = MemoryItem::new(
        "Old physics renderer decision",
        "preference",
        "user",
        "explicit_statement",
    )?;
    legacy
        .metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    legacy
        .extra
        .insert("future_vendor_field".into(), json!({"retain":"原文😀"}));
    let connection = legacy_fixture(&memory, &[legacy.clone()])?;
    let original = fs::read(memory.data_dir.join("memory/memory.sqlite3"))?;
    let plan = memory.legacy_import_dry_run(&|| false)?;
    let backup = root.join("legacy-consistent.sqlite3");
    let imported = memory.import_legacy(&plan.diagnostic.source_digest, &backup, &|| false)?;
    assert_eq!(imported["imported"], 1);
    let backed_up = Connection::open_with_flags(&backup, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let payload: String = backed_up.query_row(
        "SELECT payload FROM memories WHERE id=?1",
        [&legacy.id],
        |row| row.get(0),
    )?;
    assert_eq!(decode(&payload)?, legacy);
    let corrected = memory
        .correct(&legacy.id, "New renderer decision", &[], &|| false)?
        .unwrap();
    assert_eq!(corrected.extra["future_vendor_field"]["retain"], "原文😀");
    let context = memory.context(
        "renderer decision",
        "s1",
        100_000,
        &|text| text.len(),
        &|| false,
    )?;
    assert_eq!(context.records.len(), 1);
    assert_eq!(context.records[0].id, corrected.id);
    assert!(!context.content.contains("Old physics"));
    memory.delete(&corrected.id, false, &|| false)?;
    assert!(
        memory
            .context("renderer", "s1", 100_000, &|text| text.len(), &|| false)?
            .content
            .is_empty()
    );
    assert_eq!(
        fs::read(memory.data_dir.join("memory/memory.sqlite3"))?,
        original
    );
    assert_eq!(
        connection.query_row(
            "SELECT content FROM memories WHERE id=?1",
            [&legacy.id],
            |row| row.get::<_, String>(0)
        )?,
        legacy.content
    );
    drop(memory);
    let reopened = MemoryStore::open(&data, &project)?;
    assert!(
        reopened
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn memory_legacy_mixed_corrupt_future_and_stale_plans_never_import_or_inject() -> Result<()> {
    let (root, _, _, memory) = fixture()?;
    let mut first = MemoryItem::new("Owned decision", "preference", "user", "explicit_statement")?;
    first
        .metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let connection = legacy_fixture(&memory, &[first.clone()])?;
    let plan = memory.legacy_import_dry_run(&|| false)?;
    let mut changed = first.clone();
    changed.content = "Changed after dry-run".into();
    connection.execute(
        "UPDATE memories SET content=?1,payload=?2 WHERE id=?3",
        params![
            changed.content,
            serde_json::to_string(&changed)?,
            changed.id
        ],
    )?;
    assert!(
        memory
            .import_legacy(
                &plan.diagnostic.source_digest,
                &root.join("stale-backup.sqlite3"),
                &|| false
            )
            .is_err()
    );
    assert!(!root.join("stale-backup.sqlite3").exists());
    let mut foreign = MemoryItem::new(
        "Foreign decision",
        "preference",
        "user",
        "explicit_statement",
    )?;
    foreign
        .metadata
        .insert("workspace_id".into(), json!("foreign-project"));
    connection.execute(
        "INSERT INTO memories VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            foreign.id,
            foreign.fingerprint(),
            foreign.scope,
            foreign.memory_type,
            foreign.status,
            foreign.content,
            "[]",
            foreign.confidence,
            foreign.updated_at,
            serde_json::to_string(&foreign)?
        ],
    )?;
    assert_eq!(memory.inspect_legacy(&|| false)?.ownership, "conflict");
    assert!(
        memory
            .context("decision", "s1", 100_000, &|text| text.len(), &|| false)?
            .content
            .is_empty()
    );
    assert!(
        !memory
            .context("decision", "s1", 100_000, &|text| text.len(), &|| false)?
            .diagnostics
            .is_empty()
    );
    connection.execute("DELETE FROM memories WHERE id=?1", [&foreign.id])?;
    connection.execute("UPDATE memories SET payload='{' WHERE id=?1", [&changed.id])?;
    assert_eq!(memory.inspect_legacy(&|| false)?.ownership, "unreadable");
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    connection.execute(
        "UPDATE memory_meta SET value='99' WHERE key='schema_version'",
        [],
    )?;
    assert_eq!(memory.inspect_legacy(&|| false)?.schema_version, Some(99));
    assert!(!memory.legacy_import_dry_run(&|| false)?.can_import);
    assert_eq!(memory.revision()?, 0);
    Ok(())
}

#[test]
fn memory_sqlite_import_rechecks_owner_and_source_set_before_commit() -> Result<()> {
    for mutation in ["owner", "source_set"] {
        let (root, project, data, memory) = fixture()?;
        let mut item = MemoryItem::new(
            "synthetic legacy SQLite import",
            "fact",
            "legacy_fixture",
            "explicit_statement",
        )?;
        item.metadata
            .insert("workspace_id".into(), json!(memory.workspace_id));
        let source_db = data.join("memory/memory.sqlite3");
        let source = legacy_fixture(&memory, &[item])?;
        let plan = memory.legacy_import_dry_run(&|| false)?;
        assert!(plan.can_import, "{mutation}");
        let backup = root.join("legacy-backup.sqlite3");
        let injected = std::cell::Cell::new(false);
        let outcome = memory.import_legacy(&plan.diagnostic.source_digest, &backup, &|| {
            if backup.exists() && !injected.replace(true) {
                match mutation {
                    "owner" => {
                        let foreign_project = root.join("foreign-project");
                        fs::create_dir_all(&foreign_project).unwrap();
                        let foreign_project = foreign_project.canonicalize().unwrap();
                        fs::write(
                            data.join("project_metadata.json"),
                            serde_json::to_vec(&json!({
                                "project_path": foreign_project.to_string_lossy(),
                            }))
                            .unwrap(),
                        )
                        .unwrap();
                    }
                    "source_set" => {
                        fs::write(
                            data.join("memory/memory_items.json"),
                            serde_json::to_vec(&json!({"items": []})).unwrap(),
                        )
                        .unwrap();
                    }
                    _ => unreachable!(),
                }
            }
            false
        });
        assert!(outcome.is_err(), "{mutation}");
        assert!(
            outcome
                .unwrap_err()
                .to_string()
                .contains("source or owner changed during import"),
            "{mutation}"
        );
        assert!(injected.get(), "{mutation}");
        assert!(backup.exists(), "{mutation}");
        assert_eq!(memory.revision()?, 0, "{mutation}");
        assert_eq!(
            memory.inspect_legacy(&|| false)?.ownership,
            if mutation == "owner" {
                "conflict"
            } else {
                "unknown"
            },
            "{mutation}"
        );
        if mutation == "source_set" {
            assert!(
                memory
                    .inspect_legacy(&|| false)?
                    .issues
                    .iter()
                    .any(|issue| issue.contains("Both legacy SQLite and JSON exist")),
                "source_set"
            );
        }
        assert_eq!(
            source.query_row("SELECT COUNT(*) FROM memories", [], |row| row
                .get::<_, i64>(0))?,
            1,
            "{mutation}"
        );
        let backup_db = Connection::open_with_flags(&backup, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        assert_eq!(
            backup_db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?,
            "ok",
            "{mutation}"
        );
        drop(backup_db);
        drop(source);
        drop(memory);
        let reopened = MemoryStore::open_existing(&data, &project)?;
        let reopened = reopened.expect("fixture initialized native storage before import");
        assert_eq!(reopened.revision()?, 0, "{mutation}");
        assert!(
            reopened
                .load_items(&MemoryFilter::default(), &|| false)?
                .is_empty(),
            "{mutation}"
        );
        let native_path = data.join("memory/rust-3.0.sqlite3");
        assert!(native_path.exists(), "{mutation}");
        assert!(source_db.exists(), "legacy original must be preserved");
    }
    Ok(())
}

#[test]
fn memory_session_and_time_filters_exclude_ineffective_records() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let mut session = MemoryItem::new(
        "Secret session preference",
        "preference",
        "user",
        "explicit_statement",
    )?;
    session.scope = "session".into();
    session
        .metadata
        .insert("session_id".into(), json!("session-a"));
    memory.upsert(session, &|| false)?;
    for (content, from, to) in [
        ("Future preference", "2099-01-01T00:00:00Z", ""),
        (
            "Expired preference",
            "2000-01-01T00:00:00Z",
            "2001-01-01T00:00:00Z",
        ),
    ] {
        let mut item = MemoryItem::new(content, "preference", "user", "explicit_statement")?;
        item.created_at = "2000-01-01T00:00:00Z".into();
        item.valid_from = from.into();
        item.valid_to = to.into();
        memory.upsert(item, &|| false)?;
    }
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    assert!(
        memory
            .context(
                "preference",
                "session-b",
                100_000,
                &|text| text.len(),
                &|| false
            )?
            .records
            .is_empty()
    );
    assert_eq!(
        memory
            .context(
                "preference",
                "session-a",
                100_000,
                &|text| text.len(),
                &|| false
            )?
            .records
            .len(),
        1
    );
    assert_eq!(
        memory
            .load_items(
                &MemoryFilter {
                    as_of: "2000-06-01T00:00:00Z".into(),
                    ..MemoryFilter::default()
                },
                &|| false
            )?
            .len(),
        1
    );
    assert!(
        memory
            .load_items(
                &MemoryFilter {
                    as_of: "not-a-date".into(),
                    ..MemoryFilter::default()
                },
                &|| false
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn memory_concurrent_writes_and_corrections_are_serialized() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let threads = (0..8)
        .map(|index| {
            let memory = memory.clone();
            let barrier = barrier.clone();
            thread::spawn(move || -> Result<()> {
                barrier.wait();
                for entry in 0..8 {
                    memory.upsert(
                        MemoryItem::new(
                            &format!("record {index}/{entry}"),
                            "fact",
                            "user",
                            "explicit_statement",
                        )?,
                        &|| false,
                    )?;
                }
                Ok(())
            })
        })
        .collect::<Vec<_>>();
    for worker in threads {
        worker.join().unwrap()?;
    }
    assert_eq!(memory.revision()?, 64);
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        64
    );
    let original = memory.upsert(
        MemoryItem::new(
            "Single original",
            "preference",
            "user",
            "explicit_statement",
        )?,
        &|| false,
    )?;
    let workers = (0..2)
        .map(|index| {
            let memory = memory.clone();
            let id = original.id.clone();
            thread::spawn(move || {
                memory.correct(&id, &format!("correction {index}"), &[], &|| false)
            })
        })
        .collect::<Vec<_>>();
    let corrected = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(corrected.iter().filter(|item| item.is_some()).count(), 1);
    assert_eq!(memory.revision()?, 66);
    Ok(())
}

#[test]
fn memory_duplicate_evidence_merges_without_promoting_inferred_content() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let mut first = MemoryItem::new(
        "Same explicit preference",
        "preference",
        "user",
        "explicit_statement",
    )?;
    first.evidence.push(json!({"event_id":"one"}));
    let first = memory.upsert(first, &|| false)?;
    let mut second = MemoryItem::new(
        "Same explicit preference",
        "preference",
        "user",
        "explicit_statement",
    )?;
    second.evidence.push(json!({"event_id":"two"}));
    let second = memory.upsert(second, &|| false)?;
    assert_eq!(first.id, second.id);
    assert_eq!(second.evidence.len(), 2);
    let inferred = memory.upsert(
        MemoryItem::new(
            "Same explicit preference",
            "preference",
            "summarizer",
            "inferred_from_event",
        )?,
        &|| false,
    )?;
    assert_ne!(first.id, inferred.id);
    assert_eq!(inferred.provenance, "inferred_from_event");
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        2
    );
    let mut edited = first.clone();
    edited.content = "Silent overwrite".into();
    assert!(memory.upsert(edited, &|| false).is_err());
    Ok(())
}

#[test]
fn memory_redacts_fake_credentials_in_content_evidence_metadata_and_source() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let secret = format!("sk-{}", "a".repeat(24));
    let mut item = MemoryItem::new(
        &format!("credential={secret}"),
        "fact",
        &format!("source:{secret}"),
        "observed",
    )?;
    item.evidence.push(json!({"text":secret}));
    item.metadata
        .insert("note".into(), json!(format!("api_key={secret}")));
    let item = memory.upsert(item, &|| false)?;
    let encoded = serde_json::to_string(&item)?;
    assert!(!encoded.contains(&secret));
    assert!(encoded.contains("[REDACTED]"));
    let database = fs::read(&memory.database_path)?;
    assert!(
        !database
            .windows(secret.len())
            .any(|window| window == secret.as_bytes())
    );
    Ok(())
}

#[test]
fn memory_corrupt_and_future_rust_stores_are_preserved_and_fail_closed() -> Result<()> {
    let (root, project, data, memory) = fixture()?;
    let item = memory.upsert(
        MemoryItem::new("original", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let connection = Connection::open(&memory.database_path)?;
    connection.execute("UPDATE memories SET payload='{' WHERE id=?1", [&item.id])?;
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)
            .is_err()
    );
    connection.execute(
        "UPDATE memory_meta SET value='99' WHERE key='schema_version'",
        [],
    )?;
    drop(connection);
    let original = fs::read(&memory.database_path)?;
    assert!(MemoryStore::open(&data, &project).is_err());
    assert_eq!(fs::read(&memory.database_path)?, original);
    let corrupt_data = root.join("corrupt-data");
    fs::create_dir_all(corrupt_data.join("memory"))?;
    fs::write(
        corrupt_data.join("memory/rust-3.0.sqlite3"),
        b"not a database",
    )?;
    assert!(MemoryStore::open(&corrupt_data, &project).is_err());
    assert_eq!(
        fs::read(corrupt_data.join("memory/rust-3.0.sqlite3"))?,
        b"not a database"
    );
    Ok(())
}

#[test]
fn memory_cancellation_while_database_locked_is_bounded() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let blocker = Connection::open(&memory.database_path)?;
    blocker.execute_batch("BEGIN IMMEDIATE")?;
    let start = Instant::now();
    let calls = std::cell::Cell::new(0);
    let result = memory.upsert(
        MemoryItem::new("Never committed", "fact", "user", "explicit_statement")?,
        &|| {
            let count = calls.get() + 1;
            calls.set(count);
            count >= 4
        },
    );
    assert!(result.is_err());
    assert!(start.elapsed() < Duration::from_secs(2));
    blocker.execute_batch("ROLLBACK")?;
    assert_eq!(memory.revision()?, 0);
    Ok(())
}

#[test]
fn memory_hard_delete_removes_owned_payload_and_suppresses_readonly_original() -> Result<()> {
    let (root, project, data, memory) = fixture()?;
    let fresh = memory.upsert(
        MemoryItem::new(
            "new-only sensitive preference",
            "preference",
            "user",
            "explicit_statement",
        )?,
        &|| false,
    )?;
    assert!(memory.delete(&fresh.id, true, &|| false)?);
    assert!(memory.get(&fresh.id, true)?.is_none());
    assert!(memory.history(&fresh.id)?.is_empty());
    assert!(memory.upsert(fresh.clone(), &|| false).is_err());
    let mut legacy = MemoryItem::new(
        "legacy content retained only at its original source",
        "preference",
        "user",
        "explicit_statement",
    )?;
    legacy
        .metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    let old = legacy_fixture(&memory, &[legacy.clone()])?;
    let plan = memory.legacy_import_dry_run(&|| false)?;
    let backup = root.join("hard-before-import.sqlite3");
    memory.import_legacy(&plan.diagnostic.source_digest, &backup, &|| false)?;
    assert!(memory.delete(&legacy.id, true, &|| false)?);
    assert!(memory.get(&legacy.id, true)?.is_none());
    assert!(memory.history(&legacy.id)?.is_empty());
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    assert!(!memory.legacy_import_dry_run(&|| false)?.can_import);
    let owned =
        Connection::open_with_flags(&memory.database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    for table in ["memories", "memory_history", "memory_fts"] {
        let count: i64 = owned.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE id=?1"),
            [&legacy.id],
            |row| row.get(0),
        )?;
        assert_eq!(count, 0);
    }
    assert_eq!(
        old.query_row(
            "SELECT content FROM memories WHERE id=?1",
            [&legacy.id],
            |row| row.get::<_, String>(0)
        )?,
        legacy.content
    );
    assert!(backup.is_file());
    drop(memory);
    assert!(
        MemoryStore::open(&data, &project)?
            .get(&legacy.id, true)?
            .is_none()
    );
    Ok(())
}

#[test]
fn memory_native_events_consolidate_once_with_inferred_evidence_and_owner_isolation() -> Result<()>
{
    let (_, _, _, memory) = fixture()?;
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"Always prefer the packaged executable smoke test."}),
        "user",
        "session-a",
        &memory.workspace_id,
    );
    memory.append_event(event.clone(), &|| false)?;
    memory.append_event(event.clone(), &|| false)?;
    assert_eq!(memory.events_tail(200, &|| false)?.len(), 1);
    let created = memory.consolidate_recent(200, &|| false)?;
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].memory_type, "preference");
    assert_eq!(created[0].provenance, "inferred_from_event");
    assert_eq!(created[0].source_event_ids, vec![event.id.clone()]);
    assert_eq!(created[0].evidence[0]["event_id"], event.id);
    assert_eq!(created[0].metadata["session_id"], "session-a");
    let revision = memory.revision()?;
    assert!(memory.consolidate_recent(200, &|| false)?.is_empty());
    assert_eq!(memory.revision()?, revision);
    let mut foreign = event.clone();
    foreign.id = "evt_foreign".into();
    foreign.workspace_id = "another-project".into();
    assert!(memory.append_event(foreign, &|| false).is_err());
    let mut changed = event;
    changed.payload = json!({"content":"changed retry"});
    assert!(memory.append_event(changed, &|| false).is_err());
    Ok(())
}

#[test]
fn memory_consolidation_cancellation_is_atomic_and_tombstones_block_regeneration() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    for index in 0..3 {
        memory.append_event(
            MemoryEvent::new(
                "error",
                json!({"message":format!("synthetic failure {index}")}),
                "runtime",
                "s1",
                &memory.workspace_id,
            ),
            &|| false,
        )?;
    }
    let calls = std::cell::Cell::new(0);
    assert!(
        memory
            .consolidate_recent(200, &|| {
                let count = calls.get() + 1;
                calls.set(count);
                count >= 9
            })
            .is_err()
    );
    assert_eq!(memory.revision()?, 0);
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    let created = memory.consolidate_recent(200, &|| false)?;
    assert_eq!(created.len(), 3);
    memory.delete(&created[0].id, true, &|| false)?;
    assert!(memory.consolidate_recent(200, &|| false)?.is_empty());
    assert!(memory.get(&created[0].id, true)?.is_none());
    Ok(())
}

#[test]
fn memory_consolidation_deduplicated_events_cannot_regenerate_hard_deleted_memory() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    for _ in 0..2 {
        memory.append_event(
            MemoryEvent::new(
                "error",
                json!({"message":"same repeated failure"}),
                "runtime",
                "s1",
                &memory.workspace_id,
            ),
            &|| false,
        )?;
    }
    let created = memory.consolidate_recent(200, &|| false)?;
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        1
    );
    assert_eq!(
        memory
            .get(&created[0].id, false)?
            .unwrap()
            .source_event_ids
            .len(),
        2
    );
    memory.delete(&created[0].id, true, &|| false)?;
    assert!(memory.consolidate_recent(200, &|| false)?.is_empty());
    assert!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn memory_legacy_event_tail_checks_each_owner_and_preserves_untruncated_source() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let first = MemoryEvent::new(
        "user_message",
        json!({"content":"Always keep original event evidence."}),
        "user",
        "s1",
        &memory.workspace_id,
    );
    let second = MemoryEvent::new(
        "tool_result",
        json!({"tool_name":"command_exec","success":false,"error":"合成事件😀".repeat(20_000)}),
        "runtime",
        "s1",
        &memory.workspace_id,
    );
    let bytes = format!(
        "{}\n{}\n",
        serde_json::to_string(&first)?,
        serde_json::to_string(&second)?
    )
    .into_bytes();
    let path = memory.data_dir.join("memory/events.jsonl");
    fs::write(&path, &bytes)?;
    let tail = memory.events_tail(200, &|| false)?;
    assert_eq!(tail.len(), 2);
    assert_eq!(tail[1], second);
    let created = memory.consolidate_recent(200, &|| false)?;
    // "keep" also matches the frozen independent project-decision signal.
    assert_eq!(
        created
            .iter()
            .map(|item| item.memory_type.as_str())
            .collect::<Vec<_>>(),
        vec!["preference", "project_decision", "failure_experience"]
    );
    assert_eq!(fs::read(&path)?, bytes);
    let mut unknown = first;
    unknown.workspace_id.clear();
    fs::write(
        &path,
        format!(
            "{}\n{}\n",
            serde_json::to_string(&unknown)?,
            serde_json::to_string(&second)?
        ),
    )?;
    assert!(memory.events_tail(200, &|| false).is_err());
    assert!(memory.consolidate_recent(200, &|| false).is_err());
    Ok(())
}

#[test]
fn memory_independent_process_restart_preserves_effective_records() -> Result<()> {
    if let Some(data) = std::env::var_os("REVERIE_MEMORY_RESTART_DATA") {
        let project = PathBuf::from(
            std::env::var_os("REVERIE_MEMORY_RESTART_PROJECT").ok_or("Missing restart project.")?,
        );
        let id = std::env::var("REVERIE_MEMORY_RESTART_ID")?;
        let old_id = std::env::var("REVERIE_MEMORY_RESTART_OLD_ID")?;
        let memory = MemoryStore::open(Path::new(&data), &project)?;
        assert_eq!(
            memory.get(&id, false)?.unwrap().content,
            "effective after process restart"
        );
        assert!(memory.get(&old_id, false)?.is_none());
        assert_eq!(memory.get(&old_id, true)?.unwrap().status, "superseded");
        assert_eq!(memory.revision()?, 2);
        return Ok(());
    }
    let (_, project, data, memory) = fixture()?;
    let first = memory.upsert(
        MemoryItem::new(
            "before process restart",
            "preference",
            "user",
            "explicit_statement",
        )?,
        &|| false,
    )?;
    let current = memory
        .correct(&first.id, "effective after process restart", &[], &|| false)?
        .unwrap();
    drop(memory);
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command
        .args([
            "--exact",
            "memory::tests::memory_independent_process_restart_preserves_effective_records",
            "--nocapture",
        ])
        .env("REVERIE_MEMORY_RESTART_DATA", &data)
        .env("REVERIE_MEMORY_RESTART_PROJECT", &project)
        .env("REVERIE_MEMORY_RESTART_ID", &current.id)
        .env("REVERIE_MEMORY_RESTART_OLD_ID", &first.id);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let result = command.output()?;
    assert!(
        result.status.success(),
        "restart child failed: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[test]
fn memory_future_record_can_be_corrected_or_tombstoned_without_invalidating_store() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let mut future = MemoryItem::new(
        "scheduled preference",
        "preference",
        "user",
        "explicit_statement",
    )?;
    future.valid_from = "2099-01-01T00:00:00Z".into();
    let future = memory.upsert(future, &|| false)?;
    let corrected = memory
        .correct(&future.id, "effective correction", &[], &|| false)?
        .unwrap();
    assert_eq!(memory.get(&future.id, true)?.unwrap().status, "superseded");
    assert_eq!(
        memory.get(&corrected.id, false)?.unwrap().content,
        "effective correction"
    );
    let mut future = MemoryItem::new(
        "scheduled deletion",
        "preference",
        "user",
        "explicit_statement",
    )?;
    future.valid_from = "2099-01-01T00:00:00Z".into();
    let future = memory.upsert(future, &|| false)?;
    memory.delete(&future.id, false, &|| false)?;
    assert_eq!(memory.get(&future.id, true)?.unwrap().status, "deleted");
    assert_eq!(
        memory
            .load_items(&MemoryFilter::default(), &|| false)?
            .len(),
        1
    );
    Ok(())
}

#[test]
fn legacy_management_preview_reads_without_initializing_native_store() -> Result<()> {
    let root = std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?.join(".runtime/memory-native-tests"))
        .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project)?;
    let canonical_project_root = canonical_project(&project)?;
    let data = root.join("data");
    let legacy_dir = data.join("memory");
    fs::create_dir_all(&legacy_dir)?;
    let mut item = MemoryItem::new(
        "Unimported user memory",
        "fact",
        "user",
        "explicit_statement",
    )?;
    item.metadata.insert(
        "workspace_id".into(),
        json!(identity(&canonical_project_root)),
    );
    let source = legacy_dir.join("memory_items.json");
    fs::write(
        &source,
        serde_json::to_vec(&json!({"schema_version":null,"items":[item.clone()]}))?,
    )?;

    let preview =
        MemoryStore::legacy_management_preview(&data, &canonical_project_root, &|| false)?;
    assert_eq!(preview.diagnostic.ownership, "verified");
    assert_eq!(preview.diagnostic.record_count, 1);
    assert_eq!(preview.records, vec![item.clone()]);
    assert_eq!(preview.diagnostic.source_digest.len(), 64);
    assert!(!data.join("memory/rust-3.0.sqlite3").exists());
    assert!(!legacy_dir.join(".rust-3.0.lock").exists());
    let wire = serde_json::to_value(&preview)?;
    assert_eq!(wire["records"][0]["content"], item.content);

    let missing_data = root.join("not-created");
    let absent =
        MemoryStore::legacy_management_preview(&missing_data, &canonical_project_root, &|| false)?;
    assert_eq!(absent.diagnostic.ownership, "absent");
    assert!(!missing_data.exists());
    Ok(())
}

#[test]
fn legacy_import_dry_run_without_native_store_returns_reviewable_plan_without_writes() -> Result<()>
{
    let root = std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir()?.join(".runtime/memory-native-tests"))
        .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project)?;
    let canonical_project_root = canonical_project(&project)?;
    let data = root.join("data");
    let legacy_dir = data.join("memory");
    fs::create_dir_all(&legacy_dir)?;
    let mut item = MemoryItem::new(
        "Unimported user memory",
        "fact",
        "user",
        "explicit_statement",
    )?;
    item.metadata.insert(
        "workspace_id".into(),
        json!(identity(&canonical_project_root)),
    );
    let source = legacy_dir.join("memory_items.json");
    fs::write(
        &source,
        serde_json::to_vec(&json!({"schema_version":null,"items":[item.clone()]}))?,
    )?;
    let source_before = fs::read(&source)?;

    let legacy_preview =
        MemoryStore::legacy_management_preview(&data, &canonical_project_root, &|| false)?;
    let plan = MemoryStore::legacy_import_dry_run_without_native_store(
        &data,
        &canonical_project_root,
        &|| false,
    )?;

    assert!(plan.can_import, "{:?}", plan.diagnostic.issues);
    assert_eq!(plan.would_import, 1);
    assert_eq!(plan.would_preserve_history, 0);
    assert!(plan.destination_conflicts.is_empty());
    assert_eq!(plan.diagnostic.ownership, "verified");
    assert_eq!(
        plan.diagnostic.source_digest,
        legacy_preview.diagnostic.source_digest
    );
    assert_eq!(plan.diagnostic.records, vec![item]);
    assert_eq!(fs::read(&source)?, source_before);
    assert!(!data.join("memory/rust-3.0.sqlite3").exists());
    assert!(!legacy_dir.join(".rust-3.0.lock").exists());

    let missing_data = root.join("not-created");
    let absent = MemoryStore::legacy_import_dry_run_without_native_store(
        &missing_data,
        &canonical_project_root,
        &|| false,
    )?;
    assert!(!absent.can_import);
    assert_eq!(absent.diagnostic.ownership, "absent");
    assert!(!missing_data.exists());

    let existing_native_data = root.join("existing-native");
    let existing_native_memory = existing_native_data.join("memory");
    fs::create_dir_all(&existing_native_memory)?;
    let native_database = existing_native_memory.join("rust-3.0.sqlite3");
    fs::write(&native_database, b"leave native store unopened")?;
    let native_before = fs::read(&native_database)?;
    assert!(
        MemoryStore::legacy_import_dry_run_without_native_store(
            &existing_native_data,
            &canonical_project_root,
            &|| false,
        )
        .is_err()
    );
    assert_eq!(fs::read(&native_database)?, native_before);
    assert!(!existing_native_memory.join(".rust-3.0.lock").exists());
    Ok(())
}

#[test]
fn raw_management_snapshot_returns_native_items_and_linked_events_without_projection() -> Result<()>
{
    let (_, _, data, mut memory) = fixture()?;
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"user-only evidence remains stored","audience":["user"]}),
        "user",
        "session-1",
        &memory.workspace_id,
    );
    let event = memory.append_event(event, &|| false)?;
    let mut item = MemoryItem::new(
        "model projection summary",
        "fact",
        "user",
        "inferred_from_event",
    )?;
    item.source_event_ids.push(event.id.clone());
    let item = memory.upsert(item, &|| false)?;

    let mut legacy = MemoryItem::new(
        "Legacy management record",
        "fact",
        "user",
        "explicit_statement",
    )?;
    legacy
        .metadata
        .insert("workspace_id".into(), json!(memory.workspace_id));
    fs::write(
        data.join("memory/memory_items.json"),
        serde_json::to_vec(&json!({"items":[legacy.clone()]}))?,
    )?;

    let projector_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls = std::sync::Arc::clone(&projector_calls);
    memory.event_projector = Some(std::sync::Arc::new(move |_| {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(None)
    }));
    assert!(memory.model_item(item.clone(), &|| false)?.is_none());
    projector_calls.store(0, std::sync::atomic::Ordering::SeqCst);

    let snapshot = memory.management_snapshot(&|| false)?;
    assert_eq!(snapshot.native_revision, 1);
    assert_eq!(snapshot.native_items, vec![item]);
    assert_eq!(
        snapshot.linked_events.get(&event.id).unwrap().payload["content"],
        "user-only evidence remains stored"
    );
    assert!(!snapshot.native_model_projection_applied);
    assert!(snapshot.native_payloads_returned_as_stored);
    assert_eq!(projector_calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(snapshot.legacy.records, vec![legacy]);
    assert_eq!(snapshot.legacy.diagnostic.source_digest.len(), 64);
    let wire = serde_json::to_value(snapshot)?;
    assert_eq!(wire["native_model_projection_applied"], false);
    assert_eq!(wire["native_payloads_returned_as_stored"], true);
    assert_eq!(
        wire["legacy"]["records"][0]["content"],
        "Legacy management record"
    );
    Ok(())
}

#[test]
fn managed_correction_and_deletion_use_revision_cas_and_keep_event_links() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let source_event = MemoryEvent::new(
        "user_message",
        json!({"content":"original source evidence"}),
        "user",
        "session-1",
        &memory.workspace_id,
    );
    let source_event = memory.append_event(source_event, &|| false)?;
    let mut item = MemoryItem::new("Original memory", "fact", "user", "explicit_statement")?;
    item.source_event_ids.push(source_event.id.clone());
    let item = memory.upsert(item, &|| false)?;
    let actor = MemoryManagementActor::from_trusted_host("user", "memory-sdk")?;

    let conflict = memory
        .correct_managed(
            &MemoryCorrectionRequest {
                memory_id: item.id.clone(),
                content: "Stale correction".into(),
                tags: vec![],
                expected_native_revision: 0,
            },
            &actor,
            &|| false,
        )
        .unwrap_err();
    assert_eq!(
        conflict.downcast_ref::<MemoryRevisionConflict>(),
        Some(&MemoryRevisionConflict {
            expected_native_revision: 0,
            actual_native_revision: 1,
        })
    );
    assert_eq!(memory.revision()?, 1);
    assert_eq!(
        memory.get(&item.id, true)?.unwrap().content,
        "Original memory"
    );
    assert_eq!(memory.history(&item.id)?.len(), 1);
    assert_eq!(memory.events_tail(10, &|| false)?.len(), 1);

    let cancellation_checks = std::cell::Cell::new(0);
    let cancelled = memory.correct_managed(
        &MemoryCorrectionRequest {
            memory_id: item.id.clone(),
            content: "Cancelled correction".into(),
            tags: vec![],
            expected_native_revision: 1,
        },
        &actor,
        &|| {
            let next = cancellation_checks.get() + 1;
            cancellation_checks.set(next);
            next >= 3
        },
    );
    assert!(cancelled.is_err());
    assert_eq!(memory.revision()?, 1);
    assert_eq!(
        memory.get(&item.id, true)?.unwrap().content,
        "Original memory"
    );
    assert_eq!(memory.history(&item.id)?.len(), 1);
    assert_eq!(memory.events_tail(10, &|| false)?.len(), 1);

    let corrected = memory.correct_managed(
        &MemoryCorrectionRequest {
            memory_id: item.id.clone(),
            content: "Corrected memory".into(),
            tags: vec!["reviewed".into()],
            expected_native_revision: 1,
        },
        &actor,
        &|| false,
    )?;
    assert_eq!(corrected.native_revision, 2);
    let replacement = corrected.value.unwrap();
    assert_eq!(replacement.content, "Corrected memory");
    assert!(replacement.source_event_ids.contains(&source_event.id));
    let correction_event = memory
        .events_tail(10, &|| false)?
        .into_iter()
        .find(|event| event.event_type == "memory_corrected")
        .unwrap();
    assert_eq!(correction_event.actor, "user");
    assert_eq!(correction_event.payload["source"], "memory-sdk");

    let conflict = memory
        .delete_managed(
            &MemoryDeletionRequest {
                memory_id: replacement.id.clone(),
                hard: true,
                expected_native_revision: 1,
            },
            &actor,
            &|| false,
        )
        .unwrap_err();
    assert_eq!(
        conflict.downcast_ref::<MemoryRevisionConflict>(),
        Some(&MemoryRevisionConflict {
            expected_native_revision: 1,
            actual_native_revision: 2,
        })
    );
    assert_eq!(memory.revision()?, 2);
    assert!(memory.get(&replacement.id, true)?.is_some());

    let deleted = memory.delete_managed(
        &MemoryDeletionRequest {
            memory_id: replacement.id.clone(),
            hard: true,
            expected_native_revision: 2,
        },
        &actor,
        &|| false,
    )?;
    assert!(deleted.value);
    assert_eq!(deleted.native_revision, 3);
    assert!(memory.get(&replacement.id, true)?.is_none());
    let snapshot = memory.management_snapshot(&|| false)?;
    assert!(
        snapshot
            .retained_event_links
            .iter()
            .any(|link| link.memory_id == replacement.id && link.event_id == source_event.id)
    );
    let deletion_event = snapshot
        .linked_events
        .values()
        .find(|event| event.event_type == "memory_deleted")
        .unwrap();
    assert_eq!(deletion_event.actor, "user");
    assert_eq!(deletion_event.payload["source"], "memory-sdk");
    assert!(
        snapshot
            .retained_event_links
            .iter()
            .any(|link| { link.memory_id == replacement.id && link.event_id == deletion_event.id })
    );
    assert_eq!(snapshot.native_revision, 3);
    assert_eq!(memory.status()?["hard_delete"]["secure_erase"], false);
    Ok(())
}

#[test]
fn managed_correction_events_redact_credentials_without_normalizing_safe_bytes() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    let original = memory.upsert(
        MemoryItem::new("Original memory", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let actor = MemoryManagementActor::from_trusted_host("user", "memory-sdk")?;
    let raw = "  api_key=MEMORY_MANAGEMENT_SYNTHETIC_CREDENTIAL\r\n中😀  ";
    let corrected = memory.correct_managed(
        &MemoryCorrectionRequest {
            memory_id: original.id,
            content: raw.into(),
            tags: vec![],
            expected_native_revision: memory.revision()?,
        },
        &actor,
        &|| false,
    )?;
    let replacement = corrected.value.unwrap();
    assert_eq!(replacement.content, "[REDACTED]\r\n中😀");
    let event_id = replacement.source_event_ids.last().unwrap();
    let event = memory.get_event(event_id, &|| false)?.unwrap();
    assert_eq!(event.payload["content"], "  [REDACTED]\r\n中😀  ");
    assert!(!serde_json::to_string(&event)?.contains("MEMORY_MANAGEMENT_SYNTHETIC_CREDENTIAL"));
    Ok(())
}

#[test]
fn memory_recall_large_public_limit_keeps_the_normal_result_cap() -> Result<()> {
    let (_, _, _, memory) = fixture()?;
    for index in 0..53 {
        let mut item = MemoryItem::new(
            &format!("cache_marker 记忆 恢复 记录 {index}"),
            "fact",
            "user",
            "explicit_statement",
        )?;
        item.id = format!("rank_{index:02}");
        memory.upsert(item, &|| false)?;
    }
    let ids = |limit| -> Result<Vec<String>> {
        let (_, hits, _) =
            memory.recall_snapshot("cache_marker", &MemoryFilter::default(), limit, &|| false)?;
        Ok(hits.into_iter().map(|hit| hit.item.id).collect())
    };
    let bounded = ids(500)?;
    assert_eq!(bounded.len(), 50);
    assert_eq!(ids(usize::MAX)?, bounded);
    Ok(())
}

#[test]
fn memory_diversity_rechecks_new_and_skipped_hits_in_stable_order() -> Result<()> {
    let hit = |id: usize, content: &str, score: f64| MemorySearchHit {
        item: MemoryItem {
            id: format!("{id:02}"),
            content: content.into(),
            ..Default::default()
        },
        score,
        reasons: vec![],
        components: Default::default(),
    };
    let mut hits: Vec<_> = (0..40).map(|i| hit(i, "缓存 恢复", 5.0)).collect();
    // Only the first 40 can compete each round. 41 is distinct from 40
    // but duplicates the first selection. Equal utilities keep ID order.
    hits.push(hit(40, "索引 视图", 4.9));
    hits.push(hit(41, "缓存 恢复", 4.8));
    hits.push(hit(42, "review agenda", 4.7));
    let selected = retrieval::select_diverse(hits.clone(), 5, &|| false)?;
    assert_eq!(
        selected
            .iter()
            .map(|h| h.item.id.as_str())
            .collect::<Vec<_>>(),
        ["00", "40", "01", "42", "02"]
    );
    let checks = std::cell::Cell::new(0);
    let cancelled = retrieval::select_diverse(hits, 5, &|| {
        checks.set(checks.get() + 1);
        checks.get() >= 10
    });
    assert!(cancelled.unwrap_err().to_string().contains("cancelled"));
    Ok(())
}

#[test]
fn memory_initialization_process_exit_preserves_a_restartable_store() -> Result<()> {
    if let Some(root) = std::env::var_os("REVERIE_MEMORY_INIT_EXIT_FIXTURE") {
        let root = PathBuf::from(root);
        let data = root.join("new-data");
        let _ = MemoryStore::open_with_cancel(&data, &root.join("project"), &|| {
            if data.join("memory").read_dir().is_ok_and(|mut files| {
                files.any(|entry| entry.is_ok_and(|entry| entry.file_name() != ".rust-3.0.lock"))
            }) {
                std::process::exit(43);
            }
            false
        });
        panic!("initialization never reached the write boundary");
    }
    let (root, project, _, _) = fixture()?;
    let result = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "memory::tests::memory_initialization_process_exit_preserves_a_restartable_store",
        ])
        .env("REVERIE_MEMORY_INIT_EXIT_FIXTURE", &root)
        .status()?;
    assert_eq!(result.code(), Some(43));
    let data = root.join("new-data");
    assert!(MemoryStore::open_existing(&data, &project)?.is_none());
    assert_eq!(MemoryStore::open(&data, &project)?.revision()?, 0);
    Ok(())
}

#[test]
fn memory_repeated_tool_soft_delete_does_not_append_a_second_event() -> Result<()> {
    let (_, project, data, store) = fixture()?;
    let item = store.upsert(
        MemoryItem::new("same delete", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let os = MemoryOs { store };
    let request = json!({"action":"delete","memory_id":item.id});
    for _ in 0..2 {
        assert_eq!(os.manage(&request, "session", &|| false)?["deleted"], true);
    }
    let reopened = MemoryStore::open(&data, &project)?;
    assert_eq!(reopened.revision()?, 2);
    assert_eq!(reopened.history(&item.id)?.len(), 2);
    assert_eq!(reopened.event_status()?["native_count"], 1);
    Ok(())
}

#[test]
fn memory_auto_consolidation_only_consumes_the_committed_event() -> Result<()> {
    let (_, _, _, store) = fixture()?;
    let os = MemoryOs { store };
    let event = |text: &str| {
        MemoryEvent::new(
            "user_message",
            json!({"content":text}),
            "user",
            "session",
            &os.store.workspace_id,
        )
    };
    os.record_event(event("Always use deferred rendering."), false, &|| false)?;
    let current = event("Prefer fresh fixtures.");
    for _ in 0..2 {
        os.record_event(current.clone(), true, &|| false)?;
    }
    let rows = os.store.load_items(&MemoryFilter::default(), &|| false)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source_event_ids, vec![current.id]);
    assert_eq!(os.store.consolidate_recent(20, &|| false)?.len(), 1);
    assert_eq!(os.store.revision()?, 2);
    Ok(())
}

#[test]
fn memory_supersession_cannot_extend_an_expired_interval() -> Result<()> {
    for correct in [true, false] {
        let (_, _, _, store) = fixture()?;
        let mut old = MemoryItem::new("expired", "fact", "user", "explicit_statement")?;
        old.created_at = "2000-01-01T00:00:00Z".into();
        old.updated_at = old.created_at.clone();
        old.valid_from = old.created_at.clone();
        old.valid_to = "2001-01-01T00:00:00Z".into();
        let old = store.upsert(old, &|| false)?;
        if correct {
            store.correct(&old.id, "fresh", &[], &|| false)?.unwrap();
        } else {
            store.supersede(
                std::slice::from_ref(&old.id),
                MemoryItem::new("fresh", "fact", "user", "explicit_statement")?,
                &|| false,
            )?;
        }
        let filter = MemoryFilter {
            as_of: "2002-01-01T00:00:00Z".into(),
            ..Default::default()
        };
        assert!(store.load_items(&filter, &|| false)?.is_empty());
        assert_eq!(store.get(&old.id, true)?.unwrap().valid_to, old.valid_to);
    }
    Ok(())
}

#[test]
fn memory_private_conflicts_are_only_visible_to_the_owning_session() -> Result<()> {
    let (_, _, _, store) = fixture()?;
    let os = MemoryOs { store };
    for content in ["use red", "use green"] {
        os.manage(
            &json!({"action":"remember","scope":"session","content":content,"topic":"colour"}),
            "author",
            &|| false,
        )?;
    }
    let conflicts = |s: &str| os.manage(&json!({"action":"conflicts"}), s, &|| false);
    assert_eq!(conflicts("elsewhere")?["conflicts"], json!([]));
    assert_eq!(
        conflicts("author")?["conflicts"].as_array().unwrap().len(),
        1
    );
    Ok(())
}

#[test]
fn memory_projected_out_records_cannot_consume_list_slots_or_reappear_as_conflicts() -> Result<()> {
    let (_, _, _, store) = fixture()?;
    let mut visible = MemoryItem::new("stable", "fact", "user", "explicit_statement")?;
    visible.updated_at = "2001-01-01T00:00:00Z".into();
    let visible = store.upsert(visible, &|| false)?;
    let mut hidden = MemoryItem::new(
        "private obsolete body",
        "preference",
        "user",
        "inferred_from_event",
    )?;
    hidden.metadata.insert("topic".into(), json!("render"));
    let hidden = store.upsert(hidden, &|| false)?;
    let os = MemoryOs { store }.with_event_projector(std::sync::Arc::new(|_| Ok(None)));
    let list = os.manage(&json!({"action":"list","limit":1}), "s", &|| false)?;
    let result=os.manage(&json!({"action":"remember","memory_type":"preference","topic":"render","content":"new rendering"}),"s",&||false)?;
    assert_eq!(result["conflicts"], json!([]));
    assert!(!result.to_string().contains(&hidden.id));
    assert_eq!(list["memories"][0]["id"], visible.id);
    assert_eq!(os.store.get(&hidden.id, false)?.unwrap(), hidden);
    Ok(())
}

#[test]
fn memory_only_evolution_can_assert_validated_or_confirmed_provenance() -> Result<()> {
    let (_, _, _, store) = fixture()?;
    let os = MemoryOs { store };
    for provenance in ["validated_feedback", "user_confirmed_feedback"] {
        assert!(
            os.manage(
                &json!({"action":"remember","provenance":provenance,"content":"unreviewed"}),
                "s",
                &|| false
            )
            .is_err()
        );
    }
    assert_eq!(os.store.revision()?, 0);
    assert_eq!(os.store.event_status()?["native_count"], 0);
    Ok(())
}

#[test]
fn memory_evaluation_only_application_links_receipt_after_restart() -> Result<()> {
    let (_, project, data, store) = fixture()?;
    let os = MemoryOs { store };
    for target in [
        "workflow_memory",
        "tool_manifest_guidance",
        "retrieval_ranking",
        "prompt_digest",
    ] {
        let proposal = os.evolve(
            &json!({"action":"propose","target":target,"feedback":"Check the fixture."}),
            "s",
            false,
            &|| false,
        )?;
        let id = &proposal["proposal"]["id"];
        os.evolve(
            &json!({"action":"evaluate","proposal_id":id,"score":0.7}),
            "s",
            false,
            &|| false,
        )?;
        let apply = json!({"action":"apply","proposal_id":id});
        let first = os.evolve(&apply, "s", false, &|| false)?;
        let reopened = MemoryOs::open(&data, &project)?;
        let again = reopened.evolve(&apply, "s", false, &|| false)?;
        assert_eq!(again["already_applied"], true);
        assert_eq!(first["memory"], again["memory"]);
        let memory = &again["memory"];
        let event_id = memory["source_event_ids"][0]
            .as_str()
            .expect("application event link");
        assert_eq!(memory["evidence"][0]["event_id"], event_id);
        let event = reopened.store.get_event(event_id, &|| false)?.unwrap();
        assert_eq!(event.event_type, "learning_proposal_applied");
        assert_eq!(&event.payload["proposal_id"], id);
        assert_eq!(event.payload["memory_id"], memory["id"]);
    }
    assert_eq!(os.store.revision()?, 4);
    assert_eq!(os.store.event_status()?["native_count"], 4);
    Ok(())
}

#[test]
fn memory_history_suppression_checks_the_emitted_auto_prefix() -> Result<()> {
    let (_, project, data, _) = fixture()?;
    let index = MemoryIndexer::new(&data, &project)?;
    let excluded = format!("always {}Σ", "Ο".repeat(472));
    let sources = [index.snapshot(
        "s1",
        1,
        "2001-01-01T00:00:00Z",
        vec![json!({"role":"user","content":format!("{excluded}Α")})],
    )];
    for cached in [false, true] {
        if cached {
            index.rebuild(&sources, 0, &|| false)?;
        }
        let before = index.query(&sources, "", 1, 16000, &[], &|| false)?;
        assert_eq!(before["auto_memory"][0]["content"], excluded);
        let result = index.query(
            &sources,
            "",
            1,
            16000,
            std::slice::from_ref(&excluded),
            &|| false,
        )?;
        assert_eq!(result["auto_memory"], json!([]));
    }
    Ok(())
}

#[test]
fn memory_generation_rejects_changed_sources_at_the_publication_boundary() -> Result<()> {
    let (_, project, data, _) = fixture()?;
    let index = MemoryIndexer::new(&data, &project)?;
    let first = [index.snapshot(
        "s1",
        1,
        "2001-01-01T00:00:00Z",
        vec![json!({"role":"user","content":"original"})],
    )];
    index.rebuild(&first, 0, &|| false)?;
    let changed = [index.snapshot(
        "s1",
        2,
        "2001-01-02T00:00:00Z",
        vec![json!({"role":"user","content":"new"})],
    )];
    let checked = std::cell::Cell::new(false);
    let validate = || -> Result<()> {
        checked.set(true);
        Err("source session was deleted".into())
    };
    let result = index.rebuild_checked(&changed, 1, &|| false, validate);
    assert!(
        result.is_err(),
        "published a generation from a deleted session"
    );
    assert!(checked.get());
    assert_eq!(index.status()?["revision"], 1);
    struct Guard<'a>(&'a MemoryIndexer, u64);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            assert_eq!(self.0.status().unwrap()["revision"], self.1);
        }
    }
    index.rebuild_checked(&changed, 1, &|| false, || Ok(Guard(&index, 2)))?;
    let fresh = MemoryIndexer::new(&data.join("fresh"), &project)?;
    let stop = std::cell::Cell::new(false);
    assert!(
        fresh
            .rebuild_checked(&first, 0, &|| stop.get(), || {
                stop.set(true);
                Ok(())
            })
            .is_err()
    );
    assert!(!fresh.database_path.exists());
    fresh.rebuild_checked(&first, 0, &|| false, || Ok(Guard(&fresh, 1)))?;
    Ok(())
}

#[test]
fn memory_connection_contention_before_begin_is_cancellable() -> Result<()> {
    let (_, _, _, store) = fixture()?;
    let blocker = Connection::open(&store.database_path)?;
    blocker.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE;")?;
    let start = Instant::now();
    let err = store
        .upsert(
            MemoryItem::new("contended", "fact", "user", "explicit_statement")?,
            &|| start.elapsed() >= Duration::from_millis(400),
        )
        .unwrap_err();
    assert!(err.to_string().contains("cancelled"), "{err}");
    drop(blocker);
    assert_eq!(store.revision()?, 0);
    Ok(())
}

#[test]
fn memory_assembler_counts_only_records_in_the_final_package() -> Result<()> {
    let (_, _, _, store) = fixture()?;
    let item = store.upsert(
        MemoryItem::new("journal", "instruction", "user", "explicit_statement")?,
        &|| false,
    )?;
    let os = MemoryOs { store };
    let assemble = |limit| {
        os.assemble(
            AssemblyInput {
                query: "journal",
                session_id: "s",
                code_evidence: &[],
                recent_messages: &[],
                max_tokens: limit,
            },
            &|text| {
                let header = usize::from(text.contains("[REVERIE CONTEXT ENGINE MEMORY PACKAGE]"));
                let memory = usize::from(text.contains("[REVERIE PROJECT MEMORY EVIDENCE]"));
                header * 72 + memory * 35
            },
            &|| false,
        )
    };
    let small = assemble(100)?;
    assert!(small.records.is_empty());
    assert_eq!(os.store.get(&item.id, false)?.unwrap().access_count, 0);
    assert_eq!(assemble(120)?.records.len(), 1);
    assert_eq!(os.store.get(&item.id, false)?.unwrap().access_count, 1);
    Ok(())
}

#[test]
fn memory_legacy_projected_event_is_resolved_after_restart_without_copying_source() -> Result<()> {
    let (_, project, data, store) = fixture()?;
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"Always prefer Vulkan backend."}),
        "user",
        "s",
        &store.workspace_id,
    );
    let path = data.join("memory/events.jsonl");
    let bytes = serde_json::to_vec(&event)?;
    fs::write(&path, &bytes)?;
    let item = store.consolidate_recent(10, &|| false)?.remove(0);
    let os = MemoryOs::open(&data, &project)?
        .with_event_projector(std::sync::Arc::new(|event| Ok(Some(event.clone()))));
    let get = || os.manage(&json!({"action":"get","memory_id":item.id}), "s", &|| false);
    assert_eq!(get()?["memory"]["content"], item.content);
    assert_eq!(fs::read(&path)?, bytes);
    assert_eq!(os.store.event_status()?["native_count"], 0);
    let mut foreign = event.clone();
    foreign.workspace_id = "other".into();
    fs::write(&path, serde_json::to_vec(&foreign)?)?;
    assert!(get().is_err());
    let mut changed = event.clone();
    changed.payload = json!({"content":"Always use a different backend."});
    fs::write(
        &path,
        format!(
            "{}\n{}",
            serde_json::to_string(&event)?,
            serde_json::to_string(&changed)?
        ),
    )?;
    assert!(get().is_err());
    Ok(())
}

#[test]
fn memory_imported_decision_event_is_not_recreated_after_erasure() -> Result<()> {
    let (root, project, data, store) = fixture()?;
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"We decided to use Vulkan."}),
        "user",
        "s",
        &store.workspace_id,
    );
    fs::write(
        data.join("memory/events.jsonl"),
        serde_json::to_vec(&event)?,
    )?;
    let mut item = MemoryItem::new("legacy decision", "decision", "user", "inferred_from_event")?;
    item.memory_type = "decision".into();
    item.metadata
        .insert("workspace_id".into(), json!(store.workspace_id));
    item.source_event_ids.push(event.id);
    fs::write(
        data.join("memory/memory_items.json"),
        serde_json::to_vec(&json!({"items":[item]}))?,
    )?;
    let plan = store.legacy_import_dry_run(&|| false)?;
    store.import_legacy(
        &plan.diagnostic.source_digest,
        &root.join("backup.json"),
        &|| false,
    )?;
    assert!(store.delete(&item.id, true, &|| false)?);
    let reopened = MemoryStore::open(&data, &project)?;
    for _ in 0..2 {
        assert!(reopened.consolidate_recent(10, &|| false)?.is_empty());
    }
    assert!(
        reopened
            .load_items(&MemoryFilter::default(), &|| false)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn memory_imported_proposals_require_an_id_and_reciprocal_memory_identity() -> Result<()> {
    let (root, _, data, store) = fixture()?;
    let unrelated = store.upsert(
        MemoryItem::new("independent", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let os = MemoryOs { store };
    let mut proposal = os.evolve(
        &json!({"action":"propose","feedback":"check output","target":"workflow_memory"}),
        "s",
        false,
        &|| false,
    )?["proposal"]
        .clone();
    let path = data.join("memory/learning_proposals.json");
    proposal["id"] = json!("legacy-1");
    proposal["status"] = json!("applied");
    proposal["applied_memory_id"] = json!(unrelated.id);
    fs::write(&path, serde_json::to_vec(&json!({"proposals":[proposal]}))?)?;
    let plan = os.feedback_import_dry_run(&|| false)?;
    os.import_feedback_legacy(
        plan["source_sha256"].as_str().unwrap(),
        &root.join("feedback.json"),
        &|| false,
    )?;
    assert!(
        os.evolve(
            &json!({"action":"apply","proposal_id":"legacy-1"}),
            "s",
            false,
            &|| false
        )
        .is_err()
    );
    proposal["id"] = json!(" ");
    fs::write(&path, serde_json::to_vec(&json!({"proposals":[proposal]}))?)?;
    assert!(os.feedback_import_dry_run(&|| false).is_err());
    assert_eq!(os.store.revision()?, 1);
    Ok(())
}

#[test]
fn memory_audit_preserves_remember_event_tags_after_restart() -> Result<()> {
    let (_, project, data, store) = fixture()?;
    let os = MemoryOs { store };
    let result = os.manage(
        &json!({"action":"remember","content":"example","tags":["render","偏好"]}),
        "s",
        &|| false,
    )?;
    let id = result["memory"]["source_event_ids"][0].as_str().unwrap();
    let event = MemoryStore::open(&data, &project)?
        .get_event(id, &|| false)?
        .unwrap();
    assert_eq!(event.tags, vec!["render", "偏好"]);
    Ok(())
}

#[test]
fn memory_page_limit_rolls_back_event_record_fts_and_revision() -> Result<()> {
    let (_, project, data, store) = fixture()?;
    let original = store.upsert(
        MemoryItem::new("preserve", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let event = MemoryEvent::new(
        "user_message",
        json!({"content":"never committed"}),
        "user",
        "s",
        &store.workspace_id,
    );
    // Exercise SQLite's capacity limit without consuming the machine's free space.
    let error = store
        .write(&|| false, |tx, next| {
            events::insert_event(tx, &event)?;
            let pages: i64 = tx.query_row("PRAGMA page_count", [], |row| row.get(0))?;
            let cap: i64 = tx.query_row(&format!("PRAGMA max_page_count={pages}"), [], |row| {
                row.get(0)
            })?;
            assert_eq!(pages, cap);
            let mut item = original.clone();
            item.content = "overflow".repeat(131072);
            put(tx, &item, next, "upsert")?;
            Ok(((), true))
        })
        .unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<rusqlite::Error>()
            .and_then(rusqlite::Error::sqlite_error_code),
        Some(rusqlite::ErrorCode::DiskFull),
        "{error}"
    );
    let reopened = MemoryStore::open(&data, &project)?;
    assert_eq!(reopened.revision()?, 1);
    assert_eq!(reopened.get(&original.id, true)?.unwrap(), original);
    assert_eq!(reopened.history(&original.id)?.len(), 1);
    assert!(reopened.get_event(&event.id, &|| false)?.is_none());
    let hits: i64 = reopened.connect_readonly()?.query_row(
        "SELECT count(*) FROM memory_fts WHERE memory_fts MATCH 'preserve'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(hits, 1);
    Ok(())
}

#[cfg(windows)]
#[test]
fn memory_readonly_file_rejects_mutation_without_changing_snapshot() -> Result<()> {
    let (_, project, data, store) = fixture()?;
    let item = store.upsert(
        MemoryItem::new("read only", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let original = fs::metadata(&store.database_path)?.permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&store.database_path, readonly)?;
    let result = store.correct(&item.id, "not writable", &[], &|| false);
    fs::set_permissions(&store.database_path, original)?;
    assert!(result.is_err());
    let reopened = MemoryStore::open(&data, &project)?;
    assert_eq!(reopened.revision()?, 1);
    assert_eq!(reopened.get(&item.id, false)?.unwrap(), item);
    Ok(())
}

#[test]
fn memory_process_exit_rolls_back_uncommitted_event_and_record() -> Result<()> {
    if let Some(root) = std::env::var_os("REVERIE_MEMORY_CRASH_CASE") {
        let root = PathBuf::from(root);
        assert_eq!(
            fs::read(root.join("interrupt.marker"))?,
            b"synthetic-memory-test"
        );
        let store = MemoryStore::open(&root.join("data"), &root.join("project"))?;
        store.write(&|| false, |tx, next| -> Result<((), bool)> {
            let event = MemoryEvent::new(
                "user_message",
                json!({"content":"uncommitted"}),
                "user",
                "s",
                &store.workspace_id,
            );
            events::insert_event(tx, &event)?;
            let item = store.prepare(MemoryItem::new(
                "uncommitted",
                "fact",
                "user",
                "explicit_statement",
            )?)?;
            put(tx, &item, next, "upsert")?;
            tx.execute_batch("UPDATE memory_meta SET value='2' WHERE key='revision'")?;
            std::process::exit(47)
        })?;
        panic!("transaction did not exit");
    }
    let (root, project, data, store) = fixture()?;
    fs::write(root.join("interrupt.marker"), b"synthetic-memory-test")?;
    let item = store.upsert(
        MemoryItem::new("preserved", "fact", "user", "explicit_statement")?,
        &|| false,
    )?;
    let output = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "memory::tests::memory_process_exit_rolls_back_uncommitted_event_and_record",
        ])
        .env("REVERIE_MEMORY_CRASH_CASE", &root)
        .output()?;
    assert_eq!(output.status.code(), Some(47), "{output:?}");
    let reopened = MemoryStore::open(&data, &project)?;
    assert_eq!(reopened.revision()?, 1);
    assert_eq!(reopened.event_status()?["native_count"], 0);
    assert_eq!(
        reopened.load_items(&MemoryFilter::default(), &|| false)?,
        vec![item]
    );
    assert_eq!(
        reopened
            .connect_readonly()?
            .query_row("SELECT count(*) FROM memory_history", [], |r| r
                .get::<_, i64>(0))?,
        1
    );
    Ok(())
}

#[test]
fn memory_large_wal_backup_restores_into_an_independent_store() -> Result<()> {
    let (root, project, _, store) = fixture()?;
    let db = legacy_fixture(&store, &[])?;
    let mut item = MemoryItem::new("保存 Vulkan 渲染配置", "fact", "user", "explicit_statement")?;
    item.extra.insert(
        "legacy_extension".into(),
        json!({"nested":"a".repeat(4096)}),
    );
    item.metadata
        .insert("workspace_id".into(), json!(store.workspace_id));
    db.execute_batch("BEGIN IMMEDIATE")?;
    for index in 0..1024 {
        item.id = format!("legacy-{index:04}");
        item.content = format!("Vulkan 渲染配置 {index}");
        db.execute(
            "INSERT INTO memories VALUES(?1,?2,?3,?4,?5,?6,'[]',?7,?8,?9)",
            params![
                item.id,
                item.fingerprint(),
                item.scope,
                item.memory_type,
                item.status,
                item.content,
                item.confidence,
                item.updated_at,
                serde_json::to_string(&item)?
            ],
        )?;
    }
    db.execute_batch("COMMIT")?;
    let backup = root.join("backup.sqlite3");
    let plan = store.legacy_import_dry_run(&|| false)?;
    assert_eq!(plan.would_import, 1024);
    let receipt = store.import_legacy(&plan.diagnostic.source_digest, &backup, &|| false)?;
    assert_eq!(receipt["imported"], 1024);
    assert_eq!(
        receipt["backup"]["sha256"],
        hex(&sha2::Sha256::digest(fs::read(&backup)?))
    );
    let restored_data = root.join("restored");
    let restored = MemoryStore::open(&restored_data, &project)?;
    fs::copy(&backup, restored_data.join("memory/memory.sqlite3"))?;
    let restored_plan = restored.legacy_import_dry_run(&|| false)?;
    assert_eq!(
        restored_plan.diagnostic.source_digest,
        plan.diagnostic.source_digest
    );
    assert_eq!(restored_plan.diagnostic.records, plan.diagnostic.records);
    assert_eq!(restored.revision()?, 0);
    assert_eq!(restored.get(&item.id, false)?, Some(item.clone()));
    assert_eq!(store.get(&item.id, false)?, Some(item));
    assert_eq!(store.revision()?, 1);
    Ok(())
}
