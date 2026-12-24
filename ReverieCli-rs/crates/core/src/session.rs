use crate::{Result, config};
use chrono::Local;
use reverie_protocol::{SessionInfo, SessionPage};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

pub mod assistant_frequency;
pub mod context;
pub(crate) mod defaults;
pub mod disk_recovery;
mod local_media;
mod pending;
mod queued_recovery;
pub(crate) use queued_recovery::STARTED_ROOT as NATIVE_STARTED_ROOT;
mod runs;
mod search;
mod steering;
mod tool_runs;
mod transcript;

pub struct SessionStore {
    pub(crate) db: Connection,
    pub database_path: PathBuf,
    base: PathBuf,
    scope: Value,
}

pub fn now() -> String {
    Local::now()
        .naive_local()
        .format("%Y-%m-%dT%H:%M:%S%.6f")
        .to_string()
}

fn digest(value: &str) -> String {
    Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn stored(message: &Value) -> Value {
    let mut message = message.clone();
    if message["role"] == "assistant" {
        message["role"] = json!("Reverie");
    }
    message
}

fn wire(mut message: Value) -> Value {
    if message["role"] == "Reverie" {
        message["role"] = json!("assistant");
    }
    message
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err("Invalid conversation identifier.".into());
    }
    Ok(())
}

impl SessionStore {
    /// A worker connection to this exact initialized store, without migration or import.
    pub(crate) fn reopen_existing(&self) -> Result<Self> {
        let db =
            Connection::open_with_flags(&self.database_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_secs(10))?;
        let version: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version != 7 {
            return Err("Recovery worker requires the existing schema7 session store.".into());
        }
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        Ok(Self {
            db,
            database_path: self.database_path.clone(),
            base: self.base.clone(),
            scope: self.scope.clone(),
        })
    }

    pub fn open(base: &Path, project: &Path) -> Result<Self> {
        Self::open_with_scope(base, config::workspace_metadata(project))
    }

    pub fn open_assistant(base: &Path) -> Result<Self> {
        Self::open_with_scope(base, json!({"assistant_id":"aio"}))
    }

    fn open_with_scope(base: &Path, scope: Value) -> Result<Self> {
        Self::open_scoped(base, scope, None).map(|(store, _)| store)
    }

    fn open_scoped(base: &Path, scope: Value, freeze: Option<&Value>) -> Result<(Self, usize)> {
        fs::create_dir_all(base)?;
        // SQLite and tempfile both need a verbatim Windows path, including the
        // temporary backup and its final no-clobber rename.
        #[cfg(windows)]
        let base = base.canonicalize()?;
        #[cfg(not(windows))]
        let base = base.to_owned();
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(base.join("conversations.initialize.lock"))?;
        lock.lock()?;
        let database_path = base.join("conversations.sqlite3");
        if freeze.is_some() {
            defaults::backup_sources(&base)?;
        }
        let existed = database_path.is_file() && database_path.metadata()?.len() > 0;
        let mut db = Connection::open(&database_path)?;
        db.busy_timeout(Duration::from_secs(10))?;
        let version: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version > 7 {
            return Err("Conversation database requires a newer Reverie version.".into());
        }
        if existed {
            let backup = base.join("backups/conversations.before-rust-3.0.sqlite3");
            if !backup.exists() {
                fs::create_dir_all(backup.parent().unwrap())?;
                let staged = tempfile::NamedTempFile::new_in(backup.parent().unwrap())?;
                db.backup("main", staged.path(), rusqlite::backup::NO_PROGRESS)?;
                verify_backup(staged.path())?;
                staged.persist_noclobber(&backup).map_err(|e| e.error)?;
            }
            verify_backup(&backup)?;
        }
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        if db.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))? != "wal" {
            db.execute_batch("PRAGMA journal_mode=WAL;")?;
        }
        if version != 7 {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(include_str!("schema.sql"))?;
            let columns: Vec<String> = tx
                .prepare("PRAGMA table_info(task_runs)")?
                .query_map([], |row| row.get(1))?
                .collect::<rusqlite::Result<_>>()?;
            if !columns.iter().any(|name| name == "request") {
                tx.execute_batch(
                    "ALTER TABLE task_runs ADD COLUMN request TEXT NOT NULL DEFAULT '{}';",
                )?;
            }
            tx.execute_batch("INSERT INTO message_search(message_search) VALUES ('rebuild'); INSERT INTO stream_chunks(session_id,run_id,kind,content,updated_at) SELECT session_id,run_id,kind,content,updated_at FROM stream_fragments; DELETE FROM stream_fragments;")?;
            tx.commit()?;
        }
        local_media::initialize(&db)?;
        let mut store = Self {
            db,
            database_path,
            base,
            scope,
        };
        store.migrate_legacy()?;
        let frozen = if let Some(configuration) = freeze {
            store.freeze_missing_runtime_config(configuration)?
        } else {
            0
        };
        Ok((store, frozen))
    }

    fn freeze_missing_runtime_config(&mut self, configuration: &Value) -> Result<usize> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rows: Vec<(String, String, i64)> = tx
            .prepare("SELECT id,metadata,revision FROM conversations WHERE deleted=0 ORDER BY id")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let encoded = serde_json::to_string(configuration)?;
        let time = now();
        let mut frozen = 0;
        for (id, metadata, revision) in rows {
            let mut metadata: Map<String, Value> = serde_json::from_str(&metadata)?;
            if metadata.contains_key("runtime_config") {
                continue;
            }
            metadata.insert("runtime_config".into(), configuration.clone());
            tx.execute(
                "UPDATE conversations SET metadata=?,revision=revision+1 WHERE id=?",
                params![serde_json::to_string(&metadata)?, id],
            )?;
            tx.execute(
                "INSERT INTO configuration_versions VALUES (?,?,?,?)",
                params![id, revision + 1, encoded, time],
            )?;
            frozen += 1;
        }
        tx.commit()?;
        Ok(frozen)
    }

    fn migrate_legacy(&mut self) -> Result<()> {
        let directory = self.base.join("sessions");
        if !directory.is_dir() {
            return Ok(());
        }
        let mut paths = fs::read_dir(directory)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for path in paths
            .into_iter()
            .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        {
            let file_id = path
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            validate_id(file_id)?;
            if self
                .db
                .query_row("SELECT 1 FROM conversations WHERE id=?", [file_id], |_| {
                    Ok(())
                })
                .optional()?
                .is_some()
            {
                continue;
            }
            let bytes = fs::read(&path)?;
            let data: Value = serde_json::from_slice(&bytes)?;
            let id = data["id"]
                .as_str()
                .ok_or("Legacy conversation is missing its identifier.")?;
            validate_id(id)?;
            if id != file_id {
                return Err("Legacy conversation identity does not match its filename.".into());
            }
            let mut meta = data["metadata"].as_object().cloned().unwrap_or_default();
            if self.scope.get("workspace_id").is_some()
                && meta
                    .get("workspace_id")
                    .and_then(Value::as_str)
                    .is_some_and(|value| {
                        !value.is_empty() && value != self.scope["workspace_id"].as_str().unwrap()
                    })
            {
                continue;
            }
            if self.scope.get("workspace_id").is_some()
                && let Some(owner) = meta
                    .get("workspace_path")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                && config::workspace_metadata(Path::new(owner))["workspace_id"]
                    != self.scope["workspace_id"]
            {
                continue;
            }
            meta.extend(self.scope.as_object().unwrap().clone());
            meta.entry("configuration_origin")
                .or_insert(json!("legacy-workspace-default"));
            let messages = data["messages"]
                .as_array()
                .ok_or("Legacy conversation messages must be an array.")?;
            let tx = self
                .db
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            let inserted = tx.execute("INSERT OR IGNORE INTO conversations(id,name,created_at,updated_at,metadata,revision,message_count,deleted) VALUES (?,?,?,?,?,1,?,0)", params![id, data["name"].as_str().ok_or("Legacy conversation name is missing.")?,data["created_at"].as_str().ok_or("Legacy creation time is missing.")?,data["updated_at"].as_str().ok_or("Legacy update time is missing.")?,serde_json::to_string(&meta)?,messages.len() as i64])?;
            if inserted != 0 {
                insert_messages(&tx, id, 0, messages)?;
                tx.execute(
                    "INSERT OR IGNORE INTO migrations VALUES (?,?)",
                    params![file_id, digest(&serde_json::to_string(&data)?)],
                )?;
            }
            tx.commit()?;
        }
        Ok(())
    }

    pub fn create(
        &mut self,
        name: Option<&str>,
        metadata: Map<String, Value>,
    ) -> Result<SessionPage> {
        self.create_with_selection(name, metadata, true)
    }

    pub(crate) fn create_unselected(
        &mut self,
        metadata: Map<String, Value>,
    ) -> Result<SessionPage> {
        self.create_with_selection(None, metadata, false)
    }

    fn create_with_selection(
        &mut self,
        name: Option<&str>,
        metadata: Map<String, Value>,
        select: bool,
    ) -> Result<SessionPage> {
        let id = Uuid::new_v4().simple().to_string();
        let time = now();
        let mut metadata = metadata;
        metadata.extend(self.scope.as_object().unwrap().clone());
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO conversations VALUES (?,?,?,?,?,1,0,0)",
            params![
                id,
                name.filter(|name| !name.trim().is_empty())
                    .unwrap_or("New conversation"),
                time,
                time,
                serde_json::to_string(&metadata)?
            ],
        )?;
        if let Some(configuration) = metadata.get("runtime_config") {
            tx.execute(
                "INSERT INTO configuration_versions VALUES (?,1,?,?)",
                params![id, serde_json::to_string(configuration)?, time],
            )?;
        }
        if select {
            tx.execute(
                "INSERT OR REPLACE INTO navigation VALUES ('selected',?)",
                [&id],
            )?;
        }
        tx.commit()?;
        self.page(&id, None, 60)
    }

    pub fn page(&mut self, id: &str, before: Option<i64>, limit: i64) -> Result<SessionPage> {
        validate_id(id)?;
        let tx = self.db.transaction()?;
        let mut page = tx.query_row("SELECT id,name,created_at,updated_at,metadata,revision,message_count FROM conversations WHERE id=? AND deleted=0", [id], |row| {
            Ok((row.get::<_, String>(0)?,row.get::<_, String>(1)?,row.get::<_, String>(2)?,row.get::<_, String>(3)?,row.get::<_, String>(4)?,row.get::<_, i64>(5)?,row.get::<_, i64>(6)?))
        }).optional()?.ok_or("Conversation not found.")?;
        let end = before.unwrap_or(page.6).clamp(0, page.6);
        let start = end.saturating_sub(limit.clamp(1, 200));
        let payloads: Vec<String> = tx.prepare("SELECT payload FROM messages WHERE session_id=? AND sequence>=? AND sequence<? ORDER BY sequence")?.query_map(params![id,start,end], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut metadata: Map<String, Value> = serde_json::from_str(&page.4)?;
        disk_recovery::project_metadata(&mut metadata);
        let latest_run: Option<(String, String)> = tx
            .query_row(
                "SELECT id,state FROM task_runs WHERE session_id=? ORDER BY created_at DESC,id LIMIT 1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((run_id, state)) = latest_run {
            metadata.insert("prompt_run".into(), json!({"run_id":run_id,"state":state}));
        }
        let messages = payloads
            .into_iter()
            .map(|payload| serde_json::from_str(&payload).map(wire))
            .collect::<serde_json::Result<_>>()?;
        tx.commit()?;
        Ok(SessionPage {
            id: std::mem::take(&mut page.0),
            name: page.1,
            created_at: page.2,
            updated_at: page.3,
            metadata,
            revision: page.5,
            messages,
            total: page.6,
            before: (start > 0).then_some(start),
            interrupted_streams: self.streams(id)?,
        })
    }

    pub fn selected(&self) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row(
                "SELECT value FROM navigation WHERE key='selected'",
                [],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn list(&self) -> Result<Value> {
        let items: Vec<SessionInfo> = self.db.prepare("SELECT id,name,created_at,updated_at,message_count FROM conversations WHERE deleted=0 ORDER BY updated_at DESC,id")?.query_map([], |row| Ok(SessionInfo { id:row.get(0)?, name:row.get(1)?, created_at:row.get(2)?, updated_at:row.get(3)?,message_count:row.get(4)? }))?.collect::<rusqlite::Result<_>>()?;
        let selected = self.selected()?;
        let mut archive = Map::new();
        let mut owners = Map::new();
        for item in &items {
            let meta: String = self.db.query_row(
                "SELECT metadata FROM conversations WHERE id=?",
                [&item.id],
                |row| row.get(0),
            )?;
            let meta: Value = serde_json::from_str(&meta)?;
            if let Some(value) = meta.get("archived") {
                archive.insert(item.id.clone(), value.clone());
            }
            let mut owner = Map::new();
            for (key, source) in [
                ("assistant_id", "assistant_id"),
                ("workspace", "workspace_path"),
            ] {
                if let Some(value) = meta.get(source) {
                    owner.insert(key.into(), value.clone());
                }
            }
            owners.insert(item.id.clone(), json!(owner));
        }
        let unread: Vec<String> = self.db.prepare("SELECT r.session_id FROM conversation_read_states r JOIN conversations c ON c.id=r.session_id WHERE r.unread=1 AND c.deleted=0")?.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(
            json!({"current_session_id":selected.unwrap_or_default(),"items":items,"archive_states":archive,"owners":owners,"unread_session_ids":unread}),
        )
    }

    pub fn select(&self, id: &str) -> Result<()> {
        if self
            .db
            .query_row(
                "SELECT 1 FROM conversations WHERE id=? AND deleted=0",
                [id],
                |_| Ok(()),
            )
            .optional()?
            .is_none()
        {
            return Err("Conversation not found.".into());
        }
        self.db.execute(
            "INSERT OR REPLACE INTO navigation VALUES ('selected',?)",
            [id],
        )?;
        self.mark_read(id)
    }

    pub fn mark_read(&self, id: &str) -> Result<()> {
        self.db.execute(
            "UPDATE conversation_read_states SET unread=0 WHERE session_id=?",
            [id],
        )?;
        Ok(())
    }

    pub fn update_metadata(
        &mut self,
        id: &str,
        changes: Map<String, Value>,
        expected: i64,
    ) -> Result<i64> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (encoded, revision): (String, i64) = tx.query_row(
            "SELECT metadata,revision FROM conversations WHERE id=? AND deleted=0",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if revision != expected {
            return Err(
                "Conversation revision conflict; reload before changing configuration.".into(),
            );
        }
        let mut metadata: Map<String, Value> = serde_json::from_str(&encoded)?;
        metadata.extend(changes.clone());
        metadata.extend(self.scope.as_object().unwrap().clone());
        let time = now();
        tx.execute(
            "UPDATE conversations SET metadata=?,revision=revision+1,updated_at=? WHERE id=?",
            params![serde_json::to_string(&metadata)?, time, id],
        )?;
        if let Some(configuration) = changes.get("runtime_config") {
            tx.execute(
                "INSERT INTO configuration_versions VALUES (?,?,?,?)",
                params![
                    id,
                    revision + 1,
                    serde_json::to_string(configuration)?,
                    time
                ],
            )?;
        }
        tx.commit()?;
        Ok(revision + 1)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        if name.trim().is_empty() {
            return Err("Session name is required.".into());
        }
        if self.db.execute("UPDATE conversations SET name=?,revision=revision+1,updated_at=? WHERE id=? AND deleted=0",params![name.trim(),now(),id])? == 0 { return Err("Conversation not found.".into()); }
        Ok(())
    }

    pub fn append(&mut self, id: &str, event_id: &str, messages: &[Value]) -> Result<()> {
        let encoded = serde_json::to_string(messages)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let previous: Option<(String, String)> = tx
            .query_row(
                "SELECT session_id,digest FROM conversation_events WHERE id=?",
                [event_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((owner, hash)) = previous {
            if owner != id || hash != digest(&encoded) {
                return Err("Conversation event identity conflict.".into());
            }
            return Ok(());
        }
        let count: i64 = tx
            .query_row(
                "SELECT message_count FROM conversations WHERE id=? AND deleted=0",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or("Conversation was deleted; a stale executor cannot restore it.")?;
        insert_messages(&tx, id, count, messages)?;
        tx.execute("UPDATE conversations SET message_count=message_count+?,revision=revision+1,updated_at=? WHERE id=?",params![messages.len() as i64,now(),id])?;
        tx.execute(
            "INSERT INTO conversation_events VALUES (?,?,?)",
            params![event_id, id, digest(&encoded)],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<()> {
        if id == "aio-mainline" {
            return Err("The persistent AiO mainline cannot be deleted.".into());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "UPDATE conversations SET deleted=1,revision=revision+1 WHERE id=? AND deleted=0",
            [id],
        )? == 0
        {
            return Err("Conversation not found.".into());
        }
        tx.execute(
            "UPDATE navigation SET value=NULL WHERE key='selected' AND value=?",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn write_stream(&self, id: &str, run_id: &str, kind: &str, content: &str) -> Result<()> {
        self.db.execute("INSERT INTO stream_chunks(session_id,run_id,kind,content,updated_at) VALUES (?,?,?,?,?)",params![id,run_id,kind,content,now()])?;
        Ok(())
    }

    pub fn history(&self, id: &str) -> Result<Vec<Value>> {
        context::history(self, id)
    }

    pub(crate) fn check_saved_prompt(&self, id: &str, run_id: &str, request: &Value) -> Result<()> {
        saved_aio_prompt(&self.db, &self.scope, id, run_id, request)?;
        Ok(())
    }

    pub fn begin_run(
        &mut self,
        id: &str,
        run_id: &str,
        configuration: &Value,
        configuration_revision: i64,
        request: &Value,
        user: &Value,
    ) -> Result<()> {
        let time = now();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count: i64 = tx
            .query_row(
                "SELECT message_count FROM conversations WHERE id=? AND deleted=0",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or("Conversation not found.")?;
        let saved = saved_aio_prompt(&tx, &self.scope, id, run_id, request)?;
        if let Some(prompt) = saved
            && (user["role"] != "user" || user["content"] != prompt)
        {
            return Err("The prepared user message differs from the saved AiO task prompt.".into());
        }
        if request.get(queued_recovery::STARTED_ROOT).is_some() {
            return Err("Caller metadata cannot establish a native started root.".into());
        }
        let already_saved = saved.is_some();
        let existing: Option<(String, String, String, String)> = tx
            .query_row(
                "SELECT session_id,configuration,state,request FROM task_runs WHERE id=?",
                [run_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let mut request = request.clone();
        request["_native_started"] = json!(true);
        if let Some((owner, encoded, state, original)) = existing {
            let original: Value = serde_json::from_str(&original)?;
            let row = tx.query_row("SELECT * FROM task_runs WHERE id=?", [run_id], runs::task)?;
            let deferred =
                queued_recovery::validate_start(&tx, &self.database_path, &row, &request)?;
            if owner != id
                || serde_json::from_str::<Value>(&encoded)? != *configuration
                || !["queued", "running"].contains(&state.as_str())
                || original["_native_started"] == true
                || (original["promptAlreadySaved"] == true) != already_saved
                || original["prompt"] != *user.get("raw_prompt").unwrap_or(&user["content"])
            {
                return Err("Task is already started or its queued content differs.".into());
            }
            if deferred {
                let queued = queued_recovery::verify(&tx, &self.database_path, &row)?
                    .ok_or("The verified queue is missing.")?;
                request[queued_recovery::STARTED_ROOT] = json!(
                    queued
                        .root_identity
                        .ok_or("The verified queue has no root identity.")?
                );
                request
                    .as_object_mut()
                    .unwrap()
                    .remove(queued_recovery::FIELD);
            }
            tx.execute(
                "UPDATE task_runs SET state='running',request=?,updated_at=? WHERE id=?",
                params![serde_json::to_string(&request)?, time, run_id],
            )?;
            if deferred {
                queued_recovery::save_proof(&tx, id, run_id)?;
            }
        } else {
            if request.get(queued_recovery::FIELD).is_some() {
                return Err("Caller metadata cannot establish a native deferred queue.".into());
            }
            let execution_root = request["executionRoot"]
                .as_str()
                .or_else(|| self.scope["workspace_path"].as_str())
                .ok_or("An application-level task requires an explicit executionRoot.")?;
            let configuration_revision = if self.scope["assistant_id"] == "aio"
                && id.starts_with("aio-task-")
            {
                runs::saved_configuration_revision(&tx, id, configuration, configuration_revision)?
            } else {
                configuration_revision
            };
            tx.execute("INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,revision,result,created_at,updated_at,request) VALUES (?,?,?,?,?,'running',1,'{}',?,?,?)",params![run_id,id,configuration_revision,serde_json::to_string(configuration)?,execution_root,time,time,serde_json::to_string(&request)?])?;
        }
        if !already_saved {
            local_media::record(&tx, &request, user, &self.scope)?;
            insert_messages(&tx, id, count, std::slice::from_ref(user))?;
        }
        tx.execute("UPDATE conversations SET message_count=message_count+?,revision=revision+1,updated_at=? WHERE id=?",params![i64::from(!already_saved),time,id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn finish_run(
        &mut self,
        id: &str,
        run_id: &str,
        state: &str,
        result: &Value,
    ) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let request: String = tx.query_row(
            "SELECT request FROM task_runs WHERE id=? AND session_id=?",
            params![run_id, id],
            |row| row.get(0),
        )?;
        let task_state = if state == "completed"
            && serde_json::from_str::<Value>(&request)?["hostManaged"] == true
        {
            "verifying"
        } else {
            state
        };
        if tx.execute("UPDATE task_runs SET state=?,result=?,revision=revision+1,updated_at=? WHERE id=? AND session_id=? AND state NOT IN ('completed','cancelled','failed')",params![task_state,serde_json::to_string(result)?,now(),run_id,id])? == 0 {return Err("Task is missing or already finalized.".into());}
        tx.execute("INSERT INTO conversation_read_states VALUES (?,1) ON CONFLICT(session_id) DO UPDATE SET unread=1",[id])?;
        if matches!(state, "cancelled" | "failed" | "interrupted") {
            pending::interrupt(&tx, run_id)?;
        }
        if state == "completed" {
            tx.execute(
                "DELETE FROM stream_chunks WHERE session_id=? AND run_id=?",
                params![id, run_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn clear_stream(&self, id: &str, run_id: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM stream_chunks WHERE session_id=? AND run_id=?",
            params![id, run_id],
        )?;
        Ok(())
    }

    fn streams(&self, id: &str) -> Result<Vec<Value>> {
        let rows: Vec<(String,String,String,String)> = self.db.prepare("SELECT run_id,kind,content,updated_at FROM stream_chunks WHERE session_id=? ORDER BY sequence")?.query_map([id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut streams: Vec<Value> = Vec::new();
        for (run, kind, content, time) in rows {
            if let Some(stream) = streams
                .iter_mut()
                .find(|s| s["run_id"] == run && s["kind"] == kind)
            {
                let joined = format!(
                    "{}{}",
                    stream["content"].as_str().unwrap_or_default(),
                    content
                );
                stream["content"] = json!(joined);
                stream["updated_at"] = json!(time);
            } else {
                streams.push(json!({"session_id":id,"run_id":run,"kind":kind,"content":content,"updated_at":time,"interrupted":true}));
            }
        }
        Ok(streams)
    }
}

// Check before preparing recovery files and again inside the immediate claim transaction.
fn saved_aio_prompt<'a>(
    db: &Connection,
    scope: &Value,
    id: &str,
    run_id: &str,
    request: &'a Value,
) -> Result<Option<&'a str>> {
    match request.get("promptAlreadySaved") {
        None | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => (),
        _ => return Err("promptAlreadySaved must be a boolean.".into()),
    }
    if scope["assistant_id"] != "aio" {
        return Err(
            "A saved prompt can only be reused by an application-level AiO task branch.".into(),
        );
    }
    let prompt = request
        .get("prompt")
        .or_else(|| request.get("message"))
        .and_then(Value::as_str)
        .ok_or("A saved AiO task requires its original prompt.")?;
    let (raw, hash, message_id, event): (String,String,String,String) = db.query_row(
        "SELECT m.payload,m.digest,m.id,e.payload FROM conversations c
             JOIN aio_tasks t ON t.branch=c.id AND t.id=json_extract(c.metadata,'$.task_id')
             JOIN aio_events e ON e.id=t.id AND e.branch=t.branch AND e.kind='task.created'
             JOIN messages m ON m.session_id=c.id AND m.sequence=0 AND m.id=t.id||'-request'
             WHERE c.id=?1 AND c.deleted=0 AND c.message_count>0
               AND t.id<>'' AND c.id='aio-task-'||t.id AND json_type(c.metadata,'$.task_id')='text'
               AND json_extract(c.metadata,'$.assistant_id')='aio'
               AND json_extract(c.metadata,'$.parent')='aio-mainline'
               AND t.state IN ('queued','running') AND json_extract(m.payload,'$.role')='user'
               AND NOT EXISTS(SELECT 1 FROM messages WHERE session_id=?1 AND sequence>0
                              AND json_extract(payload,'$.role')='user')
               AND NOT EXISTS(SELECT 1 FROM task_runs WHERE session_id=?1
                 AND (((json_type(request,'$._native_tool') IS NOT 'true' OR json_type(request,'$.promptAlreadySaved')='true')
                       AND (json_type(request,'$._native_started')='true' OR state='completed'))
                   OR (json_type(request,'$.promptAlreadySaved')='true' AND id<>?2
                       AND state NOT IN ('failed','cancelled','interrupted'))))",
        params![id,run_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).optional()?.ok_or("The original AiO task input is unavailable or already claimed.")?;
    let original: Value = serde_json::from_str(&raw)?;
    if digest(&raw) != hash
        || original["role"] != "user"
        || original["event_id"] != message_id
        || original["content"] != prompt
        || serde_json::from_str::<Value>(&event)?["prompt"] != prompt
    {
        return Err(
            "The saved AiO task prompt does not match the complete requested user text.".into(),
        );
    }
    Ok(Some(prompt))
}

fn insert_messages(db: &Connection, id: &str, start: i64, messages: &[Value]) -> Result<()> {
    let mut insert = db.prepare("INSERT INTO messages VALUES (?,?,?,?,?)")?;
    for (offset, message) in messages.iter().enumerate() {
        let payload = serde_json::to_string(&stored(message))?;
        insert.execute(params![
            id,
            start + offset as i64,
            Uuid::new_v4().simple().to_string(),
            payload,
            digest(&payload)
        ])?;
    }
    Ok(())
}

fn verify_backup(path: &Path) -> Result<()> {
    let backup = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    if backup.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok" {
        return Err("Conversation backup failed integrity validation.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn database_and_migration_backup_reopen_under_a_long_windows_path() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp
            .path()
            .join("nested-projects".repeat(9))
            .join("workspace-data".repeat(9));
        assert!(base.join("conversations.sqlite3").as_os_str().len() > 260);
        drop(SessionStore::open(&base, temp.path())?);
        drop(SessionStore::open(&base, temp.path())?);
        assert!(
            base.join("backups/conversations.before-rust-3.0.sqlite3")
                .is_file()
        );
        Ok(())
    }

    #[test]
    fn queued_attachment_runs_match_raw_prompt_and_start_once_after_restart() {
        for prompt in ["查看图片\r\n😀", ""] {
            let dir = tempfile::tempdir().unwrap();
            let configuration = json!({"settings":{},"rules":"preserve"});
            let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
            let page = store
                .create(
                    None,
                    Map::from_iter([("runtime_config".into(), configuration.clone())]),
                )
                .unwrap();
            let request =
                json!({"prompt":prompt,"attachments":[{"path":"image.png","kind":"image"}]});
            store
                .register_run(
                    &page.id,
                    "queued-image",
                    &configuration,
                    page.revision,
                    "project",
                    &request,
                )
                .unwrap();
            drop(store);
            let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
            let user = json!({"role":"user","content":format!("{prompt}\n[image attachment]"),"raw_prompt":prompt,"attachments":request["attachments"]});
            store
                .begin_run(
                    &page.id,
                    "queued-image",
                    &configuration,
                    page.revision,
                    &request,
                    &user,
                )
                .unwrap();
            assert!(
                store
                    .begin_run(
                        &page.id,
                        "queued-image",
                        &configuration,
                        page.revision,
                        &request,
                        &user,
                    )
                    .is_err()
            );
            assert_eq!(store.history(&page.id).unwrap(), vec![user]);
            let runs = store.list_runs(&page.id, 10).unwrap();
            assert_eq!(runs.len(), 1);
            assert_eq!(runs[0]["state"], "running");
            assert_eq!(runs[0]["request"]["prompt"], prompt);
            assert_eq!(runs[0]["request"]["_native_started"], true);
        }
    }

    #[test]
    fn queued_attachment_runs_reject_changed_raw_prompt_without_saving_messages() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
        let configuration = json!({"settings":{}});
        let page = store
            .create(
                None,
                Map::from_iter([("runtime_config".into(), configuration.clone())]),
            )
            .unwrap();
        let request = json!({"prompt":"original"});
        store
            .register_run(
                &page.id,
                "queued-image",
                &configuration,
                page.revision,
                "project",
                &request,
            )
            .unwrap();
        for user in [
            json!({"role":"user","content":"expanded attachment","raw_prompt":"changed"}),
            json!({"role":"user","content":"changed"}),
        ] {
            assert!(
                store
                    .begin_run(
                        &page.id,
                        "queued-image",
                        &configuration,
                        page.revision,
                        &request,
                        &user,
                    )
                    .is_err()
            );
        }
        assert!(store.history(&page.id).unwrap().is_empty());
        let runs = store.list_runs(&page.id, 10).unwrap();
        assert_eq!(runs[0]["state"], "queued");
        assert!(runs[0]["request"].get("_native_started").is_none());
    }

    fn saved_task_fixture() -> (
        tempfile::TempDir,
        tempfile::TempDir,
        crate::modes::aio::AioStore,
        Value,
    ) {
        let app = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().to_str().unwrap().to_owned();
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        let snapshot = json!({"settings":{"mode":"aio"}});
        aio.enable(&snapshot).unwrap();
        let revision = aio.state().unwrap()["native_revision"].as_u64().unwrap();
        let accepted = aio.accept_decision(&json!({"speech":"","tasks":[{"workspace":root,"mode":"reverie","actor":"worker","role":"work","prompt":"  执行一次\r\n保留 😀  ","acceptance":"  检查一次\r\n原文  "}],"memories":[]}), &json!({"event_id":"once"}), &[root], &snapshot, revision, true).unwrap();
        (app, workspace, aio, accepted["tasks"][0].clone())
    }

    #[test]
    fn saved_aio_runs_use_the_configuration_version_after_message_changes() {
        let (_app, _workspace, mut aio, task) = saved_task_fixture();
        let id = task["branch"].as_str().unwrap();
        let config = &task["configuration"];
        let user = json!({"role":"user","content":task["prompt"]});
        for (run, saved, revision) in [("original", true, 2), ("repair", false, 3)] {
            let request = json!({"prompt":task["prompt"],"promptAlreadySaved":saved,"executionRoot":task["workspace"]});
            aio.sessions
                .begin_run(id, run, config, revision, &request, &user)
                .unwrap();
            aio.sessions
                .finish_run(id, run, "completed", &json!({}))
                .unwrap();
        }
        let runs = aio.sessions.list_runs(id, 10).unwrap();
        assert_eq!(runs.len(), 2);
        for run in runs {
            assert_eq!(run["configuration_revision"], 1);
            assert_eq!(run["configuration"], *config);
        }
    }

    #[test]
    fn saved_aio_start_is_unique_after_reopen_and_same_text_repairs_are_new_inputs() {
        for state in ["completed", "cancelled", "failed", "interrupted"] {
            let (app, _workspace, mut aio, task) = saved_task_fixture();
            let id = task["branch"].as_str().unwrap();
            let config = &task["configuration"];
            let request = json!({"prompt":task["prompt"],"promptAlreadySaved":true,"executionRoot":task["workspace"]});
            let user = json!({"role":"user","content":task["prompt"]});
            aio.task_state(&json!({"taskId":task["id"],"state":"running","revision":1}))
                .unwrap();
            aio.sessions
                .begin_run(id, "first", config, 2, &request, &user)
                .unwrap();
            aio.sessions
                .finish_run(id, "first", state, &json!({"state":state}))
                .unwrap();
            let original = aio.sessions.export_transcript(id).unwrap();
            drop(aio);
            let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
            for run in ["first", "other"] {
                assert!(
                    aio.sessions
                        .begin_run(id, run, config, 3, &request, &user)
                        .is_err()
                );
                assert_eq!(aio.sessions.export_transcript(id).unwrap(), original);
            }
            if state == "completed" {
                let repair = json!({"prompt":task["prompt"],"executionRoot":task["workspace"]});
                aio.sessions
                    .begin_run(id, "repair", config, 3, &repair, &user)
                    .unwrap();
                aio.sessions
                    .finish_run(id, "repair", "completed", &json!({"ok":true}))
                    .unwrap();
                let export = aio.sessions.export_transcript(id).unwrap();
                assert_eq!(export["tasks"].as_array().unwrap().len(), 2);
                assert_eq!(export["messages"].as_array().unwrap().len(), 2);
                assert_eq!(export["messages"][0]["content"], task["prompt"]);
                assert_eq!(export["messages"][1]["content"], task["prompt"]);
                assert_ne!(
                    export["transcript_records"][0]["id"],
                    export["transcript_records"][1]["id"]
                );
            }
        }
    }

    #[test]
    fn saved_aio_start_requires_its_creation_message_and_current_task() {
        for change in [
            "same text",
            "later user",
            "message id",
            "event",
            "cancelled",
            "digest",
            "request",
        ] {
            let (_app, _workspace, mut aio, task) = saved_task_fixture();
            let id = task["branch"].as_str().unwrap();
            let mut user = json!({"role":"user","content":task["prompt"]});
            let mut request = json!({"prompt":task["prompt"],"promptAlreadySaved":true,"executionRoot":task["workspace"]});
            let store = &mut aio.sessions;
            match change {
                "same text" | "later user" => {
                    if change == "later user" {
                        user["content"] = json!("explicit repair");
                        request["prompt"] = user["content"].clone();
                    }
                    store
                        .append(id, "later", std::slice::from_ref(&user))
                        .unwrap();
                }
                "message id" => {
                    store
                        .db
                        .execute("UPDATE messages SET id='other' WHERE session_id=?", [id])
                        .unwrap();
                }
                "event" => {
                    store
                        .db
                        .execute("UPDATE aio_events SET payload='{}' WHERE branch=?", [id])
                        .unwrap();
                }
                "cancelled" => {
                    store
                        .db
                        .execute(
                            "UPDATE aio_tasks SET state='cancelled' WHERE branch=?",
                            [id],
                        )
                        .unwrap();
                }
                "digest" => {
                    store
                        .db
                        .execute(
                            "UPDATE messages SET digest='other' WHERE session_id=?",
                            [id],
                        )
                        .unwrap();
                }
                "request" => request["prompt"] = json!("different"),
                _ => unreachable!(),
            }
            let before = store.db.total_changes();
            let page = store.page(id, None, 1).unwrap();
            assert!(
                store
                    .begin_run(
                        id,
                        "unbound",
                        &task["configuration"],
                        page.revision,
                        &request,
                        &user
                    )
                    .is_err(),
                "{change}"
            );
            assert_eq!(store.db.total_changes(), before);
            assert!(store.list_runs(id, 10).unwrap().is_empty());
        }
    }

    #[test]
    fn saved_aio_queue_reserves_only_its_first_execution_and_keeps_the_flag() {
        let (app, _workspace, mut aio, task) = saved_task_fixture();
        let id = task["branch"].as_str().unwrap();
        let root = task["workspace"].as_str().unwrap();
        let config = &task["configuration"];
        let request =
            json!({"prompt":task["prompt"],"promptAlreadySaved":true,"executionRoot":root});
        let user = json!({"role":"user","content":task["prompt"]});
        for _ in 0..2 {
            assert_eq!(
                aio.sessions
                    .register_run(id, "owner", config, 2, root, &request)
                    .unwrap(),
                1
            );
        }
        drop(aio);
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        let store = &mut aio.sessions;
        let before = store.export_transcript(id).unwrap();
        assert!(
            store
                .register_run(id, "duplicate", config, 2, root, &request)
                .is_err()
        );
        assert!(
            store
                .register_deferred_run(id, "deferred", config, 2, root, &request)
                .is_err()
        );
        assert!(
            store
                .begin_run(id, "other", config, 2, &request, &user)
                .is_err()
        );
        let mut changed = request.clone();
        changed["promptAlreadySaved"] = json!(false);
        assert!(
            store
                .begin_run(id, "owner", config, 2, &changed, &user)
                .is_err()
        );
        assert_eq!(store.export_transcript(id).unwrap(), before);
        store
            .begin_run(id, "owner", config, 2, &request, &user)
            .unwrap();
        let after = store.export_transcript(id).unwrap();
        assert!(
            store
                .register_deferred_run(id, "late", config, 3, root, &request)
                .is_err()
        );
        assert!(
            store
                .register_run(id, "later", config, 3, root, &request)
                .is_err()
        );
        assert_eq!(store.export_transcript(id).unwrap(), after);
        assert_eq!(after["message_count"], 1);
        assert_eq!(after["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(after["tasks"][0]["state"], "running");
    }

    #[test]
    fn saved_aio_deferred_start_keeps_its_flag_and_original_checkpoint() {
        use crate::host::recovery::RecoveryRun;
        let (app, workspace, mut aio, task) = saved_task_fixture();
        let id = task["branch"].as_str().unwrap();
        let root = workspace.path();
        let config = &task["configuration"];
        let request =
            json!({"prompt":task["prompt"],"promptAlreadySaved":true,"executionRoot":root});
        let user = json!({"role":"user","content":task["prompt"]});
        let rev = aio
            .sessions
            .register_deferred_run(id, "owner", config, 2, root.to_str().unwrap(), &request)
            .unwrap();
        let (ready, _) =
            RecoveryRun::prepare_queued(app.path(), &mut aio.sessions, id, "owner", root, rev)
                .unwrap();
        let checkpoint = ready.checkpoint_id().to_owned();
        drop(ready);
        drop(aio);
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        let store = &mut aio.sessions;
        let before = store.export_transcript(id).unwrap();
        for invalid in [
            json!({"prompt":task["prompt"],"executionRoot":root}),
            json!({"prompt":task["prompt"],"promptAlreadySaved":false,"executionRoot":root}),
        ] {
            assert!(
                RecoveryRun::prepare_host(app.path(), store, id, "owner", root, &invalid).is_err()
            );
        }
        assert!(RecoveryRun::prepare_host(app.path(), store, id, "wrong", root, &request).is_err());
        assert_eq!(store.export_transcript(id).unwrap(), before);
        let active =
            RecoveryRun::prepare_host(app.path(), store, id, "owner", root, &request).unwrap();
        assert_eq!(active.checkpoint_id(), checkpoint);
        assert!(
            active
                .store
                .checkpoint_for_run(&active.owner, "wrong")
                .unwrap()
                .is_none()
        );
        let exact = active.request_with_checkpoint(&request).unwrap();
        assert_eq!(exact["promptAlreadySaved"], true);
        store
            .begin_run(id, "owner", config, 2, &exact, &user)
            .unwrap();
        active.bind(store).unwrap();
        let started = store.export_transcript(id).unwrap();
        assert_eq!(started["messages"], before["messages"]);
        assert_eq!(started["message_count"], 1);
        assert_eq!(started["tasks"].as_array().unwrap().len(), 1);
        let start: Value =
            serde_json::from_str(started["tasks"][0]["request"].as_str().unwrap()).unwrap();
        assert_eq!(start["_native_recovery_checkpoint"], checkpoint);
        assert_eq!(start["_native_started"], true);
        assert!(start.get("_native_recovery_deferred").is_none());
        assert!(RecoveryRun::prepare_host(app.path(), store, id, "other", root, &request).is_err());
        assert!(
            active
                .store
                .checkpoint_for_run(&active.owner, "other")
                .unwrap()
                .is_none()
        );
        assert_eq!(store.export_transcript(id).unwrap(), started);
    }

    #[test]
    fn saved_aio_cancel_before_root_preparation_creates_no_checkpoint() {
        let (app, workspace, mut aio, task) = saved_task_fixture();
        let id = task["branch"].as_str().unwrap();
        let root = workspace.path();
        let request =
            json!({"prompt":task["prompt"],"promptAlreadySaved":true,"executionRoot":root});
        let rev = aio
            .sessions
            .register_deferred_run(
                id,
                "owner",
                &task["configuration"],
                2,
                root.to_str().unwrap(),
                &request,
            )
            .unwrap();
        aio.task_state(&json!({"taskId":task["id"],"state":"cancelled","revision":1}))
            .unwrap();
        let store = &mut aio.sessions;
        let before = store.export_transcript(id).unwrap();
        assert!(
            crate::host::recovery::RecoveryRun::prepare_queued(
                app.path(),
                store,
                id,
                "owner",
                root,
                rev
            )
            .is_err()
        );
        let owner = crate::recovery::RecoveryOwner::new(&store.database_path, id).unwrap();
        let ledger = crate::recovery::RecoveryStore::open(app.path()).unwrap();
        assert!(
            ledger
                .checkpoint_for_run(&owner, "owner")
                .unwrap()
                .is_none()
        );
        assert_eq!(store.export_transcript(id).unwrap(), before);
    }

    #[test]
    fn assistant_task_reuses_exact_saved_prompt_and_binds_its_explicit_execution_root() {
        let app = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().to_str().unwrap().to_owned();
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        let snapshot = json!({"settings":{"mode":"aio"}});
        aio.enable(&snapshot).unwrap();
        let revision = aio.state().unwrap()["native_revision"].as_u64().unwrap();
        let original = "完整任务原文\r\n第二行😀";
        let accepted = aio.accept_decision(&json!({"speech":"","tasks":[{"workspace":root,"mode":"reverie","actor":"worker","prompt":original,"acceptance":"Preserve complete original bytes"}],"memories":[]}), &json!({"event_id":"saved-task"}), std::slice::from_ref(&root), &snapshot, revision, true).unwrap();
        let task = &accepted["tasks"][0];
        let branch = task["branch"].as_str().unwrap();
        let page = aio.sessions.page(branch, None, 10).unwrap();
        let request = json!({"prompt":original,"executionRoot":root,"promptAlreadySaved":true});
        let user = json!({"role":"user","content":original});
        aio.sessions
            .begin_run(
                branch,
                "native-run",
                &task["configuration"],
                page.revision,
                &request,
                &user,
            )
            .unwrap();
        let after = aio.sessions.page(branch, None, 10).unwrap();
        assert_eq!(after.total, 1);
        assert_eq!(after.messages[0]["content"], original);
        assert_eq!(after.revision, page.revision + 1);
        assert_eq!(
            aio.sessions
                .db
                .query_row(
                    "SELECT execution_root FROM task_runs WHERE id='native-run'",
                    [],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            root
        );
        assert!(
            aio.sessions
                .begin_run(
                    branch,
                    "different-prompt",
                    &task["configuration"],
                    after.revision,
                    &request,
                    &json!({"role":"user","content":"替换任务原文"})
                )
                .is_err()
        );
        let missing = aio
            .sessions
            .create(
                None,
                Map::from_iter([
                    ("task_id".into(), json!("missing-task")),
                    ("parent".into(), json!("aio-mainline")),
                ]),
            )
            .unwrap();
        assert!(
            aio.sessions
                .begin_run(
                    &missing.id,
                    "missing-evidence",
                    &snapshot,
                    missing.revision,
                    &request,
                    &user
                )
                .is_err()
        );
        assert!(
            aio.sessions
                .begin_run(
                    &missing.id,
                    "missing-root",
                    &snapshot,
                    missing.revision,
                    &json!({}),
                    &user
                )
                .is_err()
        );
        assert_eq!(aio.sessions.page(&missing.id, None, 10).unwrap().total, 0);
        aio.sessions
            .begin_run(
                &missing.id,
                "ordinary-assistant",
                &snapshot,
                missing.revision,
                &json!({"executionRoot":root}),
                &user,
            )
            .unwrap();
        assert_eq!(
            aio.sessions.page(&missing.id, None, 10).unwrap().messages[0]["content"],
            original
        );
        let mut store =
            SessionStore::open(&workspace.path().join("workspace-data"), workspace.path()).unwrap();
        let page = store.create(None, Map::new()).unwrap();
        assert!(
            store
                .begin_run(
                    &page.id,
                    "invalid-workspace-flag",
                    &snapshot,
                    page.revision,
                    &request,
                    &user
                )
                .is_err()
        );
        assert_eq!(store.page(&page.id, None, 10).unwrap().total, 0);
    }

    #[test]
    fn restart_paging_roles_events_and_deleted_sessions_keep_transcript_integrity() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
        let page = store.create(Some("中文😀"), Map::new()).unwrap();
        let messages: Vec<Value> = (0..73).map(|i| json!({"role":"assistant","content":format!("{i}\n正文😀\n"),"unknown":{"nested":true}})).collect();
        store.append(&page.id, "first", &messages).unwrap();
        store.append(&page.id, "first", &messages).unwrap();
        assert!(
            store
                .append(&page.id, "first", &[json!({"content":"conflict"})])
                .is_err()
        );
        let raw: String = store
            .db
            .query_row("SELECT payload FROM messages LIMIT 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&raw).unwrap()["role"],
            "Reverie"
        );
        drop(store);
        let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
        let tail = store.page(&page.id, None, 60).unwrap();
        assert_eq!(tail.total, 73);
        assert_eq!(tail.before, Some(13));
        assert_eq!(tail.messages, messages[13..]);
        assert_eq!(
            store.page(&page.id, tail.before, 60).unwrap().messages,
            messages[..13]
        );
        let backup = Connection::open(
            dir.path()
                .join("backups/conversations.before-rust-3.0.sqlite3"),
        )
        .unwrap();
        assert_eq!(
            backup
                .query_row("SELECT count(*) FROM messages", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            73
        );
        store.delete(&page.id).unwrap();
        assert!(store.append(&page.id, "stale", &messages).is_err());
        assert!(store.page(&page.id, None, 60).is_err());
    }

    #[test]
    fn metadata_conflicts_and_other_conversations_do_not_rewrite_message_bytes_or_selection() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
        let first = store.create(None, Map::new()).unwrap();
        let second = store.create(None, Map::new()).unwrap();
        store
            .append(
                &first.id,
                "append",
                &[json!({"role":"user","content":"A\r\nB\n😀"})],
            )
            .unwrap();
        let before: String = store
            .db
            .query_row(
                "SELECT payload FROM messages WHERE session_id=?",
                [&first.id],
                |row| row.get(0),
            )
            .unwrap();
        let mut other = SessionStore::open(dir.path(), dir.path()).unwrap();
        let revision = store.page(&first.id, None, 1).unwrap().revision;
        store
            .update_metadata(
                &first.id,
                Map::from_iter([(
                    "runtime_config".into(),
                    json!({"mode":"writer","private_extension":[1,2,3]}),
                )]),
                revision,
            )
            .unwrap();
        assert!(
            other
                .update_metadata(&first.id, Map::new(), revision)
                .is_err()
        );
        assert_eq!(store.list().unwrap()["current_session_id"], second.id);
        let after: String = store
            .db
            .query_row(
                "SELECT payload FROM messages WHERE session_id=?",
                [&first.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(before, after);
        assert_eq!(
            store
                .page(&second.id, None, 1)
                .unwrap()
                .metadata
                .get("runtime_config"),
            None
        );
    }
}
