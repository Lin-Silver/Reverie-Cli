//! Confirmed disk recovery's session half. Files remain the caller's journaled responsibility.

use super::{
    SessionStore,
    context::{self, ContextCheckpoint, ContextSnapshot, ContextSource},
    digest, now, transcript, validate_id,
};
use crate::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const EVENTS_KEY: &str = "native_disk_recoveries";

pub(super) fn checkpoint_identity(checkpoint: &ContextCheckpoint) -> Value {
    json!({"sha256":checkpoint.sha256,"source":checkpoint.source})
}

pub(super) fn boundary_identity_matches(
    native: &Value,
    checkpoint: &ContextCheckpoint,
    id: &str,
) -> bool {
    let Some(journal) = native["recovery_journal_id"].as_str() else {
        return false;
    };
    validate_journal(journal).is_ok()
        && event_id(journal) == id
        && native.get("checkpoint").is_none()
        && native["checkpoint_identity"] == checkpoint_identity(checkpoint)
}

pub(super) fn project_metadata(metadata: &mut Map<String, Value>) {
    metadata.remove(EVENTS_KEY);
    if let Some(projection) = metadata
        .get_mut("native_context_projection")
        .and_then(Value::as_object_mut)
        && projection.get("kind").and_then(Value::as_str) == Some("restore")
        && projection
            .get("event_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.starts_with("disk-recovery-"))
    {
        project_checkpoint(projection);
    }
    if let Some(archives) = metadata
        .get_mut("full_transcript_archives")
        .and_then(Value::as_array_mut)
    {
        for archive in archives {
            if archive["reason"] == "disk checkpoint recovery"
                && let Some(archive) = archive.as_object_mut()
            {
                archive.remove("path");
                project_checkpoint(archive);
            }
        }
    }
}

fn project_checkpoint(fields: &mut Map<String, Value>) {
    if let Some(checkpoint) = fields.remove("checkpoint") {
        fields.insert(
            "checkpoint_identity".into(),
            json!({"sha256":checkpoint["sha256"],"source":checkpoint["source"]}),
        );
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PreparedDiskRecovery {
    pub database: PathBuf,
    pub source: ContextSource,
    pub checkpoint: ContextCheckpoint,
    pub archive: ContextCheckpoint,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiskRecoveryEvent {
    pub id: String,
    pub journal_id: String,
    pub database: PathBuf,
    pub session_id: String,
    pub source: ContextSource,
    pub checkpoint: ContextCheckpoint,
    pub archive: ContextCheckpoint,
    pub result_revision: i64,
    pub result_digest: String,
    pub restored_messages: usize,
    pub digest: String,
}

impl SessionStore {
    /// Validate the complete expected source and prepare a durable full-source archive.
    /// Call only for confirmed writable recovery, before publishing any file restoration.
    pub fn prepare_disk_recovery(
        &self,
        checkpoint: &ContextCheckpoint,
        expected: &ContextSource,
    ) -> Result<PreparedDiskRecovery> {
        validate_id(&expected.session_id)?;
        if self.db.is_readonly("main")?
            || self
                .db
                .pragma_query_value(None, "query_only", |row| row.get::<_, bool>(0))?
        {
            return Err("Disk recovery preparation requires a writable session database.".into());
        }
        let tx = self.db.unchecked_transaction()?;
        transcript::ensure_idle(&tx, &expected.session_id)?;
        let current = context::load_snapshot(&tx, &expected.session_id)?;
        if current.source != *expected {
            return Err(
                "Disk recovery source revision or complete transcript digest changed.".into(),
            );
        }
        let saved = checked_checkpoint(checkpoint, &current)?;
        self.verify_context_checkpoint(&saved, checkpoint)?;
        let archive = self.checkpoint_context(&current)?;
        self.verify_context_checkpoint(&current, &archive)?;
        tx.commit()?;
        Ok(PreparedDiskRecovery {
            database: self.database_path.canonicalize()?,
            source: expected.clone(),
            checkpoint: checkpoint.clone(),
            archive,
        })
    }

    /// The caller holds every exclusive execution-root lease and has verified the file phase.
    /// Failure rolls back all session changes so the caller can compensate the file journal.
    pub fn commit_disk_recovery(
        &mut self,
        prepared: &PreparedDiskRecovery,
        journal_id: &str,
    ) -> Result<DiskRecoveryEvent> {
        validate_journal(journal_id)?;
        validate_id(&prepared.source.session_id)?;
        if prepared.database != self.database_path.canonicalize()?
            || prepared.archive.source != prepared.source
        {
            return Err("Disk recovery preparation belongs to another database or source.".into());
        }
        // Establish managed paths before borrowing the connection for the write transaction.
        for checkpoint in [&prepared.checkpoint, &prepared.archive] {
            let name = checkpoint
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("Disk recovery requires a managed context checkpoint.")?;
            if self.load_context_checkpoint(&prepared.source.session_id, name)? != *checkpoint {
                return Err(
                    "Disk recovery checkpoint no longer matches its managed identity.".into(),
                );
            }
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        transcript::ensure_idle(&tx, &prepared.source.session_id)?;
        if let Some(previous) = read_event(&tx, &prepared.source.session_id, journal_id)? {
            if previous.database != prepared.database
                || previous.source != prepared.source
                || previous.checkpoint != prepared.checkpoint
                || previous.archive != prepared.archive
            {
                return Err(
                    "Disk recovery journal identity was reused with different session input."
                        .into(),
                );
            }
            let current = context::load_snapshot(&tx, &previous.session_id)?;
            if current.source.revision != previous.result_revision
                || result_digest(&tx, &current)? != previous.result_digest
            {
                return Err("New session work exists after this recovery; the old result cannot be replayed.".into());
            }
            tx.commit()?;
            return Ok(previous);
        }
        let current = context::load_snapshot(&tx, &prepared.source.session_id)?;
        if current.source != prepared.source {
            return Err("Disk recovery source revision or complete transcript digest changed before commit.".into());
        }
        let (archive, archived) = context::recovery::read_checkpoint(&prepared.archive.path)?;
        if archive != prepared.archive
            || archived.source != current.source
            || archived.records != current.records
            || archived.metadata != current.metadata
        {
            return Err("Disk recovery full-source archive no longer matches its original transcript and active metadata.".into());
        }
        let saved = checked_checkpoint(&prepared.checkpoint, &current)?;
        let source_payload = format!(
            "[{}]",
            current
                .records
                .iter()
                .map(|record| record.payload.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        tx.execute(
            "INSERT OR IGNORE INTO history_versions VALUES (?1,?2,?3)",
            params![
                current.source.session_id,
                current.source.revision,
                source_payload
            ],
        )?;
        let archived_payload: String = tx.query_row(
            "SELECT payload FROM history_versions WHERE session_id=?1 AND revision=?2",
            params![current.source.session_id, current.source.revision],
            |row| row.get(0),
        )?;
        if archived_payload != source_payload {
            return Err(
                "An existing history archive conflicts with the complete disk recovery source."
                    .into(),
            );
        }
        let result_revision = current
            .source
            .revision
            .checked_add(1)
            .ok_or("Conversation revision overflow.")?;
        let mut event = DiskRecoveryEvent {
            id: event_id(journal_id),
            journal_id: journal_id.into(),
            database: prepared.database.clone(),
            session_id: current.source.session_id.clone(),
            source: current.source.clone(),
            checkpoint: prepared.checkpoint.clone(),
            archive: prepared.archive.clone(),
            result_revision,
            result_digest: String::new(),
            restored_messages: current.active.len().saturating_sub(saved.active.len()),
            digest: String::new(),
        };
        let time = now();
        let mut metadata = current.metadata.clone();
        let archives = metadata
            .entry("full_transcript_archives")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or("Full transcript archives must be an array.")?;
        archives.push(json!({"path":prepared.archive.path,"checkpoint":prepared.archive,"archived_at":time,"reason":"disk checkpoint recovery","journal_id":journal_id,"revision":current.source.revision,"original_message_count":current.source.message_count,"replacement_message_count":saved.source.message_count}));
        let total = if current.source.session_id == "aio-mainline" {
            let boundary = current.source.message_count;
            let sequences: Vec<i64> = saved.active.iter().map(|entry| entry.sequence).collect();
            let projection = json!({"schema_version":2,"boundary_sequence":boundary,"prefix_sequences":sequences,"tail_sequences":[],"source":current.source,"checkpoint":prepared.checkpoint,"kind":"restore","event_id":event.id});
            let cycle = super::assistant_frequency::reset(
                boundary,
                super::assistant_frequency::snapshot_count(&saved)?,
            );
            let message = json!({"role":"system","content":"[Session and tracked files restored from a saved checkpoint.]","segment_boundary":true,"original_assistant_cycle":cycle,"native_context":{"event_id":event.id,"kind":"restore","source":current.source,"checkpoint_identity":checkpoint_identity(&prepared.checkpoint),"restored_sequences":sequences,"recovery_journal_id":journal_id}});
            super::insert_messages(&tx, &current.source.session_id, boundary, &[message])?;
            metadata.insert("native_context_projection".into(), projection);
            metadata.insert("active_context_start".into(), json!(boundary));
            metadata.insert(super::assistant_frequency::CYCLE_KEY.into(), cycle.clone());
            let history = metadata
                .entry(super::assistant_frequency::HISTORY_KEY)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or("Original assistant cycle history must be an array.")?;
            history.push(json!({"at_sequence":boundary,"cycle":cycle}));
            boundary
                .checked_add(1)
                .ok_or("Conversation message count overflow.")?
        } else {
            for key in [
                "native_context_projection",
                "active_context_start",
                super::assistant_frequency::CYCLE_KEY,
                super::assistant_frequency::HISTORY_KEY,
            ] {
                if let Some(value) = saved.metadata.get(key) {
                    metadata.insert(key.into(), value.clone());
                } else {
                    metadata.remove(key);
                }
            }
            tx.execute(
                "DELETE FROM messages WHERE session_id=?1 AND sequence>=?2",
                params![current.source.session_id, saved.source.message_count],
            )?;
            saved.source.message_count
        };
        metadata.insert("native_disk_recovery_epoch".into(), json!(event.id));
        invalidate_continuations(&tx, &current.source.session_id, &event.id)?;
        if tx.execute("UPDATE conversations SET metadata=?1,message_count=?2,revision=?3,updated_at=?4 WHERE id=?5 AND revision=?6 AND deleted=0", params![serde_json::to_string(&metadata)?, total, result_revision, time, current.source.session_id, current.source.revision])? != 1 {
            return Err("Disk recovery source changed during its session transaction.".into());
        }
        let result = context::load_snapshot(&tx, &event.session_id)?;
        event.result_digest = result_digest(&tx, &result)?;
        event.digest = proof_digest(&event)?;
        metadata
            .entry(EVENTS_KEY)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or("Disk recovery event history must be an object.")?
            .insert(journal_id.into(), serde_json::to_value(&event)?);
        tx.execute(
            "UPDATE conversations SET metadata=?1 WHERE id=?2 AND revision=?3 AND deleted=0",
            params![
                serde_json::to_string(&metadata)?,
                event.session_id,
                result_revision
            ],
        )?;
        tx.execute(
            "INSERT INTO conversation_events VALUES (?1,?2,?3)",
            params![event.id, event.session_id, event.digest],
        )?;
        // Exercise the same full raw/projection validation before the single COMMIT.
        let result = context::load_snapshot(&tx, &event.session_id)?;
        if result.messages() != saved.messages()
            || result_digest(&tx, &result)? != event.result_digest
        {
            return Err(
                "Disk recovery did not reproduce the checkpoint's active context semantics.".into(),
            );
        }
        tx.commit()?;
        Ok(event)
    }

    /// Read proof only. This never repeats a session restore or mutates a file/ledger.
    pub fn read_disk_recovery_event(
        &self,
        session_id: &str,
        journal_id: &str,
    ) -> Result<Option<DiskRecoveryEvent>> {
        validate_id(session_id)?;
        validate_journal(journal_id)?;
        read_event(&self.db, session_id, journal_id)
    }
}

fn checked_checkpoint(
    checkpoint: &ContextCheckpoint,
    current: &ContextSnapshot,
) -> Result<ContextSnapshot> {
    let (verified, saved) = context::recovery::read_checkpoint(&checkpoint.path)?;
    if verified != *checkpoint
        || saved.source.session_id != current.source.session_id
        || saved.source.revision > current.source.revision
        || !current.records.starts_with(&saved.records)
    {
        return Err("Disk recovery checkpoint is corrupt, foreign or no longer part of this session's original transcript.".into());
    }
    Ok(saved)
}

fn validate_journal(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("Disk recovery requires a bounded journal identity.".into());
    }
    Ok(())
}

fn event_id(journal_id: &str) -> String {
    format!("disk-recovery-{journal_id}")
}

fn proof_digest(event: &DiskRecoveryEvent) -> Result<String> {
    let mut value = serde_json::to_value(event)?;
    value
        .as_object_mut()
        .ok_or("Disk recovery proof must be an object.")?
        .remove("digest");
    Ok(digest(&serde_json::to_string(&value)?))
}

fn result_digest(db: &Connection, snapshot: &ContextSnapshot) -> Result<String> {
    let conversation = db.query_row(
        "SELECT id,name,created_at,updated_at,revision,message_count FROM conversations WHERE id=?1 AND deleted=0",
        [&snapshot.source.session_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, i64>(4)?, row.get::<_, i64>(5)?)),
    )?;
    let mut metadata = snapshot.metadata.clone();
    // The proof contains this digest, so its own storage key cannot be part of the input.
    metadata.remove(EVENTS_KEY);
    Ok(digest(&serde_json::to_string(&(
        conversation,
        metadata,
        &snapshot.records,
    ))?))
}

fn read_event(
    db: &Connection,
    session_id: &str,
    journal_id: &str,
) -> Result<Option<DiskRecoveryEvent>> {
    let id = event_id(journal_id);
    let row = db
        .query_row(
            "SELECT session_id,digest FROM conversation_events WHERE id=?1",
            [&id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let metadata: Option<String> = db
        .query_row(
            "SELECT metadata FROM conversations WHERE id=?1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?;
    let metadata: Value = metadata
        .map(|text| serde_json::from_str(&text))
        .transpose()?
        .unwrap_or(Value::Null);
    let stored = &metadata[EVENTS_KEY][journal_id];
    let Some((owner, checksum)) = row else {
        if !stored.is_null() {
            return Err("Disk recovery proof exists without its atomic session event.".into());
        }
        return Ok(None);
    };
    let event: DiskRecoveryEvent = serde_json::from_value(stored.clone())?;
    if owner != session_id
        || event.session_id != session_id
        || event.source.session_id != session_id
        || event.id != id
        || event.journal_id != journal_id
        || event.digest != checksum
        || proof_digest(&event)? != checksum
        || event.result_revision
            != event
                .source
                .revision
                .checked_add(1)
                .ok_or("Recovery event revision overflow.")?
    {
        return Err("Disk recovery event proof failed its owner, source or digest check.".into());
    }
    Ok(Some(event))
}

fn invalidate_continuations(db: &Connection, session_id: &str, event_id: &str) -> Result<()> {
    let mut statement = db.prepare("SELECT id,request FROM task_runs WHERE session_id=?1")?;
    let rows = statement
        .query_map([session_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);
    for (id, request) in rows {
        let mut request: Value = serde_json::from_str(&request)?;
        if request.get("_native_started").is_some()
            || request.get("_native_context_resume").is_some()
        {
            request
                .as_object_mut()
                .ok_or("Stored native continuation request must be an object.")?
                .insert("_native_recovery_invalidated".into(), json!(event_id));
            db.execute(
                "UPDATE task_runs SET request=?1 WHERE id=?2 AND session_id=?3",
                params![serde_json::to_string(&request)?, id, session_id],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;
    use std::fs;

    fn fixture() -> (tempfile::TempDir, SessionStore, String, ContextCheckpoint) {
        let directory = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
        let id = store
            .create(
                Some("disk recovery"),
                Map::from_iter([
                    ("runtime_config".into(), json!({"model":"current"})),
                    ("task_id".into(), json!("preserved-task")),
                ]),
            )
            .unwrap()
            .id;
        store.append(&id, "before", &[json!({"role":"user","content":"before\r\n中文😀","private_unknown":{"value":42}}), json!({"role":"assistant","content":"before answer"})]).unwrap();
        let target = store.context_snapshot(&id).unwrap();
        let checkpoint = store.checkpoint_context(&target).unwrap();
        store
            .append(
                &id,
                "after",
                &[
                    json!({"role":"user","content":"after checkpoint"}),
                    json!({"role":"assistant","content":"after answer"}),
                ],
            )
            .unwrap();
        (directory, store, id, checkpoint)
    }

    #[test]
    fn ordinary_recovery_archives_full_source_preserves_config_and_commits_unique_event() {
        let (directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        let original_archive = fs::read(&prepared.archive.path).unwrap();
        let event = store.commit_disk_recovery(&prepared, "journal-1").unwrap();
        let restored = store.context_snapshot(&id).unwrap();
        assert_eq!(restored.records, source.records[..2]);
        assert_eq!(
            restored.metadata["runtime_config"],
            json!({"model":"current"})
        );
        assert_eq!(restored.metadata["task_id"], "preserved-task");
        assert_eq!(restored.source.revision, source.source.revision + 1);
        assert_eq!(
            event.result_digest,
            result_digest(&store.db, &restored).unwrap()
        );
        assert_eq!(event.restored_messages, 2);
        assert_eq!(fs::read(&prepared.archive.path).unwrap(), original_archive);
        let archived: String = store
            .db
            .query_row(
                "SELECT payload FROM history_versions WHERE session_id=? AND revision=?",
                params![id, source.source.revision],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            archived,
            format!(
                "[{}]",
                source
                    .records
                    .iter()
                    .map(|record| record.payload.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            )
        );
        assert_eq!(
            store.commit_disk_recovery(&prepared, "journal-1").unwrap(),
            event
        );
        assert_eq!(
            store
                .db
                .query_row(
                    "SELECT count(*) FROM conversation_events WHERE id=?",
                    [&event.id],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .db
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            7
        );
        drop(store);
        let reopened = SessionStore::open(directory.path(), directory.path()).unwrap();
        assert_eq!(
            reopened.read_disk_recovery_event(&id, "journal-1").unwrap(),
            Some(event)
        );
    }

    #[test]
    fn session_failure_rolls_back_archive_rows_messages_metadata_and_event() {
        let (_directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        store.db.execute_batch("CREATE TRIGGER reject_disk_recovery BEFORE UPDATE ON conversations BEGIN SELECT RAISE(ABORT,'fixture recovery failure'); END;").unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        let after = store.context_snapshot(&id).unwrap();
        assert_eq!(after.source, source.source);
        assert_eq!(after.records, source.records);
        assert_eq!(after.metadata, source.metadata);
        assert_eq!(
            store
                .db
                .query_row("SELECT count(*) FROM history_versions", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(
            store
                .read_disk_recovery_event(&id, "journal-1")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn stale_or_corrupted_source_checkpoint_and_foreign_database_are_rejected() {
        let (directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        store
            .append(
                &id,
                "new-work",
                &[json!({"role":"user","content":"new work"})],
            )
            .unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        let current = store.context_snapshot(&id).unwrap();
        let mut wrong = current.source.clone();
        wrong.sha256 = digest("wrong");
        assert!(store.prepare_disk_recovery(&checkpoint, &wrong).is_err());
        let mut invalid = prepared.clone();
        invalid.database = directory.path().join("foreign.sqlite3");
        assert!(store.commit_disk_recovery(&invalid, "journal-1").is_err());
        fs::write(&checkpoint.path, b"corrupt").unwrap();
        assert!(
            store
                .prepare_disk_recovery(&checkpoint, &current.source)
                .is_err()
        );
        assert_eq!(store.context_snapshot(&id).unwrap().source, current.source);
    }

    #[test]
    fn recovery_rechecks_all_nonterminal_runs_inside_commit_transaction() {
        let (_directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        for state in [
            "queued",
            "running",
            "waiting_user",
            "waiting_approval",
            "paused",
            "stopping",
        ] {
            store.db.execute("INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,created_at,updated_at,request) VALUES ('busy',?1,1,'{}','.',?2,'time','time','{}')", params![id,state]).unwrap();
            assert!(
                store.commit_disk_recovery(&prepared, "journal-1").is_err(),
                "{state}"
            );
            assert!(
                store
                    .prepare_disk_recovery(&checkpoint, &source.source)
                    .is_err(),
                "{state}"
            );
            store
                .db
                .execute("DELETE FROM task_runs WHERE id='busy'", [])
                .unwrap();
        }
        assert_eq!(store.context_snapshot(&id).unwrap().source, source.source);
    }

    #[test]
    fn compressed_checkpoint_restores_its_exact_active_projection() {
        let (_directory, mut store, id) = context::tests::fixture();
        let (source, checkpoint, prepared) =
            context::tests::ready(&store, &id, crate::compaction::CompactionKind::Compression);
        let compressed = store
            .segment_context(&source, &checkpoint, &prepared, "compression-event")
            .unwrap();
        let target = store.checkpoint_context(&compressed).unwrap();
        store
            .append(
                &id,
                "after",
                &[json!({"role":"user","content":"after compressed checkpoint"})],
            )
            .unwrap();
        let current = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&target, &current.source)
            .unwrap();
        store
            .commit_disk_recovery(&prepared, "journal-compressed")
            .unwrap();
        let restored = store.context_snapshot(&id).unwrap();
        assert_eq!(restored.messages(), compressed.messages());
        assert_eq!(restored.records, compressed.records);
        assert_eq!(
            restored.metadata["native_context_projection"],
            compressed.metadata["native_context_projection"]
        );
    }

    #[test]
    fn aio_mainline_appends_restoration_segment_without_deleting_original_rows() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_assistant(directory.path()).unwrap();
        store.db.execute("INSERT INTO conversations VALUES ('aio-mainline','AiO','created','updated',?1,1,0,0)", [serde_json::to_string(&json!({"assistant_id":"aio","runtime_config":{"model":"kept"},"task_id":"task-identity","executor_role":"main"})).unwrap()]).unwrap();
        store
            .append(
                "aio-mainline",
                "before",
                &[
                    json!({"role":"user","content":"before"}),
                    json!({"role":"assistant","content":"answer"}),
                ],
            )
            .unwrap();
        let saved = store.context_snapshot("aio-mainline").unwrap();
        let checkpoint = store.checkpoint_context(&saved).unwrap();
        store
            .append(
                "aio-mainline",
                "after",
                &[
                    json!({"role":"user","content":"new question"}),
                    json!({"role":"assistant","content":"new answer"}),
                ],
            )
            .unwrap();
        let source = store.context_snapshot("aio-mainline").unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        let event = store
            .commit_disk_recovery(&prepared, "journal-aio")
            .unwrap();
        let restored = store.context_snapshot("aio-mainline").unwrap();
        assert_eq!(&restored.records[..source.records.len()], source.records);
        assert_eq!(restored.records.len(), source.records.len() + 1);
        assert_eq!(restored.messages(), saved.messages());
        assert_eq!(restored.metadata["task_id"], "task-identity");
        assert_eq!(restored.metadata["runtime_config"], json!({"model":"kept"}));
        assert_eq!(
            restored.metadata["active_context_start"],
            source.source.message_count
        );
        assert_eq!(
            restored.metadata["native_context_projection"]["kind"],
            "restore"
        );
        assert_eq!(
            store
                .read_disk_recovery_event("aio-mainline", "journal-aio")
                .unwrap(),
            Some(event)
        );
    }

    #[test]
    fn recovery_invalidates_saved_native_resume_and_preserves_task_configuration_history() {
        let (_directory, mut store, id, checkpoint) = fixture();
        let request = json!({"prompt":"saved original","_native_started":true,"_native_context_resume":{"source":checkpoint.source},"private_unknown":{"keep":true}});
        store.db.execute("INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,created_at,updated_at,request) VALUES ('completed-run',?1,1,'{\"model\":\"original\"}','.','interrupted','created','updated',?2)", params![id,serde_json::to_string(&request).unwrap()]).unwrap();
        store.db.execute("INSERT INTO configuration_versions VALUES (?1,2,'{\"model\":\"original\"}','created')", [&id]).unwrap();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        let event = store
            .commit_disk_recovery(&prepared, "journal-native")
            .unwrap();
        let (configuration, state, original): (String, String, String) = store
            .db
            .query_row(
                "SELECT configuration,state,request FROM task_runs WHERE id='completed-run'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(configuration, "{\"model\":\"original\"}");
        assert_eq!(state, "interrupted");
        let original: Value = serde_json::from_str(&original).unwrap();
        assert_eq!(original["prompt"], request["prompt"]);
        assert_eq!(
            original["_native_context_resume"],
            request["_native_context_resume"]
        );
        assert_eq!(original["private_unknown"], request["private_unknown"]);
        assert_eq!(original["_native_recovery_invalidated"], event.id);
        assert_eq!(
            store
                .db
                .query_row(
                    "SELECT count(*) FROM configuration_versions WHERE session_id=?1",
                    [&id],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            2
        );
    }

    #[test]
    fn an_old_recovery_result_cannot_hide_new_work_or_a_reused_journal_identity() {
        let (_directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        let event = store.commit_disk_recovery(&prepared, "journal-1").unwrap();
        let mut conflicting = prepared.clone();
        conflicting.source.sha256 = digest("different source");
        assert!(
            store
                .commit_disk_recovery(&conflicting, "journal-1")
                .is_err()
        );
        store
            .append(
                &id,
                "new-work",
                &[json!({"role":"user","content":"new work"})],
            )
            .unwrap();
        let new_source = store.context_snapshot(&id).unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        assert_eq!(
            store.context_snapshot(&id).unwrap().source,
            new_source.source
        );
        assert_eq!(
            store.read_disk_recovery_event(&id, "journal-1").unwrap(),
            Some(event)
        );
    }

    #[test]
    fn conflicting_history_archive_and_unique_event_identity_never_overwrite_originals() {
        let (_directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        store
            .db
            .execute(
                "INSERT INTO history_versions VALUES (?1,?2,'[]')",
                params![id, source.source.revision],
            )
            .unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        assert_eq!(store.context_snapshot(&id).unwrap().source, source.source);
        store
            .db
            .execute("DELETE FROM history_versions", [])
            .unwrap();
        store
            .db
            .execute(
                "INSERT INTO conversation_events VALUES (?1,?2,'foreign-digest')",
                params![event_id("journal-1"), id],
            )
            .unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        assert_eq!(store.context_snapshot(&id).unwrap().source, source.source);
    }

    #[test]
    fn repeated_recovery_rechecks_same_revision_full_state_and_nonterminal_runs() {
        let (_directory, mut store, id, checkpoint) = fixture();
        let source = store.context_snapshot(&id).unwrap();
        let prepared = store
            .prepare_disk_recovery(&checkpoint, &source.source)
            .unwrap();
        let event = store.commit_disk_recovery(&prepared, "journal-1").unwrap();
        store.db.execute("INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,created_at,updated_at,request) VALUES ('queued-after',?1,1,'{}','.','queued','created','updated','{}')", [&id]).unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        store
            .db
            .execute("DELETE FROM task_runs WHERE id='queued-after'", [])
            .unwrap();
        let raw: (String, String) = store
            .db
            .query_row(
                "SELECT payload,digest FROM messages WHERE session_id=?1 AND sequence=0",
                [&id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let changed = json!({"role":"user","content":"rewritten without revision"}).to_string();
        store
            .db
            .execute(
                "UPDATE messages SET payload=?1,digest=?2 WHERE session_id=?3 AND sequence=0",
                params![changed, digest(&changed), id],
            )
            .unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        store
            .db
            .execute(
                "UPDATE messages SET payload=?1,digest=?2 WHERE session_id=?3 AND sequence=0",
                params![raw.0, raw.1, id],
            )
            .unwrap();
        store.db.execute("UPDATE conversations SET metadata=json_set(metadata,'$.private_changed_without_revision',1) WHERE id=?1", [&id]).unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        store.db.execute("UPDATE conversations SET metadata=json_remove(metadata,'$.private_changed_without_revision') WHERE id=?1", [&id]).unwrap();
        assert_eq!(
            store.commit_disk_recovery(&prepared, "journal-1").unwrap(),
            event
        );
        store
            .db
            .execute(
                "UPDATE conversations SET name='renamed without revision' WHERE id=?1",
                [&id],
            )
            .unwrap();
        assert!(store.commit_disk_recovery(&prepared, "journal-1").is_err());
        assert_eq!(
            store.read_disk_recovery_event(&id, "journal-1").unwrap(),
            Some(event)
        );
    }

    #[test]
    fn readonly_preparation_does_not_publish_a_full_source_archive() {
        for readonly_connection in [false, true] {
            let (_directory, mut store, id, checkpoint) = fixture();
            let source = store.context_snapshot(&id).unwrap();
            let checkpoint_directory = checkpoint.path.parent().unwrap();
            let entries = || {
                let mut paths = fs::read_dir(checkpoint_directory)
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .collect::<Vec<_>>();
                paths.sort();
                paths
            };
            let before = entries();
            if readonly_connection {
                store.db = Connection::open_with_flags(
                    &store.database_path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .unwrap();
            } else {
                store.db.pragma_update(None, "query_only", true).unwrap();
            }
            assert!(
                store
                    .prepare_disk_recovery(&checkpoint, &source.source)
                    .is_err()
            );
            assert_eq!(entries(), before);
            assert_eq!(store.context_snapshot(&id).unwrap().source, source.source);
        }
    }
}
