//! Complete transcript lifecycle operations, independent of the active context projection.

use super::{
    SessionStore,
    context::{ContextCheckpoint, ContextRecord, ContextSnapshot},
    digest, now, validate_id, wire,
};
use crate::{Result, models};
use reverie_protocol::SessionPage;
use rusqlite::{
    Connection, OptionalExtension, Params, TransactionBehavior, params, types::ValueRef,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{fs, path::Path};
use uuid::Uuid;

#[derive(Serialize)]
struct TranscriptConversation {
    id: String,
    name: String,
    created_at: String,
    updated_at: String,
    metadata: String,
    revision: i64,
    message_count: i64,
}

struct TranscriptSnapshot {
    conversation: TranscriptConversation,
    records: Vec<ContextRecord>,
}

impl SessionStore {
    /// Export the complete ordered transcript, including exact stored payloads and recovery history.
    /// Configuration and private recovery metadata are projected; original payloads are unchanged.
    pub fn export_transcript(&self, id: &str) -> Result<Value> {
        self.export_transcript_inner(id, false)
    }

    pub(crate) fn export_scoped_transcript(&self, id: &str) -> Result<Value> {
        self.export_transcript_inner(id, true)
    }

    fn export_transcript_inner(&self, id: &str, require_owner: bool) -> Result<Value> {
        validate_id(id)?;
        let tx = self.db.unchecked_transaction()?;
        let conversation = load_conversation(&tx, id)?;
        let mut metadata: Value = serde_json::from_str(&conversation.metadata)?;
        if require_owner {
            self.require_transcript_owner(&metadata)?;
        }
        let source = load_transcript_records(&tx, conversation)?;
        let conversation = &source.conversation;
        super::disk_recovery::project_metadata(
            metadata
                .as_object_mut()
                .ok_or("Conversation metadata must be an object.")?,
        );
        sanitize_configuration(&mut metadata, "runtime_config");
        let messages = source
            .records
            .iter()
            .map(|record| serde_json::from_str(&record.payload).map(wire))
            .collect::<serde_json::Result<Vec<_>>>()?;
        let configuration_versions = tx.prepare("SELECT revision,payload,created_at FROM configuration_versions WHERE session_id=? ORDER BY revision")?
            .query_map([id], |row| Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?)))?
            .map(|row| {
                let (revision, payload, created_at) = row?;
                Ok(json!({"revision":revision,"configuration":models::without_secrets(&serde_json::from_str::<Value>(&payload)?),"created_at":created_at}))
            }).collect::<Result<Vec<_>>>()?;
        let mut tasks = json_rows(
            &tx,
            "SELECT * FROM task_runs WHERE session_id=? ORDER BY created_at,id",
            [id],
        )?;
        for task in &mut tasks {
            decode_field(task, "configuration")?;
            sanitize_configuration(task, "configuration");
            decode_field(task, "result")?;
            let mut request: Value = serde_json::from_str(
                task["request"]
                    .as_str()
                    .ok_or("Stored task request must be JSON text.")?,
            )?;
            sanitize_configuration(&mut request, "configuration");
            task["request"] = json!(serde_json::to_string(&request)?);
        }
        let history_versions = tx.prepare("SELECT revision,payload FROM history_versions WHERE session_id=? ORDER BY revision")?
            .query_map([id], |row| Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?)))?
            .map(|row| {
                let (revision,payload) = row?;
                let messages: Value = serde_json::from_str(&payload)?;
                if !messages.is_array() {
                    return Err("Archived transcript must contain a message array.".into());
                }
                Ok(json!({"revision":revision,"messages":messages,"payload":payload}))
            }).collect::<Result<Vec<_>>>()?;
        let mut result = json!({
            "id":conversation.id,"name":conversation.name,"created_at":conversation.created_at,
            "updated_at":conversation.updated_at,"revision":conversation.revision,
            "message_count":conversation.message_count,"total":conversation.message_count,
            "metadata":metadata,"messages":messages,"transcript_records":source.records,
            "configuration_versions":configuration_versions,"tasks":tasks,"history_versions":history_versions,
        });
        if metadata["assistant_id"] == "aio" && table_exists(&tx, "aio_events")? {
            result["assistant_records"] = export_assistant_records(&tx, id)?;
        }
        tx.commit()?;
        Ok(result)
    }

    /// Fork a complete raw prefix. The count is a global exclusive boundary, not a page offset.
    pub fn fork_transcript(
        &mut self,
        id: &str,
        expected_revision: i64,
        message_count: Option<i64>,
        name: Option<&str>,
        workspace: Option<&Path>,
    ) -> Result<SessionPage> {
        let snapshot = self.transcript_source(id, expected_revision)?;
        let count = message_count
            .unwrap_or(snapshot.source.message_count)
            .clamp(0, snapshot.source.message_count);
        let mut metadata = fork_metadata(&self.scope, &snapshot.metadata, id, count, workspace)?;
        metadata.insert(
            super::assistant_frequency::CYCLE_KEY.into(),
            super::assistant_frequency::at_prefix(&snapshot.records, &snapshot.metadata, count)?,
        );
        metadata.insert(
            super::assistant_frequency::HISTORY_KEY.into(),
            json!(super::assistant_frequency::prefix_history(
                &snapshot.metadata,
                count,
                snapshot.source.message_count
            )),
        );
        let checkpoint = self.checkpoint_context(&snapshot)?;
        self.verify_context_checkpoint(&snapshot, &checkpoint)?;
        let forked_id = if metadata.get("assistant_id").and_then(Value::as_str) == Some("aio") {
            format!("aio-fork-{}", Uuid::new_v4().simple())
        } else {
            Uuid::new_v4().simple().to_string()
        };
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let source = checked_source(&tx, &snapshot, &checkpoint)?;
        let time = now();
        let forked_name = name
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} (fork)", source.conversation.name));
        tx.execute(
            "INSERT INTO conversations VALUES (?,?,?,?,?,1,?,0)",
            params![
                forked_id,
                forked_name,
                time,
                time,
                serde_json::to_string(&metadata)?,
                count
            ],
        )?;
        insert_records(&tx, &forked_id, 0, &source.records[..count as usize])?;
        if let Some(configuration) = metadata.get("runtime_config") {
            tx.execute(
                "INSERT INTO configuration_versions VALUES (?,1,?,?)",
                params![forked_id, serde_json::to_string(configuration)?, time],
            )?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO navigation VALUES ('selected',?)",
            [&forked_id],
        )?;
        tx.commit()?;
        self.page(&forked_id, None, 60)
    }

    /// Archive the verified complete source before changing its active transcript.
    /// AiO mainline follows Python's append-only segmentation contract instead of deleting rows.
    pub fn rewind_transcript(
        &mut self,
        id: &str,
        expected_revision: i64,
        message_count: i64,
        confirmed: bool,
    ) -> Result<SessionPage> {
        if !confirmed {
            return Err("Rewinding a conversation requires explicit confirmation.".into());
        }
        let snapshot = self.transcript_source(id, expected_revision)?;
        let checkpoint = self.checkpoint_context(&snapshot)?;
        self.verify_context_checkpoint(&snapshot, &checkpoint)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let source = checked_source(&tx, &snapshot, &checkpoint)?;
        let count = message_count.clamp(0, source.conversation.message_count);
        let payload = message_array(&source.records);
        tx.execute(
            "INSERT OR IGNORE INTO history_versions VALUES (?,?,?)",
            params![id, expected_revision, payload],
        )?;
        let archived: String = tx.query_row(
            "SELECT payload FROM history_versions WHERE session_id=? AND revision=?",
            params![id, expected_revision],
            |row| row.get(0),
        )?;
        if archived != payload {
            return Err("An existing history revision differs from the original transcript; rewind was not applied.".into());
        }
        let mut metadata: Map<String, Value> = serde_json::from_str(&source.conversation.metadata)?;
        metadata.remove("native_context_projection");
        metadata.remove("active_context_start");
        let mut cycle =
            super::assistant_frequency::at_prefix(&source.records, &snapshot.metadata, count)?;
        let retained = super::assistant_frequency::prefix_history(
            &snapshot.metadata,
            count,
            source.conversation.message_count,
        );
        if id == "aio-mainline" && count < source.conversation.message_count {
            let offset = source.conversation.message_count;
            cycle["boundary_sequence"] =
                json!(cycle["boundary_sequence"].as_i64().unwrap_or(0) + offset);
            let mut history = metadata
                .get(super::assistant_frequency::HISTORY_KEY)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            history.push(
                json!({"at_sequence":offset,"cycle":super::assistant_frequency::reset(offset,0)}),
            );
            for mut event in retained {
                event["at_sequence"] = json!(event["at_sequence"].as_i64().unwrap() + offset);
                event["cycle"]["boundary_sequence"] =
                    json!(event["cycle"]["boundary_sequence"].as_i64().unwrap() + offset);
                history.push(event);
            }
            metadata.insert(
                super::assistant_frequency::HISTORY_KEY.into(),
                json!(history),
            );
        } else {
            metadata.insert(
                super::assistant_frequency::HISTORY_KEY.into(),
                json!(retained),
            );
        }
        metadata.insert(super::assistant_frequency::CYCLE_KEY.into(), cycle);
        let time = now();
        let archives = metadata
            .entry("full_transcript_archives")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or("Full transcript archives must be an array.")?;
        archives.push(json!({
            "path":checkpoint.path,"archived_at":time,"reason":"user rewind",
            "revision":expected_revision,"original_message_count":source.conversation.message_count,
            "replacement_message_count":count,"checkpoint":checkpoint,
        }));
        metadata.insert("rewound_at".into(), json!(time));
        let total = if id == "aio-mainline" && count < source.conversation.message_count {
            insert_records(
                &tx,
                id,
                source.conversation.message_count,
                &source.records[..count as usize],
            )?;
            metadata.insert(
                "active_context_start".into(),
                json!(source.conversation.message_count),
            );
            source
                .conversation
                .message_count
                .checked_add(count)
                .ok_or("Conversation message count overflow.")?
        } else {
            tx.execute(
                "DELETE FROM messages WHERE session_id=? AND sequence>=?",
                params![id, count],
            )?;
            count
        };
        tx.execute("UPDATE conversations SET metadata=?,message_count=?,revision=revision+1,updated_at=? WHERE id=? AND revision=? AND deleted=0", params![serde_json::to_string(&metadata)?,total,time,id,expected_revision])?;
        tx.execute(
            "INSERT OR REPLACE INTO navigation VALUES ('selected',?)",
            [id],
        )?;
        tx.commit()?;
        self.page(id, None, 60)
    }

    pub(crate) fn require_transcript_owner(&self, metadata: &Value) -> Result<()> {
        let provenance = self.owner_provenance(metadata, |recorded, requested| {
            crate::config::verify_recorded_project(recorded)
                .is_ok_and(|current| current.as_deref() == Some(requested))
        });
        let ordinary_in_aio = self.scope["assistant_id"] == "aio"
            && provenance == Some("database_scope")
            && (!metadata["workspace_id"].is_null() || !metadata["workspace_path"].is_null());
        if provenance.is_none() || ordinary_in_aio {
            return Err("Conversation not found in the requested scope.".into());
        }
        Ok(())
    }

    pub(crate) fn preflight_ordinary_transcript(&self, id: &str, revision: i64) -> Result<()> {
        validate_id(id)?;
        let tx = self.db.unchecked_transaction()?;
        self.check_ordinary_transcript_target(&tx, id, revision)?;
        tx.commit()?;
        Ok(())
    }

    fn check_ordinary_transcript_target(
        &self,
        db: &Connection,
        id: &str,
        expected_revision: i64,
    ) -> Result<()> {
        if id == "aio-mainline" {
            return Err("Conversation not found in the requested scope.".into());
        }
        let conversation = load_conversation(db, id)?;
        self.require_transcript_owner(&serde_json::from_str(&conversation.metadata)?)?;
        if conversation.revision != expected_revision {
            return Err(
                "Conversation revision conflict; reload before changing its transcript.".into(),
            );
        }
        ensure_idle(db, id)
    }

    fn transcript_source(&self, id: &str, expected_revision: i64) -> Result<ContextSnapshot> {
        validate_id(id)?;
        if self.scope["assistant_id"] != "aio" {
            let tx = self.db.unchecked_transaction()?;
            self.check_ordinary_transcript_target(&tx, id, expected_revision)?;
            let snapshot = super::context::load_snapshot(&tx, id)?;
            tx.commit()?;
            return Ok(snapshot);
        }
        ensure_idle(&self.db, id)?;
        let snapshot = self.context_snapshot(id)?;
        if snapshot.source.revision != expected_revision {
            return Err(
                "Conversation revision conflict; reload before changing its transcript.".into(),
            );
        }
        Ok(snapshot)
    }
}

fn load_transcript(db: &Connection, id: &str) -> Result<TranscriptSnapshot> {
    load_transcript_records(db, load_conversation(db, id)?)
}

fn load_conversation(db: &Connection, id: &str) -> Result<TranscriptConversation> {
    db.query_row(
        "SELECT id,name,created_at,updated_at,metadata,revision,message_count FROM conversations WHERE id=? AND deleted=0",
        [id],
        |row| {
            Ok(TranscriptConversation {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                metadata: row.get(4)?,
                revision: row.get(5)?,
                message_count: row.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| "Conversation not found.".into())
}

fn load_transcript_records(
    db: &Connection,
    conversation: TranscriptConversation,
) -> Result<TranscriptSnapshot> {
    let records = db
        .prepare(
            "SELECT sequence,id,payload,digest FROM messages WHERE session_id=? ORDER BY sequence",
        )?
        .query_map([&conversation.id], |row| {
            Ok(ContextRecord {
                sequence: row.get(0)?,
                id: row.get(1)?,
                payload: row.get(2)?,
                digest: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if conversation.message_count < 0 || records.len() as i64 != conversation.message_count {
        return Err("Conversation message count differs from the complete transcript.".into());
    }
    for (index, record) in records.iter().enumerate() {
        if record.sequence != index as i64 || digest(&record.payload) != record.digest {
            return Err("Conversation sequence or original payload digest is invalid.".into());
        }
        if !serde_json::from_str::<Value>(&record.payload)?.is_object() {
            return Err("Stored conversation messages must be JSON objects.".into());
        }
    }
    Ok(TranscriptSnapshot {
        conversation,
        records,
    })
}

fn checked_source(
    db: &Connection,
    snapshot: &ContextSnapshot,
    checkpoint: &ContextCheckpoint,
) -> Result<TranscriptSnapshot> {
    ensure_idle(db, &snapshot.source.session_id)?;
    let current = load_transcript(db, &snapshot.source.session_id)?;
    if current.conversation.revision != snapshot.source.revision
        || checkpoint.source != snapshot.source
    {
        return Err(
            "Conversation revision or checkpoint source conflict; transcript was not changed."
                .into(),
        );
    }
    let attributes = fs::symlink_metadata(&checkpoint.path)?;
    if !attributes.is_file() || attributes.file_type().is_symlink() {
        return Err("Transcript checkpoint must remain a managed regular file.".into());
    }
    let bytes = fs::read(&checkpoint.path)?;
    if digest(std::str::from_utf8(&bytes)?) != checkpoint.sha256 {
        return Err("Transcript checkpoint failed SHA-256 verification.".into());
    }
    let document: Value = serde_json::from_slice(&bytes)?;
    if document["schema_version"] != 1
        || document["source"] != serde_json::to_value(&snapshot.source)?
        || document["conversation"] != serde_json::to_value(&current.conversation)?
        || document["records"] != serde_json::to_value(&current.records)?
    {
        return Err("Conversation no longer matches its verified full checkpoint; transcript was not changed.".into());
    }
    Ok(current)
}

pub(super) fn ensure_idle(db: &Connection, id: &str) -> Result<()> {
    let active: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM task_runs WHERE (session_id=?1 OR ?1='aio-mainline') AND state NOT IN ('completed','cancelled','failed','interrupted'))",[id],|row|row.get(0))?;
    if active {
        return Err("A run is already active or queued for this conversation.".into());
    }
    if table_exists(db,"aio_tasks")? && db.query_row("SELECT EXISTS(SELECT 1 FROM aio_tasks WHERE (branch=?1 OR ?1='aio-mainline') AND state NOT IN ('completed','cancelled','failed','interrupted'))",[id],|row|row.get::<_,bool>(0))? {
        return Err("An AiO task is active or queued for this conversation.".into());
    }
    Ok(())
}

fn fork_metadata(
    scope: &Value,
    source: &Map<String, Value>,
    id: &str,
    count: i64,
    workspace: Option<&Path>,
) -> Result<Map<String, Value>> {
    let aio =
        id == "aio-mainline" || source.get("assistant_id").and_then(Value::as_str) == Some("aio");
    let mut metadata = if aio {
        let root = if id == "aio-mainline" {
            workspace
        } else {
            source
                .get("workspace_path")
                .and_then(Value::as_str)
                .map(Path::new)
        }
        .ok_or("An AiO mainline fork requires its current workspace.")?;
        let root = fs::canonicalize(root)?;
        let configuration = source
            .get("runtime_config")
            .ok_or("AiO forks require their source runtime configuration.")?;
        let mut fields = Map::from_iter([
            ("assistant_id".into(), json!("aio")),
            ("workspace_path".into(), json!(root)),
            ("parent".into(), json!("aio-mainline")),
            ("runtime_config".into(), configuration.clone()),
            (
                "executor_role".into(),
                source
                    .get("executor_role")
                    .cloned()
                    .unwrap_or(json!("main")),
            ),
        ]);
        if let Some(task) = source.get("task_id") {
            fields.insert("forked_task_id".into(), task.clone());
        }
        fields
    } else {
        scope.as_object().cloned().unwrap_or_default()
    };
    for key in ["pinned_skills", "pinned_skill_bindings", "runtime_config"] {
        if let Some(value) = source.get(key) {
            metadata.insert(key.into(), value.clone());
        }
    }
    metadata.remove("native_context_projection");
    metadata.remove("active_context_start");
    metadata.insert("forked_from".into(), json!(id));
    metadata.insert("forked_message_count".into(), json!(count));
    Ok(metadata)
}

pub(super) fn insert_records(
    db: &Connection,
    id: &str,
    start: i64,
    records: &[ContextRecord],
) -> Result<()> {
    let mut insert = db.prepare("INSERT INTO messages VALUES (?,?,?,?,?)")?;
    for (offset, record) in records.iter().enumerate() {
        insert.execute(params![
            id,
            start + offset as i64,
            Uuid::new_v4().simple().to_string(),
            record.payload,
            record.digest
        ])?;
    }
    Ok(())
}

fn message_array(records: &[ContextRecord]) -> String {
    format!(
        "[{}]",
        records
            .iter()
            .map(|record| record.payload.as_str())
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn table_exists(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?)",
        [name],
        |row| row.get(0),
    )?)
}

fn json_rows(db: &Connection, sql: &str, parameters: impl Params) -> Result<Vec<Value>> {
    let mut statement = db.prepare(sql)?;
    let columns = statement
        .column_names()
        .map(|name| name.to_string())
        .collect::<Vec<_>>();
    Ok(statement
        .query_map(parameters, |row| {
            let mut fields = Map::new();
            for (index, name) in columns.iter().enumerate() {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(value) => json!(value),
                    ValueRef::Real(value) => json!(value),
                    ValueRef::Text(_) => json!(row.get::<_, String>(index)?),
                    ValueRef::Blob(_) => {
                        return Err(rusqlite::Error::InvalidColumnType(
                            index,
                            name.clone(),
                            rusqlite::types::Type::Blob,
                        ));
                    }
                };
                fields.insert(name.clone(), value);
            }
            Ok(Value::Object(fields))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn decode_field(row: &mut Value, key: &str) -> Result<()> {
    row[key] = serde_json::from_str(
        row[key]
            .as_str()
            .ok_or("Stored record field must be JSON text.")?,
    )?;
    Ok(())
}

fn sanitize_configuration(value: &mut Value, key: &str) {
    if let Some(configuration) = value.get_mut(key) {
        *configuration = models::without_secrets(configuration);
    }
}

fn export_assistant_records(db: &Connection, id: &str) -> Result<Value> {
    let mainline = id == "aio-mainline";
    let mut tasks = json_rows(
        db,
        "SELECT * FROM aio_tasks WHERE ? OR branch=? ORDER BY rowid",
        params![mainline, id],
    )?;
    for task in &mut tasks {
        decode_field(task, "configuration")?;
        sanitize_configuration(task, "configuration");
        decode_field(task, "result")?;
    }
    let segments = json_rows(
        db,
        "SELECT * FROM aio_segments WHERE ? OR id IN (SELECT segment FROM aio_events WHERE branch=?) ORDER BY id",
        params![mainline, id],
    )?;
    let last_sequence: i64 = db.query_row(
        "SELECT COALESCE(MAX(sequence),0) FROM aio_events",
        [],
        |row| row.get(0),
    )?;
    let mut events = json_rows(
        db,
        "SELECT e.*,o.state AS delivery_state FROM aio_events e LEFT JOIN aio_outbox o ON o.id=e.id WHERE (? OR e.branch=?) AND e.sequence<=? ORDER BY e.sequence",
        params![mainline, id, last_sequence],
    )?;
    for event in &mut events {
        decode_field(event, "payload")?;
        sanitize_configuration(&mut event["payload"], "configuration");
    }
    Ok(
        json!({"assistant_id":"aio","mainline_id":"aio-mainline","segments":segments,"tasks":tasks,"events":events,"last_event_sequence":last_sequence}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(count: i64) -> (tempfile::TempDir, SessionStore, String) {
        let directory = tempfile::tempdir().unwrap();
        let project = crate::config::canonical_project(directory.path()).unwrap();
        let mut store = SessionStore::open(directory.path(), &project).unwrap();
        let page = store.create(Some("原文😀"), Map::from_iter([
            ("runtime_config".into(), json!({"api_key":"private", "settings":{"api_proxy":"http://user:private@proxy.invalid:80"},"unknown":42})),
            ("pinned_skills".into(), json!(["writer"])),
            ("pinned_skill_bindings".into(), json!({"writer":{"kind":"local","scope":"User","path":"canonical/writer/SKILL.md"}})),
            ("active_context_start".into(), json!(count.saturating_sub(1))),
        ])).unwrap();
        seed(&mut store, &page.id, count);
        (directory, store, page.id)
    }

    fn seed(store: &mut SessionStore, id: &str, count: i64) {
        let tx = store.db.transaction().unwrap();
        for index in 0..count {
            let payload = format!(
                r#"{{ "role":"{}","content":"original {index}\r\n中文😀","unknown":{{"token":"ordinary-{index}"}} }}"#,
                if index % 2 == 0 { "user" } else { "Reverie" }
            );
            tx.execute(
                "INSERT INTO messages VALUES (?,?,?,?,?)",
                params![
                    id,
                    index,
                    Uuid::new_v4().simple().to_string(),
                    payload,
                    digest(&payload)
                ],
            )
            .unwrap();
        }
        tx.execute(
            "UPDATE conversations SET message_count=?,revision=revision+1 WHERE id=?",
            params![count, id],
        )
        .unwrap();
        tx.commit().unwrap();
    }

    fn revision(store: &SessionStore, id: &str) -> i64 {
        store
            .db
            .query_row(
                "SELECT revision FROM conversations WHERE id=?",
                [id],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn raw(store: &SessionStore, id: &str) -> Vec<ContextRecord> {
        load_transcript(&store.db, id).unwrap().records
    }

    fn history_count(store: &SessionStore, id: &str) -> i64 {
        store
            .db
            .query_row(
                "SELECT count(*) FROM history_versions WHERE session_id=?",
                [id],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn ordinary_transcript_rejects_foreign_metadata_before_writing_a_checkpoint() {
        let (directory, mut store, id) = fixture(4);
        let foreign = tempfile::tempdir().unwrap();
        let foreign = crate::config::canonical_project(foreign.path()).unwrap();
        let before = raw(&store, &id);
        let expected = revision(&store, &id);
        for metadata in [
            crate::config::workspace_metadata(&foreign),
            json!({"assistant_id":"aio"}),
            json!({"workspace_path":7}),
        ] {
            store
                .db
                .execute(
                    "UPDATE conversations SET metadata=? WHERE id=?",
                    params![metadata.to_string(), id],
                )
                .unwrap();
            assert!(
                store
                    .fork_transcript(&id, expected, Some(2), None, None)
                    .is_err()
            );
            assert!(store.rewind_transcript(&id, expected, 1, true).is_err());
            assert_eq!(store.selected().unwrap().as_deref(), Some(id.as_str()));
            assert_eq!(raw(&store, &id), before);
            assert_eq!(history_count(&store, &id), 0);
            assert_eq!(revision(&store, &id), expected);
            assert!(!directory.path().join("context_checkpoints").exists());
        }
    }

    #[test]
    fn export_reads_all_raw_rows_and_sanitizes_configuration_only() {
        let (_directory, store, id) = fixture(73);
        let before = raw(&store, &id);
        let exported = store.export_transcript(&id).unwrap();
        assert_eq!(exported["messages"].as_array().unwrap().len(), 73);
        assert_eq!(exported["transcript_records"], json!(before));
        assert_eq!(exported["messages"][1]["role"], "assistant");
        assert_eq!(exported["messages"][0]["unknown"]["token"], "ordinary-0");
        assert!(
            exported["metadata"]["runtime_config"]
                .get("api_key")
                .is_none()
        );
        assert_eq!(
            exported["metadata"]["runtime_config"]["settings"]["api_proxy"],
            "http://proxy.invalid:80"
        );
        assert_eq!(exported["metadata"]["runtime_config"]["unknown"], 42);
        assert!(
            exported["configuration_versions"][0]["configuration"]
                .get("api_key")
                .is_none()
        );
        assert_eq!(raw(&store, &id), before);
    }

    #[test]
    fn fork_clamps_global_prefix_and_preserves_raw_payloads_with_new_row_ids() {
        let (_directory, mut store, id) = fixture(73);
        let before = raw(&store, &id);
        let expected = revision(&store, &id);
        for (requested, count) in [
            (Some(-1), 0),
            (Some(0), 0),
            (Some(1), 1),
            (Some(73), 73),
            (Some(100), 73),
            (None, 73),
        ] {
            let forked = store
                .fork_transcript(&id, expected, requested, None, None)
                .unwrap();
            let records = raw(&store, &forked.id);
            assert_eq!(records.len(), count);
            assert!(!forked.metadata.contains_key("active_context_start"));
            assert!(!forked.metadata.contains_key("native_context_projection"));
            assert_eq!(forked.metadata["forked_from"], id);
            assert_eq!(forked.metadata["pinned_skills"], json!(["writer"]));
            assert_eq!(
                forked.metadata["pinned_skill_bindings"],
                json!({"writer":{"kind":"local","scope":"User","path":"canonical/writer/SKILL.md"}})
            );
            assert_eq!(forked.metadata["runtime_config"]["api_key"], "private");
            for (source, copied) in before.iter().zip(&records) {
                assert_eq!(
                    (&copied.payload, &copied.digest),
                    (&source.payload, &source.digest)
                );
                assert_ne!(copied.id, source.id);
            }
            assert_eq!(
                store.selected().unwrap().as_deref(),
                Some(forked.id.as_str())
            );
        }
        assert_eq!(raw(&store, &id), before);
        assert_eq!(revision(&store, &id), expected);
    }

    #[test]
    fn rewind_requires_confirmation_and_the_exact_revision() {
        let (directory, mut store, id) = fixture(3);
        let expected = revision(&store, &id);
        let before = raw(&store, &id);
        assert!(store.rewind_transcript(&id, expected, 1, false).is_err());
        assert!(store.rewind_transcript(&id, expected - 1, 1, true).is_err());
        assert!(
            store
                .fork_transcript(&id, expected - 1, Some(1), None, None)
                .is_err()
        );
        assert!(!directory.path().join("context_checkpoints").exists());
        assert_eq!(raw(&store, &id), before);
        assert_eq!(history_count(&store, &id), 0);
    }

    #[test]
    fn rewind_archives_exact_full_source_before_retaining_the_global_prefix() {
        let (_directory, mut store, id) = fixture(73);
        let before = raw(&store, &id);
        let metadata: String = store
            .db
            .query_row(
                "SELECT metadata FROM conversations WHERE id=?",
                [&id],
                |row| row.get(0),
            )
            .unwrap();
        let expected = revision(&store, &id);
        let page = store.rewind_transcript(&id, expected, 13, true).unwrap();
        assert_eq!(page.total, 13);
        assert_eq!(raw(&store, &id), before[..13]);
        assert!(!page.metadata.contains_key("active_context_start"));
        assert!(!page.metadata.contains_key("native_context_projection"));
        let archive = &page.metadata["full_transcript_archives"][0];
        let checkpoint: ContextCheckpoint =
            serde_json::from_value(archive["checkpoint"].clone()).unwrap();
        let document: Value = serde_json::from_slice(&fs::read(checkpoint.path).unwrap()).unwrap();
        assert_eq!(document["records"], json!(before));
        assert_eq!(document["conversation"]["metadata"], metadata);
        let payload: String = store
            .db
            .query_row(
                "SELECT payload FROM history_versions WHERE session_id=? AND revision=?",
                params![id, expected],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(payload, message_array(&before));
        assert_eq!(
            store.export_transcript(&id).unwrap()["history_versions"][0]["messages"]
                .as_array()
                .unwrap()
                .len(),
            73
        );
    }

    #[test]
    fn rewind_clamps_negative_and_oversized_counts() {
        for (requested, total) in [(-8, 0), (100, 3)] {
            let (_directory, mut store, id) = fixture(3);
            let expected = revision(&store, &id);
            assert_eq!(
                store
                    .rewind_transcript(&id, expected, requested, true)
                    .unwrap()
                    .total,
                total
            );
        }
    }

    #[test]
    fn every_nonterminal_run_blocks_fork_and_rewind() {
        for state in [
            "queued",
            "running",
            "stopping",
            "waiting_pause",
            "paused",
            "waiting_user",
            "verifying",
            "waiting_incorporation",
        ] {
            let (_directory, mut store, id) = fixture(3);
            store.db.execute("INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,created_at,updated_at) VALUES ('run',?,1,'{}','.',?,'created','updated')", params![id,state]).unwrap();
            let expected = revision(&store, &id);
            assert!(
                store
                    .fork_transcript(&id, expected, Some(1), None, None)
                    .is_err(),
                "{state}"
            );
            assert!(
                store.rewind_transcript(&id, expected, 1, true).is_err(),
                "{state}"
            );
            assert_eq!(raw(&store, &id).len(), 3);
            assert_eq!(history_count(&store, &id), 0);
        }
    }

    #[test]
    fn corrupt_checkpoint_or_record_digest_cannot_change_a_transcript() {
        let (_directory, mut store, id) = fixture(3);
        let expected = revision(&store, &id);
        let snapshot = store.context_snapshot(&id).unwrap();
        let checkpoint = store.checkpoint_context(&snapshot).unwrap();
        fs::write(&checkpoint.path, b"{}").unwrap();
        assert!(store.rewind_transcript(&id, expected, 1, true).is_err());
        assert!(
            store
                .fork_transcript(&id, expected, None, None, None)
                .is_err()
        );
        assert_eq!(raw(&store, &id).len(), 3);
        assert_eq!(history_count(&store, &id), 0);
        store
            .db
            .execute(
                "UPDATE messages SET digest='corrupt' WHERE session_id=? AND sequence=0",
                [&id],
            )
            .unwrap();
        assert!(store.export_transcript(&id).is_err());
    }

    #[test]
    fn transaction_rechecks_checkpoint_source_and_rolls_back_archive_on_failure() {
        let (_directory, mut store, id) = fixture(3);
        let snapshot = store.context_snapshot(&id).unwrap();
        let checkpoint = store.checkpoint_context(&snapshot).unwrap();
        store.rename(&id, "changed after checkpoint").unwrap();
        let tx = store
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        assert!(checked_source(&tx, &snapshot, &checkpoint).is_err());
        drop(tx);
        let before = raw(&store, &id);
        store.db.execute_batch("CREATE TRIGGER reject_rewind BEFORE UPDATE ON conversations BEGIN SELECT RAISE(ABORT,'test failure'); END;").unwrap();
        let expected = revision(&store, &id);
        assert!(store.rewind_transcript(&id, expected, 1, true).is_err());
        assert_eq!(raw(&store, &id), before);
        assert_eq!(history_count(&store, &id), 0);
    }

    #[test]
    fn an_existing_different_history_revision_cannot_be_overwritten() {
        let (_directory, mut store, id) = fixture(3);
        let expected = revision(&store, &id);
        store
            .db
            .execute(
                "INSERT INTO history_versions VALUES (?,?,'[]')",
                params![id, expected],
            )
            .unwrap();
        assert!(store.rewind_transcript(&id, expected, 1, true).is_err());
        assert_eq!(raw(&store, &id).len(), 3);
    }

    fn aio_fixture() -> (tempfile::TempDir, SessionStore) {
        let directory = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_assistant(directory.path()).unwrap();
        store.db.execute("INSERT INTO conversations VALUES ('aio-mainline','AiO','created','updated',?,1,0,0)", [serde_json::to_string(&json!({"assistant_id":"aio","runtime_config":{"model":"kept"},"pinned_skills":["writer"],"task_id":"source-task","executor_role":"main"})).unwrap()]).unwrap();
        seed(&mut store, "aio-mainline", 3);
        (directory, store)
    }

    fn add_aio_tables(store: &SessionStore) {
        store.db.execute_batch("CREATE TABLE aio_segments(id INTEGER PRIMARY KEY,date TEXT NOT NULL,summary TEXT NOT NULL); CREATE TABLE aio_events(sequence INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,segment INTEGER NOT NULL,kind TEXT NOT NULL,branch TEXT NOT NULL,created_at TEXT NOT NULL,payload TEXT NOT NULL); CREATE TABLE aio_tasks(id TEXT PRIMARY KEY,branch TEXT NOT NULL UNIQUE,workspace TEXT NOT NULL,configuration TEXT NOT NULL,state TEXT NOT NULL,revision INTEGER NOT NULL,acceptance TEXT NOT NULL,result TEXT NOT NULL); CREATE TABLE aio_outbox(id TEXT PRIMARY KEY,branch TEXT NOT NULL,state TEXT NOT NULL,created_at TEXT NOT NULL);").unwrap();
    }

    #[test]
    fn aio_export_scopes_tasks_segments_and_events_without_redacting_user_payloads() {
        let (_directory, mut store) = aio_fixture();
        add_aio_tables(&store);
        let branch = store.create(Some("branch"), Map::new()).unwrap().id;
        for (index, owner) in [(1, branch.as_str()), (2, "other-branch")] {
            store
                .db
                .execute(
                    "INSERT INTO aio_segments VALUES (?,'today','summary')",
                    [index],
                )
                .unwrap();
            store
                .db
                .execute(
                    "INSERT INTO aio_tasks VALUES (?,?,'.',?,'completed',1,'acceptance',?)",
                    params![
                        format!("task-{index}"),
                        owner,
                        r#"{"api_key":"private","unknown":42}"#,
                        r#"{"token":"ordinary-result"}"#
                    ],
                )
                .unwrap();
            store.db.execute("INSERT INTO aio_events VALUES (?,?,?,'result',?,'today',?)",params![index,format!("event-{index}"),index,owner,r#"{"configuration":{"api_key":"private","unknown":42},"token":"ordinary-event"}"#]).unwrap();
            store
                .db
                .execute(
                    "INSERT INTO aio_outbox VALUES (?,?,'delivered','today')",
                    params![format!("event-{index}"), owner],
                )
                .unwrap();
        }
        let exported = store.export_transcript(&branch).unwrap();
        let records = &exported["assistant_records"];
        assert_eq!(records["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(records["segments"].as_array().unwrap().len(), 1);
        assert_eq!(records["events"].as_array().unwrap().len(), 1);
        assert_eq!(records["last_event_sequence"], 2);
        assert!(
            records["tasks"][0]["configuration"]
                .get("api_key")
                .is_none()
        );
        assert_eq!(records["tasks"][0]["result"]["token"], "ordinary-result");
        assert!(
            records["events"][0]["payload"]["configuration"]
                .get("api_key")
                .is_none()
        );
        assert_eq!(records["events"][0]["payload"]["token"], "ordinary-event");
        assert_eq!(records["events"][0]["delivery_state"], "delivered");
        let mainline = store.export_transcript("aio-mainline").unwrap();
        assert_eq!(
            mainline["assistant_records"]["tasks"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            mainline["assistant_records"]["events"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn aio_mainline_guards_nonterminal_tasks_on_every_branch() {
        let (_directory, mut store) = aio_fixture();
        add_aio_tables(&store);
        store.db.execute("INSERT INTO aio_tasks VALUES ('task','other-branch','.','{}','waiting_incorporation',1,'acceptance','{}')",[]).unwrap();
        let expected = revision(&store, "aio-mainline");
        assert!(
            store
                .rewind_transcript("aio-mainline", expected, 1, true)
                .is_err()
        );
        assert_eq!(raw(&store, "aio-mainline").len(), 3);
        assert_eq!(history_count(&store, "aio-mainline"), 0);
        store
            .db
            .execute("UPDATE aio_tasks SET state='completed'", [])
            .unwrap();
        let snapshot = store.context_snapshot("aio-mainline").unwrap();
        let checkpoint = store.checkpoint_context(&snapshot).unwrap();
        store.db.execute("INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,created_at,updated_at) VALUES ('run','aio-mainline',1,'{}','.','waiting_user','created','updated')",[]).unwrap();
        let tx = store
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        assert!(checked_source(&tx, &snapshot, &checkpoint).is_err());
    }

    #[test]
    fn malformed_archive_metadata_rolls_back_history_and_raw_rows() {
        let (_directory, mut store, id) = fixture(3);
        let expected = revision(&store, &id);
        store
            .update_metadata(
                &id,
                Map::from_iter([("full_transcript_archives".into(), json!({"invalid":true}))]),
                expected,
            )
            .unwrap();
        let before = raw(&store, &id);
        let expected = revision(&store, &id);
        assert!(store.rewind_transcript(&id, expected, 1, true).is_err());
        assert_eq!(revision(&store, &id), expected);
        assert_eq!(raw(&store, &id), before);
        assert_eq!(history_count(&store, &id), 0);
    }

    #[test]
    fn native_projection_references_do_not_survive_fork_or_rewind() {
        use crate::compaction::{
            self, CompactionKind, CompactionOptions, CompactionOutcome, CompactionResponse,
        };
        let (_directory, mut store, id) = fixture(73);
        let expected = revision(&store, &id);
        store
            .update_metadata(
                &id,
                Map::from_iter([("active_context_start".into(), json!(0))]),
                expected,
            )
            .unwrap();
        let snapshot = store.context_snapshot(&id).unwrap();
        let checkpoint = store.checkpoint_context(&snapshot).unwrap();
        let request = compaction::prepare(
            &snapshot,
            &checkpoint,
            CompactionKind::Compression,
            &CompactionOptions {
                max_tokens: 131072,
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
        let CompactionOutcome::Ready(prepared) = compaction::complete(
            &request,
            CompactionResponse::Text(
                "Summary:\n1. **Primary Request and Intent:**\n- Preserve original transcript."
                    .into(),
            ),
            &json!({"model":"fixture"}),
        )
        .unwrap() else {
            panic!("fixture must reduce the active context");
        };
        let reduced = store
            .segment_context(&snapshot, &checkpoint, &prepared, "projection-fixture")
            .unwrap();
        assert!(reduced.metadata.contains_key("native_context_projection"));
        let forked = store
            .fork_transcript(&id, reduced.source.revision, Some(3), None, None)
            .unwrap();
        assert!(!forked.metadata.contains_key("native_context_projection"));
        assert!(!forked.metadata.contains_key("active_context_start"));
        let rewound = store
            .rewind_transcript(&id, reduced.source.revision, 3, true)
            .unwrap();
        assert!(!rewound.metadata.contains_key("native_context_projection"));
        assert!(!rewound.metadata.contains_key("active_context_start"));
        assert_eq!(store.history(&id).unwrap().len(), 3);
    }

    #[test]
    fn aio_mainline_fork_requires_workspace_and_has_independent_provenance() {
        let (directory, mut store) = aio_fixture();
        let expected = revision(&store, "aio-mainline");
        assert!(
            store
                .fork_transcript("aio-mainline", expected, None, None, None)
                .is_err()
        );
        let forked = store
            .fork_transcript(
                "aio-mainline",
                expected,
                Some(2),
                None,
                Some(directory.path()),
            )
            .unwrap();
        assert!(forked.id.starts_with("aio-fork-"));
        assert_eq!(forked.metadata["parent"], "aio-mainline");
        assert_eq!(forked.metadata["forked_task_id"], "source-task");
        assert!(!forked.metadata.contains_key("task_id"));
        assert_eq!(forked.metadata["runtime_config"]["model"], "kept");
        assert_eq!(forked.metadata["executor_role"], "main");
        assert_eq!(forked.total, 2);
        assert_eq!(raw(&store, "aio-mainline").len(), 3);
    }

    #[test]
    fn aio_mainline_rewind_appends_active_prefix_and_preserves_original_rows() {
        let (_directory, mut store) = aio_fixture();
        let before = raw(&store, "aio-mainline");
        let expected = revision(&store, "aio-mainline");
        let page = store
            .rewind_transcript("aio-mainline", expected, 1, true)
            .unwrap();
        let after = raw(&store, "aio-mainline");
        assert_eq!(&after[..3], before.as_slice());
        assert_eq!(after[3].payload, before[0].payload);
        assert_eq!(page.total, 4);
        assert_eq!(page.metadata["active_context_start"], 3);
        assert_eq!(store.history("aio-mainline").unwrap().len(), 1);
        assert_eq!(history_count(&store, "aio-mainline"), 1);
    }

    #[test]
    fn aio_mainline_zero_rewind_archives_without_deleting_original_rows() {
        let (_directory, mut store) = aio_fixture();
        let before = raw(&store, "aio-mainline");
        let expected = revision(&store, "aio-mainline");
        let page = store
            .rewind_transcript("aio-mainline", expected, 0, true)
            .unwrap();
        assert_eq!(raw(&store, "aio-mainline"), before);
        assert_eq!(page.total, 3);
        assert_eq!(page.metadata["active_context_start"], 3);
        assert!(store.history("aio-mainline").unwrap().is_empty());
        assert_eq!(history_count(&store, "aio-mainline"), 1);
    }
}
