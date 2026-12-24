//! Test-only audit for new ordinary project corrections. It never opens real project data.
use reverie_core::{
    Result,
    memory::{MemoryCorrectionRequest, MemoryEvent, MemoryItem, MemoryManagementActor, MemoryOs},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

#[derive(Debug, PartialEq, Eq)]
struct Receipt {
    previous_id: String,
    replacement_id: String,
    previous_version: u64,
    version: u64,
    event_id: String,
    revision: u64,
    effective_at: String,
}

fn fixture() -> Result<(PathBuf, PathBuf, MemoryOs)> {
    let temp = std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".runtime/memory-correction-audit"))
        .join(uuid::Uuid::new_v4().to_string());
    let project = temp.join("project");
    let data = temp.join("data");
    fs::create_dir_all(&project)?;
    let memory = MemoryOs::open(&data, &project)?;
    Ok((project, data, memory))
}

fn from_tool(memory: &MemoryOs, arguments: &Value) -> Result<MemoryItem> {
    let value = memory.manage(arguments, "audit-fixture", &|| false)?;
    Ok(serde_json::from_value(value["memory"].clone())?)
}

fn owner(item: &MemoryItem) -> Option<&str> {
    item.metadata.get("workspace_id").and_then(Value::as_str)
}

fn bind(
    workspace: &str,
    revision: u64,
    previous: &MemoryItem,
    replacement: &MemoryItem,
    event: &MemoryEvent,
) -> Result<Receipt> {
    let (added, inherited) = replacement
        .source_event_ids
        .split_last()
        .ok_or("missing correction event link")?;
    let proof = replacement
        .evidence
        .last()
        .ok_or("missing correction evidence")?;
    if owner(previous) != Some(workspace)
        || owner(replacement) != Some(workspace)
        || event.workspace_id != workspace
        || previous.scope != "project"
        || replacement.scope != "project"
        || previous.id == replacement.id
        || previous.version.checked_add(1) != Some(replacement.version)
        || previous.status != "superseded"
        || replacement.status != "active"
        || replacement.provenance != "explicit_correction"
        || previous.superseded_by != replacement.id
        || previous.valid_to != replacement.valid_from
        || replacement.valid_from.is_empty()
        || replacement.supersedes.last() != Some(&previous.id)
        || event.event_type != "memory_corrected"
        || event.id != *added
        || inherited != previous.source_event_ids
        || inherited.contains(added)
        || event.payload["memory_id"] != previous.id
        || event.payload["content"].as_str().map(str::trim) != Some(replacement.content.as_str())
        || proof["event_id"] != *added
        || proof["event_type"] != event.event_type
        || proof["timestamp"] != event.timestamp
    {
        return Err("uncorroborated synthetic correction evidence".into());
    }
    Ok(Receipt {
        previous_id: previous.id.clone(),
        replacement_id: replacement.id.clone(),
        previous_version: previous.version,
        version: replacement.version,
        event_id: event.id.clone(),
        revision,
        effective_at: replacement.valid_from.clone(),
    })
}

fn read_event(transaction: &Connection, id: &str) -> Result<MemoryEvent> {
    let event: String =
        transaction.query_row("SELECT payload FROM memory_events WHERE id=?1", [id], |r| {
            r.get(0)
        })?;
    Ok(serde_json::from_str(&event)?)
}

fn audited_receipt(memory: &MemoryOs, id: &str) -> Result<Option<Receipt>> {
    let mut db = Connection::open_with_flags(
        &memory.store.database_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let read = db.transaction()?;
    let workspace: String = read.query_row(
        "SELECT value FROM memory_meta WHERE key='workspace_id'",
        [],
        |row| row.get(0),
    )?;
    if workspace != memory.store.workspace_id {
        return Err("unexpected fixture owner".into());
    }
    let deleted: bool = read.query_row(
        "SELECT EXISTS(SELECT 1 FROM memory_tombstones WHERE id=?1)",
        [id],
        |row| row.get(0),
    )?;
    if deleted {
        // Do not derive a receipt for a hard-deleted native row from the retained
        // independent events or from another version's lineage.
        return Ok(None);
    }
    let remaining: Option<String> = read
        .query_row("SELECT payload FROM memories WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(remaining) = remaining else {
        return Ok(None);
    };
    let retained: MemoryItem = serde_json::from_str(&remaining)?;
    let mut births = read.prepare(
        "SELECT revision,payload FROM memory_history
         WHERE id=?1 AND operation='correct_new' ORDER BY sequence LIMIT 2",
    )?;
    let mut extent = births.query([id])?;
    let Some(row) = extent.next()? else {
        return Ok(None);
    };
    let revision: i64 = row.get(0)?;
    let replacement: MemoryItem = serde_json::from_str(&row.get::<_, String>(1)?)?;
    if extent.next()?.is_some()
        || retained.id != replacement.id
        || retained.version != replacement.version
        || owner(&retained) != Some(&workspace)
    {
        return Err("ambiguous correction version in synthetic audit".into());
    }
    let previous_id = replacement
        .supersedes
        .last()
        .ok_or("missing immediate predecessor")?;
    let mut predecessors = read.prepare(
        "SELECT payload FROM memory_history
         WHERE id=?1 AND operation='correct_old' AND revision=?2 LIMIT 2",
    )?;
    let mut prior = predecessors.query(params![previous_id, revision])?;
    let previous: MemoryItem = serde_json::from_str(
        &prior
            .next()?
            .ok_or("missing atomic predecessor closure")?
            .get::<_, String>(0)?,
    )?;
    if prior.next()?.is_some() {
        return Err("ambiguous predecessor closure in synthetic audit".into());
    }
    if replacement.source_event_ids == previous.source_event_ids {
        // The low-level correction method can omit an event by contract.
        return Ok(None);
    }
    let event_id = replacement
        .source_event_ids
        .last()
        .ok_or("missing event identity")?;
    let event = read_event(&read, event_id)?;
    Ok(Some(bind(
        &workspace,
        revision.try_into()?,
        &previous,
        &replacement,
        &event,
    )?))
}

#[test]
fn independent_audit_reconciles_two_corrections_across_restart() -> Result<()> {
    let (project, data, memory) = fixture()?;
    let first = from_tool(
        &memory,
        &json!({"action":"remember","content":"The audit_marker is APRICOT."}),
    )?;
    let second = from_tool(
        &memory,
        &json!({"action":"correct","memory_id":first.id,
        "content":"The audit_marker is PLUM."}),
    )?;
    let actor = MemoryManagementActor::from_trusted_host("user", "fixture-sdk")?;
    let updated = memory.store.correct_managed(
        &MemoryCorrectionRequest {
            memory_id: second.id.clone(),
            content: "The audit_marker is FIG.".into(),
            tags: vec![],
            expected_native_revision: 2,
        },
        &actor,
        &|| false,
    )?;
    let third = updated.value.unwrap();
    assert_eq!(updated.native_revision, 3);
    drop(memory);
    let memory = MemoryOs::open_existing(&data, &project)?.unwrap();
    assert!(audited_receipt(&memory, &first.id)?.is_none());
    for (before, current, rev) in [(&first, &second, 2), (&second, &third, 3)] {
        let found = audited_receipt(&memory, &current.id)?.unwrap();
        assert_eq!(found.previous_id, before.id);
        assert_eq!(found.replacement_id, current.id);
        assert_eq!(found.previous_version, before.version);
        assert_eq!(found.version, current.version);
        assert_eq!(found.revision, rev);
        assert_eq!(found.effective_at, current.valid_from);
        assert_eq!(&found.event_id, current.source_event_ids.last().unwrap());
    }
    let visible = memory.retrieve(
        &json!({"action":"answer","query":"audit_marker"}),
        "other",
        &|| false,
    )?;
    assert_eq!(visible["sources"][0]["memory_id"], third.id);
    assert_eq!(
        visible["sources"][0]["evidence_event_ids"],
        json!(third.source_event_ids)
    );
    Ok(())
}

#[test]
fn non_event_and_hard_deleted_versions_never_create_audit_receipts() -> Result<()> {
    let (project, data, memory) = fixture()?;
    let first = from_tool(
        &memory,
        &json!({"action":"remember","content":"The audit_marker is APRICOT."}),
    )?;
    let second = from_tool(
        &memory,
        &json!({"action":"correct","memory_id":first.id,
        "content":"The audit_marker is PLUM."}),
    )?;
    let receipt = audited_receipt(&memory, &second.id)?.unwrap();
    let original = memory
        .store
        .get_event(&receipt.event_id, &|| false)?
        .unwrap();
    let third = memory
        .store
        .correct(&second.id, "The audit_marker is FIG.", &[], &|| false)?
        .unwrap();
    assert!(audited_receipt(&memory, &third.id)?.is_none());
    assert!(memory.store.delete(&third.id, false, &|| false)?);
    let current = memory.retrieve(
        &json!({"action":"answer","query":"audit_marker"}),
        "reader",
        &|| false,
    )?;
    assert_eq!(current["sources"], json!([]));
    assert!(memory.store.delete(&second.id, true, &|| false)?);
    drop(memory);
    let memory = MemoryOs::open_existing(&data, &project)?.unwrap();
    assert!(audited_receipt(&memory, &second.id)?.is_none());
    assert!(memory.store.get(&second.id, true)?.is_none());
    assert!(memory.store.history(&second.id)?.is_empty());
    let read_only = Connection::open_with_flags(
        &memory.store.database_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let counts: (i64, i64, i64, i64) = read_only.query_row(
        "SELECT (SELECT count(*) FROM memories WHERE id=?1),
                (SELECT count(*) FROM memory_history WHERE id=?1),
                (SELECT count(*) FROM memory_fts WHERE id=?1),
                (SELECT count(*) FROM memory_tombstones WHERE id=?1)",
        [&second.id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!(counts, (0, 0, 0, 1));
    let current_after_restart = memory.retrieve(
        &json!({"action":"answer","query":"audit_marker"}),
        "reader",
        &|| false,
    )?;
    assert_eq!(current_after_restart["sources"], json!([]));
    assert_eq!(
        memory.store.get_event(&receipt.event_id, &|| false)?,
        Some(original)
    );
    let historical = memory.retrieve(
        &json!({"action":"answer","query":"audit_marker",
        "as_of":second.valid_from}),
        "reader",
        &|| false,
    )?;
    assert_eq!(historical["sources"], json!([]));
    Ok(())
}

#[test]
fn uncorroborated_synthetic_links_are_rejected_without_writing_anything() -> Result<()> {
    let (_, _, memory) = fixture()?;
    let first = from_tool(
        &memory,
        &json!({"action":"remember","content":"The audit_marker is APRICOT."}),
    )?;
    let second = from_tool(
        &memory,
        &json!({"action":"correct","memory_id":first.id,
        "content":"The audit_marker is PLUM."}),
    )?;
    let prior = memory.store.get(&first.id, true)?.unwrap();
    let event_id = second.source_event_ids.last().unwrap();
    let evidence = memory.store.get_event(event_id, &|| false)?.unwrap();
    let workspace = &memory.store.workspace_id;
    assert!(bind(workspace, 2, &prior, &second, &evidence).is_ok());

    let mut different = evidence.clone();
    different.workspace_id = "foreign-test-owner".into();
    assert!(bind(workspace, 2, &prior, &second, &different).is_err());
    different = evidence.clone();
    different.id = first.source_event_ids[0].clone();
    assert!(bind(workspace, 2, &prior, &second, &different).is_err());
    different = evidence.clone();
    different.payload["memory_id"] = json!("unrelated-fixture");
    assert!(bind(workspace, 2, &prior, &second, &different).is_err());
    let mut invalid_version = second.clone();
    invalid_version.version += 1;
    assert!(bind(workspace, 2, &prior, &invalid_version, &evidence).is_err());
    invalid_version = second.clone();
    invalid_version.valid_from = "1990-01-01T00:00:00Z".into();
    assert!(bind(workspace, 2, &prior, &invalid_version, &evidence).is_err());
    assert_eq!(memory.store.revision()?, 2);
    assert_eq!(memory.store.event_status()?["native_count"], 2);
    Ok(())
}
