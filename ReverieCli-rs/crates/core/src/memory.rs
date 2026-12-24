//! Typed, project-local long-term records. This store never reads AiO or session transcripts.
use crate::Result;
use chrono::Utc;
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[path = "memory/assembler.rs"]
mod assembler;
#[path = "memory/events.rs"]
mod events;
#[path = "memory/evolution.rs"]
mod evolution;
#[path = "memory/facade.rs"]
mod facade;
#[path = "memory/history.rs"]
mod history;
#[path = "memory/legacy.rs"]
mod legacy;
#[path = "memory/models.rs"]
mod models;
#[path = "memory/retrieval.rs"]
mod retrieval;
#[path = "memory/safety.rs"]
mod safety;
#[path = "memory/tools.rs"]
mod tools;
pub use assembler::{AssembledContext, AssemblyInput};
pub use events::EventProjector;
pub use evolution::{LearningProposal, UserConfirmationEvidence};
pub use facade::MemoryOs;
pub use history::{HistoryRecordIdentity, HistorySnapshot, MemoryIndexer};
pub use legacy::{LegacyDiagnostic, LegacyImportPlan};
pub use models::{
    MEMORY_TYPES, MemoryContextPackage, MemoryEvent, MemoryEventLink, MemoryFilter, MemoryItem,
    MemorySearchHit, Remembered,
};
pub use tools::{canonical_tool, tool_definitions, tool_is_read_only};
#[cfg(test)]
#[path = "memory/tests.rs"]
mod tests;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MemoryLegacyManagementSnapshot {
    pub diagnostic: LegacyDiagnostic,
    pub records: Vec<MemoryItem>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MemoryManagementSnapshot {
    /// Revision and native rows are read from one SQLite read transaction.
    pub native_revision: u64,
    pub native_items: Vec<MemoryItem>,
    pub linked_events: std::collections::BTreeMap<String, MemoryEvent>,
    /// Durable links retained for hard-deleted records, also read in that transaction.
    pub retained_event_links: Vec<MemoryEventLink>,
    /// External legacy sources are read independently and are not atomic with native_revision.
    pub legacy: MemoryLegacyManagementSnapshot,
    /// Existing persisted safety redaction is retained; this is distinct from model projection.
    pub native_model_projection_applied: bool,
    pub native_payloads_returned_as_stored: bool,
}

#[derive(Clone, Debug)]
pub struct MemoryManagementActor {
    actor: String,
    source: String,
}

impl MemoryManagementActor {
    /// Constructed by a trusted Host boundary, not deserialized from model arguments.
    pub fn from_trusted_host(actor: impl Into<String>, source: impl Into<String>) -> Result<Self> {
        let actor = actor.into();
        let source = source.into();
        if actor.trim().is_empty() || source.trim().is_empty() {
            return Err(
                "Memory management actor and source must be provided by the trusted Host.".into(),
            );
        }
        Ok(Self { actor, source })
    }
}

#[derive(Clone, Debug)]
pub struct MemoryCorrectionRequest {
    pub memory_id: String,
    pub content: String,
    pub tags: Vec<String>,
    pub expected_native_revision: u64,
}

#[derive(Clone, Debug)]
pub struct MemoryDeletionRequest {
    pub memory_id: String,
    pub hard: bool,
    pub expected_native_revision: u64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MemoryManagementMutation<T> {
    pub native_revision: u64,
    pub value: T,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRevisionConflict {
    pub expected_native_revision: u64,
    pub actual_native_revision: u64,
}

impl std::fmt::Display for MemoryRevisionConflict {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Memory management revision conflict: expected {}, current {}.",
            self.expected_native_revision, self.actual_native_revision
        )
    }
}

impl std::error::Error for MemoryRevisionConflict {}

const SCHEMA_VERSION: u64 = 1;

#[derive(Clone)]
pub struct MemoryStore {
    pub database_path: PathBuf,
    pub project_root: PathBuf,
    pub workspace_id: String,
    pub(super) data_dir: PathBuf,
    pub(super) event_projector: Option<EventProjector>,
}

impl std::fmt::Debug for MemoryStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MemoryStore")
            .field("database_path", &self.database_path)
            .field("project_root", &self.project_root)
            .field("workspace_id", &self.workspace_id)
            .field(
                "event_projector_configured",
                &self.event_projector.is_some(),
            )
            .finish_non_exhaustive()
    }
}

pub(super) fn check(cancelled: &impl Fn() -> bool) -> Result<()> {
    if cancelled() {
        Err("Project memory operation cancelled before commit.".into())
    } else {
        Ok(())
    }
}

pub(super) fn identity(project: &Path) -> String {
    let normalized = project
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    hex(&Sha1::digest(normalized.as_bytes())[..8])
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// Retry only read-only setup and BEGIN, never a mutation callback or a commit.
fn retry_busy<T>(
    cancelled: &impl Fn() -> bool,
    mut attempt: impl FnMut() -> Result<T>,
) -> Result<T> {
    let started = Instant::now();
    loop {
        match attempt() {
            Err(error)
                if matches!(
                    error
                        .downcast_ref::<rusqlite::Error>()
                        .and_then(rusqlite::Error::sqlite_error_code),
                    Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
                ) && started.elapsed() < Duration::from_secs(30) =>
            {
                check(cancelled)?;
                thread::sleep(Duration::from_millis(10));
                check(cancelled)?;
            }
            result => return result,
        }
    }
}

fn close_interval(item: &mut MemoryItem) -> Result<()> {
    if item.valid_to.is_empty() || models::time(&item.valid_to)? > models::time(&item.updated_at)? {
        item.valid_to = item.updated_at.clone();
    }
    Ok(())
}

fn canonical_project(path: &Path) -> Result<PathBuf> {
    let path = path.canonicalize()?;
    if !path.is_dir() {
        return Err("Memory project root must be a directory.".into());
    }
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(tail) = text.strip_prefix("\\\\?\\UNC\\") {
            return Ok(PathBuf::from(format!("\\\\{tail}")));
        }
        if let Some(tail) = text.strip_prefix("\\\\?\\") {
            return Ok(PathBuf::from(tail));
        }
    }
    Ok(path)
}

impl MemoryStore {
    pub fn open(project_data_dir: &Path, project_root: &Path) -> Result<Self> {
        Self::open_with_cancel(project_data_dir, project_root, &|| false)
    }

    pub fn open_with_cancel(
        project_data_dir: &Path,
        project_root: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self> {
        Self::open_inner(project_data_dir, project_root, true, cancelled)?
            .ok_or_else(|| "Project memory initialization did not produce a store.".into())
    }

    pub fn open_existing(project_data_dir: &Path, project_root: &Path) -> Result<Option<Self>> {
        Self::open_existing_with_cancel(project_data_dir, project_root, &|| false)
    }

    pub fn open_existing_with_cancel(
        project_data_dir: &Path,
        project_root: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Self>> {
        Self::open_inner(project_data_dir, project_root, false, cancelled)
    }

    fn open_inner(
        project_data_dir: &Path,
        project_root: &Path,
        create: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Self>> {
        check(cancelled)?;
        let project_root = canonical_project(project_root)?;
        if create {
            fs::create_dir_all(project_data_dir.join("memory"))?;
        } else if !project_data_dir
            .join("memory/rust-3.0.sqlite3")
            .try_exists()?
        {
            return Ok(None);
        }
        let data_dir = project_data_dir.canonicalize()?;
        let memory_dir = data_dir.join("memory").canonicalize()?;
        let lock = fs::OpenOptions::new()
            .create(create)
            .truncate(false)
            .read(true)
            .write(true)
            .open(memory_dir.join(".rust-3.0.lock"))?;
        loop {
            check(cancelled)?;
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
                Err(fs::TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        check(cancelled)?;
        let store = Self {
            database_path: memory_dir.join("rust-3.0.sqlite3"),
            workspace_id: identity(&project_root),
            project_root,
            data_dir,
            event_projector: None,
        };
        if store.database_path.try_exists()? {
            // Inspect before opening for writes. Unknown, future and corrupt stores are preserved.
            retry_busy(cancelled, || {
                let connection = store.connect_readonly()?;
                let integrity: String =
                    connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
                if integrity != "ok" {
                    return Err("Project memory integrity check failed; original preserved.".into());
                }
                store.verify(&connection)
            })?;
        } else if create {
            // A crash before publication must never leave an empty database at the live path.
            let staged =
                memory_dir.join(format!(".rust-3.0-init-{}.sqlite3", uuid::Uuid::new_v4()));
            struct StagedCleanup(PathBuf);
            impl Drop for StagedCleanup {
                fn drop(&mut self) {
                    let _ = fs::remove_file(&self.0);
                    for suffix in ["-wal", "-shm"] {
                        let mut sidecar = self.0.as_os_str().to_os_string();
                        sidecar.push(suffix);
                        let _ = fs::remove_file(PathBuf::from(sidecar));
                    }
                }
            }
            fs::File::create_new(&staged)?;
            // Declared before `connection` so SQLite closes the handle before drop cleanup on Windows.
            let _cleanup = StagedCleanup(staged.clone());
            let mut connection = Connection::open_with_flags(
                &staged,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?;
            connection.execute_batch("PRAGMA synchronous=FULL;")?;
            let transaction =
                connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            transaction.execute_batch(include_str!("memory/schema.sql"))?;
            for (key, value) in [
                ("schema_version", SCHEMA_VERSION.to_string()),
                ("revision", "0".into()),
                ("workspace_id", store.workspace_id.clone()),
                (
                    "project_root",
                    store.project_root.to_string_lossy().into_owned(),
                ),
            ] {
                transaction.execute(
                    "INSERT INTO memory_meta(key,value) VALUES(?1,?2)",
                    params![key, value],
                )?;
            }
            check(cancelled)?;
            transaction.commit()?;
            // Enable WAL after the schema is durable in the main file, not in a sidecar.
            connection.execute_batch("PRAGMA journal_mode=WAL;")?;
            store.verify(&connection)?;
            connection.close().map_err(|(_, error)| error)?;
            check(cancelled)?;
            // Atomic create-if-absent; never overwrite a store that appeared concurrently.
            fs::hard_link(&staged, &store.database_path)?;
            fs::remove_file(staged)?;
        } else {
            return Ok(None);
        }
        Ok(Some(store))
    }

    fn connect_readonly(&self) -> Result<Connection> {
        let connection =
            Connection::open_with_flags(&self.database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        Ok(connection)
    }

    fn connect(&self) -> Result<Connection> {
        let connection =
            Connection::open_with_flags(&self.database_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        connection.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
        self.verify(&connection)?;
        Ok(connection)
    }

    fn verify(&self, connection: &Connection) -> Result<()> {
        let schema: String = connection.query_row(
            "SELECT value FROM memory_meta WHERE key='schema_version'",
            [],
            |row| row.get(0),
        )?;
        if schema.parse::<u64>()? != SCHEMA_VERSION {
            return Err("Unsupported project memory schema; original preserved.".into());
        }
        let owner: String = connection.query_row(
            "SELECT value FROM memory_meta WHERE key='workspace_id'",
            [],
            |row| row.get(0),
        )?;
        let root: String = connection.query_row(
            "SELECT value FROM memory_meta WHERE key='project_root'",
            [],
            |row| row.get(0),
        )?;
        if owner != self.workspace_id || identity(Path::new(&root)) != self.workspace_id {
            return Err(
                "Project memory belongs to a different project; original preserved.".into(),
            );
        }
        revision(connection)?;
        Ok(())
    }

    pub fn revision(&self) -> Result<u64> {
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        revision(&connection)
    }

    fn write<T>(
        &self,
        cancelled: &impl Fn() -> bool,
        operation: impl FnOnce(&Transaction<'_>, u64) -> Result<(T, bool)>,
    ) -> Result<T> {
        self.write_with_revision_guard(None, cancelled, operation)
            .map(|(result, _)| result)
    }

    fn write_with_revision_guard<T>(
        &self,
        expected_revision: Option<u64>,
        cancelled: &impl Fn() -> bool,
        operation: impl FnOnce(&Transaction<'_>, u64) -> Result<(T, bool)>,
    ) -> Result<(T, u64)> {
        check(cancelled)?;
        let connection = retry_busy(cancelled, || self.connect())?;
        let transaction = retry_busy(cancelled, || {
            check(cancelled)?;
            Ok(Transaction::new_unchecked(
                &connection,
                TransactionBehavior::Immediate,
            )?)
        })?;
        let current = revision(&transaction)?;
        if let Some(expected) = expected_revision
            && expected != current
        {
            return Err(Box::new(MemoryRevisionConflict {
                expected_native_revision: expected,
                actual_native_revision: current,
            }));
        }
        let next = current.checked_add(1).ok_or("Memory revision overflow.")?;
        let (result, changed) = operation(&transaction, next)?;
        check(cancelled)?;
        if changed {
            transaction.execute(
                "UPDATE memory_meta SET value=?1 WHERE key='revision'",
                [next.to_string()],
            )?;
        }
        let committed_revision = if changed { next } else { current };
        transaction.commit()?;
        Ok((result, committed_revision))
    }

    fn prepare(&self, mut item: MemoryItem) -> Result<MemoryItem> {
        item.memory_type = models::memory_type(&item.memory_type)?;
        if let Some(owner) = item.metadata.get("workspace_id").and_then(Value::as_str)
            && owner != self.workspace_id
        {
            return Err("Memory record belongs to a different project.".into());
        }
        item.metadata
            .insert("workspace_id".into(), json!(self.workspace_id));
        if item.scope == "session"
            && item
                .metadata
                .get("session_id")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
        {
            return Err("Session memory requires an explicit session identity.".into());
        }
        // Redact every free-text payload field, including evidence, rather than content alone.
        let mut value = serde_json::to_value(item)?;
        safety::redact_value(&mut value)?;
        let mut item: MemoryItem = serde_json::from_value(value)?;
        item.content = item.content.trim().into();
        item.extra.remove("fingerprint");
        item.validate()?;
        Ok(item)
    }

    pub fn upsert(&self, item: MemoryItem, cancelled: &impl Fn() -> bool) -> Result<MemoryItem> {
        self.upsert_event(item, None, cancelled)
    }

    fn upsert_event(
        &self,
        item: MemoryItem,
        event: Option<&MemoryEvent>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryItem> {
        let mut item = self.prepare(item)?;
        self.require_local_for_legacy(&item.id, cancelled)?;
        if item.status != "active" || !item.supersedes.is_empty() {
            return Err("Use correction/supersede/delete for memory lifecycle changes.".into());
        }
        self.write(cancelled, |transaction, next| {
            if tombstoned(transaction,&item.id)? { return Err("Memory id was hard deleted and cannot be reused.".into()); }
            if let Some(existing) = get_record(transaction, &item.id)?
                && (existing.status != "active" || existing.content != item.content || existing.provenance != item.provenance || existing.source != item.source) {
                    return Err("Memory id already exists; use correction to preserve history.".into());
            }
            let explicit = event.is_some_and(|e| e.event_type == "memory_remembered")
                && item.provenance == "explicit_statement";
            // A newer observation from another source must not hide this source's own record.
            let existing: Option<String> = transaction.query_row(
                "SELECT payload FROM memories WHERE fingerprint=?1 AND status='active'
                 AND (NOT ?2 OR (json_extract(payload,'$.source')=?3 AND json_extract(payload,'$.provenance')=?4))
                 ORDER BY updated_at DESC,id ASC LIMIT 1",
                params![item.fingerprint(), explicit, item.source, item.provenance], |row| row.get(0)).optional()?;
            item.updated_at = models::now();
            if let Some(existing) = existing {
                let existing = decode(&existing)?;
                self.verify_item(&existing)?;
                // An immediate remember must not reschedule or reopen an existing interval.
                let merge = existing.provenance == item.provenance
                    && existing.source == item.source
                    && (!explicit || existing.is_open_at(&item.updated_at)?);
                if merge && explicit && existing.can_reconfirm(&item) {
                    // Keep the existing record and add just this observation. Date the
                    // link, not the immutable event, so an as_of read can omit it.
                    let mut retained = existing;
                    retained.updated_at = item.updated_at;
                    let mut link = item.evidence.pop().ok_or("Confirmation has no evidence.")?;
                    link["reconfirmed_at"] = json!(retained.updated_at);
                    retained.evidence.push(link);
                    retained.source_event_ids.extend(item.source_event_ids);
                    item = retained;
                } else if merge {
                    // Preserve the established merge policy for ordinary upserts.
                    item.id = existing.id;
                    item.created_at = existing.created_at;
                    item.version = existing.version;
                    item.confidence = item.confidence.max(existing.confidence);
                    for evidence in existing.evidence { if !item.evidence.contains(&evidence) { item.evidence.push(evidence); } }
                    for id in existing.source_event_ids { if !item.source_event_ids.contains(&id) { item.source_event_ids.push(id); } }
                    for tag in existing.tags { if !item.tags.contains(&tag) { item.tags.push(tag); } }
                }
            }
            if let Some(event) = event { events::insert_event(transaction, event)?; }
            put(transaction, &item, next, "upsert")?;
            Ok((item, true))
        })
    }

    pub fn get(&self, id: &str, include_deleted: bool) -> Result<Option<MemoryItem>> {
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        if tombstoned(&connection, id)? {
            return Ok(None);
        }
        let mut item = get_record(&connection, id)?;
        if let Some(item) = item.as_ref() {
            self.verify_item(item)?;
        }
        if item.is_none() {
            let legacy = self.inspect_legacy(&|| false)?;
            if legacy.ownership == "verified" && legacy.issues.is_empty() {
                item = legacy
                    .records
                    .into_iter()
                    .find(|item| item.id == id)
                    .map(|item| self.prepare(item))
                    .transpose()?;
            }
        }
        match item {
            Some(item)
                if include_deleted || MemoryFilter::default().includes(&item, &Utc::now())? =>
            {
                Ok(Some(item))
            }
            _ => Ok(None),
        }
    }

    pub fn load_items(
        &self,
        filter: &MemoryFilter,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<MemoryItem>> {
        Ok(self.snapshot(filter, cancelled)?.1)
    }

    /// Returns stored native records and their stored source events without model projection.
    /// Existing safety redaction was applied before native persistence; this view does not
    /// reverse it. Legacy files are inspected separately and are not transactionally bound
    /// to the native revision.
    pub fn management_snapshot(
        &self,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryManagementSnapshot> {
        check(cancelled)?;
        let mut legacy_diagnostic = self.inspect_legacy(cancelled)?;
        let legacy_records = std::mem::take(&mut legacy_diagnostic.records);
        check(cancelled)?;

        let mut connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let transaction = connection.transaction()?;
        let native_revision = revision(&transaction)?;
        let native_items = {
            let mut statement = transaction
                .prepare("SELECT payload FROM memories ORDER BY updated_at DESC,id ASC")?;
            let mut rows = statement.query([])?;
            let mut items = Vec::new();
            while let Some(row) = rows.next()? {
                check(cancelled)?;
                let item = decode(&row.get::<_, String>(0)?)?;
                self.verify_item(&item)?;
                items.push(item);
            }
            items
        };
        let (retained_event_links, linked_events) =
            events::management_links(&transaction, &native_items, &self.workspace_id, cancelled)?;
        check(cancelled)?;
        transaction.commit()?;

        Ok(MemoryManagementSnapshot {
            native_revision,
            native_items,
            linked_events,
            retained_event_links,
            legacy: MemoryLegacyManagementSnapshot {
                diagnostic: legacy_diagnostic,
                records: legacy_records,
            },
            native_model_projection_applied: false,
            native_payloads_returned_as_stored: true,
        })
    }

    fn snapshot(
        &self,
        filter: &MemoryFilter,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(u64, Vec<MemoryItem>, LegacyDiagnostic)> {
        check(cancelled)?;
        filter.validate()?;
        let legacy = self.inspect_legacy(cancelled)?;
        let mut effective = std::collections::BTreeMap::new();
        if legacy.ownership == "verified" && legacy.issues.is_empty() {
            for item in &legacy.records {
                effective.insert(item.id.clone(), self.prepare(item.clone())?);
            }
        }
        let mut connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let transaction = connection.transaction()?;
        let revision = revision(&transaction)?;
        let at = if filter.as_of.is_empty() {
            Utc::now()
        } else {
            models::time(&filter.as_of)?
        };
        let mut statement =
            transaction.prepare("SELECT payload FROM memories ORDER BY updated_at DESC,id ASC")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            check(cancelled)?;
            let mut item = decode(&row.get::<_, String>(0)?)?;
            self.verify_item(&item)?;
            if !filter.as_of.is_empty() && !filter.include_deleted {
                item.retain_confirmations_at(&at);
            }
            // Include lifecycle rows before filtering so Rust tombstones suppress old readonly copies.
            effective.insert(item.id.clone(), item);
        }
        let mut items = Vec::new();
        for item in effective.into_values() {
            if !tombstoned(&transaction, &item.id)? && filter.includes(&item, &at)? {
                items.push(item);
            }
        }
        items.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then(left.id.cmp(&right.id))
        });
        if let Some(limit) = filter.limit {
            items.truncate(limit);
        }
        check(cancelled)?;
        Ok((revision, items, legacy))
    }

    fn require_local_for_legacy(&self, id: &str, cancelled: &impl Fn() -> bool) -> Result<()> {
        let missing = retry_busy(cancelled, || {
            let connection = self.connect_readonly()?;
            self.verify(&connection)?;
            Ok(get_record(&connection, id)?.is_none())
        })?;
        if missing
            && self
                .inspect_legacy(cancelled)?
                .records
                .iter()
                .any(|item| item.id == id)
        {
            return Err("Legacy memory is read-only; explicitly import verified records with a consistent backup before modifying them.".into());
        }
        Ok(())
    }

    fn verify_item(&self, item: &MemoryItem) -> Result<()> {
        if item.metadata.get("workspace_id").and_then(Value::as_str)
            != Some(self.workspace_id.as_str())
        {
            return Err(
                "Project memory contains a record with a conflicting or missing owner.".into(),
            );
        }
        Ok(())
    }

    pub fn correct(
        &self,
        id: &str,
        content: &str,
        tags: &[String],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<MemoryItem>> {
        self.correct_event(id, content, tags, None, cancelled)
    }

    pub fn correct_managed(
        &self,
        request: &MemoryCorrectionRequest,
        actor: &MemoryManagementActor,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryManagementMutation<Option<MemoryItem>>> {
        let event = MemoryEvent::new(
            "memory_corrected",
            json!({
                "memory_id": request.memory_id,
                "content": request.content,
                "source": actor.source,
            }),
            &actor.actor,
            "",
            &self.workspace_id,
        );
        let event = events::redact_event(event, &self.workspace_id)?;
        let (value, native_revision) = self.correct_event_with_revision(
            &request.memory_id,
            &request.content,
            &request.tags,
            Some(&event),
            Some(request.expected_native_revision),
            cancelled,
        )?;
        Ok(MemoryManagementMutation {
            native_revision,
            value,
        })
    }

    fn correct_event(
        &self,
        id: &str,
        content: &str,
        tags: &[String],
        event: Option<&MemoryEvent>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<MemoryItem>> {
        self.correct_event_with_revision(id, content, tags, event, None, cancelled)
            .map(|(value, _)| value)
    }

    fn correct_event_with_revision(
        &self,
        id: &str,
        content: &str,
        tags: &[String],
        event: Option<&MemoryEvent>,
        expected_revision: Option<u64>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(Option<MemoryItem>, u64)> {
        if content.trim().is_empty() {
            return Err("Correction content is required.".into());
        }
        self.require_local_for_legacy(id, cancelled)?;
        self.write_with_revision_guard(expected_revision, cancelled, |transaction, next| {
            let Some(mut old) = get_record(transaction, id)? else {
                return Ok((None, false));
            };
            self.verify_item(&old)?;
            if old.status != "active" {
                return Ok((None, false));
            }
            let mut replacement = old.clone();
            replacement.id = format!("mem_{}", uuid::Uuid::new_v4().simple());
            replacement.content = content.into();
            replacement.provenance = "explicit_correction".into();
            replacement.version = old
                .version
                .checked_add(1)
                .ok_or("Memory version overflow.")?;
            replacement.created_at = models::now();
            replacement.updated_at = replacement.created_at.clone();
            replacement.valid_from = replacement.created_at.clone();
            replacement.valid_to.clear();
            replacement.supersedes.push(old.id.clone());
            replacement.metadata.insert("corrected".into(), json!(true));
            if let Some(event) = event {
                replacement.source_event_ids.push(event.id.clone());
                replacement.evidence.push(json!({"event_id":event.id,"event_type":event.event_type,"timestamp":event.timestamp}));
                events::insert_event(transaction, event)?;
            }
            replacement.confidence = replacement.confidence.max(0.9);
            for tag in tags.iter().chain(std::iter::once(&"corrected".to_string())) {
                if !replacement.tags.contains(tag) {
                    replacement.tags.push(tag.clone());
                }
            }
            replacement = self.prepare(replacement)?;
            old.status = "superseded".into();
            old.superseded_by = replacement.id.clone();
            old.updated_at = replacement.created_at.clone();
            close_interval(&mut old)?;
            put(transaction, &old, next, "correct_old")?;
            check(cancelled)?;
            put(transaction, &replacement, next, "correct_new")?;
            Ok((Some(replacement), true))
        })
    }

    pub fn supersede(
        &self,
        ids: &[String],
        replacement: MemoryItem,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryItem> {
        self.supersede_event(ids, replacement, None, cancelled)
    }

    fn supersede_event(
        &self,
        ids: &[String],
        replacement: MemoryItem,
        event: Option<&MemoryEvent>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryItem> {
        if ids.is_empty() {
            return self.upsert_event(replacement, event, cancelled);
        }
        for id in ids {
            self.require_local_for_legacy(id, cancelled)?;
        }
        let mut replacement = self.prepare(replacement)?;
        self.write(cancelled, |transaction, next| {
            if get_record(transaction, &replacement.id)?.is_some()
                || tombstoned(transaction, &replacement.id)?
            {
                return Err("Replacement memory id already exists or was deleted.".into());
            }
            let mut old_items = Vec::new();
            for id in ids {
                check(cancelled)?;
                let old =
                    get_record(transaction, id)?.ok_or("Superseded memory id does not exist.")?;
                self.verify_item(&old)?;
                if old.status != "active"
                    || old.scope != replacement.scope
                    || (old.scope == "session"
                        && old.metadata["session_id"] != replacement.metadata["session_id"])
                {
                    return Err(
                        "Only active records in the same memory scope/session may be superseded."
                            .into(),
                    );
                }
                replacement.version = replacement.version.max(old.version);
                if !replacement.supersedes.contains(&old.id) {
                    replacement.supersedes.push(old.id.clone());
                }
                old_items.push(old);
            }
            replacement.version = replacement
                .version
                .checked_add(1)
                .ok_or("Memory version overflow.")?;
            replacement.updated_at = models::now();
            replacement.valid_from = replacement.updated_at.clone();
            if let Some(event) = event {
                events::insert_event(transaction, event)?;
            }
            for mut old in old_items {
                old.status = "superseded".into();
                old.superseded_by = replacement.id.clone();
                old.updated_at = replacement.updated_at.clone();
                close_interval(&mut old)?;
                put(transaction, &old, next, "supersede_old")?;
            }
            put(transaction, &replacement, next, "supersede_new")?;
            Ok((replacement, true))
        })
    }

    pub fn delete(&self, id: &str, hard: bool, cancelled: &impl Fn() -> bool) -> Result<bool> {
        self.delete_event(id, hard, None, cancelled)
    }

    pub fn delete_managed(
        &self,
        request: &MemoryDeletionRequest,
        actor: &MemoryManagementActor,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryManagementMutation<bool>> {
        let event = MemoryEvent::new(
            "memory_deleted",
            json!({
                "memory_id": request.memory_id,
                "hard": request.hard,
                "source": actor.source,
            }),
            &actor.actor,
            "",
            &self.workspace_id,
        );
        let (value, native_revision) = self.delete_event_with_revision(
            &request.memory_id,
            request.hard,
            Some(&event),
            Some(request.expected_native_revision),
            true,
            cancelled,
        )?;
        Ok(MemoryManagementMutation {
            native_revision,
            value,
        })
    }

    fn delete_event(
        &self,
        id: &str,
        hard: bool,
        event: Option<&MemoryEvent>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<bool> {
        self.delete_event_with_revision(id, hard, event, None, false, cancelled)
            .map(|(value, _)| value)
    }

    fn delete_event_with_revision(
        &self,
        id: &str,
        hard: bool,
        event: Option<&MemoryEvent>,
        expected_revision: Option<u64>,
        link_event_to_memory: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(bool, u64)> {
        self.require_local_for_legacy(id, cancelled)?;
        self.write_with_revision_guard(expected_revision, cancelled, |transaction, next| {
            let Some(mut item) = get_record(transaction, id)? else { return Ok((false, false)); };
            self.verify_item(&item)?;
            if !hard && item.status == "deleted" {
                return Ok((true, false));
            }
            if let Some(event) = event {
                events::insert_event(transaction, event)?;
                if link_event_to_memory && !item.source_event_ids.contains(&event.id) {
                    item.source_event_ids.push(event.id.clone());
                }
            }
            if hard {
                events::retain_source_links(transaction,&item)?;
                transaction.execute_batch("CREATE TABLE IF NOT EXISTS memory_tombstones(id TEXT PRIMARY KEY,deleted_at TEXT NOT NULL)")?;
                transaction.execute("INSERT INTO memory_tombstones(id,deleted_at) VALUES(?1,?2) ON CONFLICT(id) DO NOTHING",params![id,models::now()])?;
                transaction.execute("DELETE FROM memory_fts WHERE id=?1",[id])?;
                transaction.execute("DELETE FROM memory_history WHERE id=?1",[id])?;
                transaction.execute("DELETE FROM memories WHERE id=?1",[id])?;
                return Ok((true,true));
            }
            item.status = "deleted".into();
            item.updated_at = models::now();
            close_interval(&mut item)?;
            put(transaction, &item, next, "delete")?;
            Ok((true, true))
        })
    }

    pub fn history(&self, id: &str) -> Result<Vec<Value>> {
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let mut statement = connection.prepare(
            "SELECT revision,operation,payload FROM memory_history WHERE id=?1 ORDER BY sequence",
        )?;
        let rows = statement.query_map([id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (revision, operation, payload) = row?;
            Ok(json!({"revision":revision,"operation":operation,"memory":decode(&payload)?}))
        })
        .collect()
    }

    pub fn status(&self) -> Result<Value> {
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let mut statement = connection
            .prepare("SELECT status,COUNT(*) FROM memories GROUP BY status ORDER BY status")?;
        let counts = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, json!(row.get::<_, i64>(1)?)))
            })?
            .collect::<std::result::Result<serde_json::Map<_, _>, _>>();
        let counts = counts?;
        Ok(
            json!({"database_path":self.database_path,"schema_version":SCHEMA_VERSION,"revision":revision(&connection)?,"fts5":true,"counts":counts,"immediate_search":true,"workspace_id":self.workspace_id,"project_root":self.project_root,"project_isolated":true,"cross_session":true,"legacy":self.inspect_legacy(&|| false)?,"events":self.event_status()?,"hard_delete":{"erases_owned_record_and_history":true,"preserves_legacy_sources_and_backups":true,"preserves_source_events":true,"secure_erase":false}}),
        )
    }
}

pub(super) fn revision(connection: &Connection) -> Result<u64> {
    let value: String = connection.query_row(
        "SELECT value FROM memory_meta WHERE key='revision'",
        [],
        |row| row.get(0),
    )?;
    Ok(value.parse()?)
}

pub(super) fn decode(payload: &str) -> Result<MemoryItem> {
    let item: MemoryItem = serde_json::from_str(payload)
        .map_err(|_| "Memory payload is invalid; original preserved.")?;
    item.validate()?;
    Ok(item)
}

pub(super) fn put(
    connection: &Connection,
    item: &MemoryItem,
    revision: u64,
    operation: &str,
) -> Result<()> {
    let payload = serde_json::to_string(item)?;
    connection.execute("INSERT INTO memories(id,fingerprint,scope,memory_type,status,content,tags,confidence,updated_at,payload) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(id) DO UPDATE SET fingerprint=excluded.fingerprint,scope=excluded.scope,memory_type=excluded.memory_type,status=excluded.status,content=excluded.content,tags=excluded.tags,confidence=excluded.confidence,updated_at=excluded.updated_at,payload=excluded.payload",
        params![item.id,item.fingerprint(),item.scope,item.memory_type,item.status,item.content,serde_json::to_string(&item.tags)?,item.confidence,item.updated_at,payload])?;
    connection.execute("DELETE FROM memory_fts WHERE id=?1", [&item.id])?;
    if item.status == "active" {
        let search = retrieval::search_text(item);
        connection.execute(
            "INSERT INTO memory_fts(id,search_text) VALUES(?1,?2)",
            params![item.id, search],
        )?;
    }
    connection.execute(
        "INSERT INTO memory_history(revision,id,operation,payload) VALUES(?1,?2,?3,?4)",
        params![i64::try_from(revision)?, item.id, operation, payload],
    )?;
    Ok(())
}

pub(super) fn get_record(connection: &Connection, id: &str) -> Result<Option<MemoryItem>> {
    let payload: Option<String> = connection
        .query_row("SELECT payload FROM memories WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    payload.as_deref().map(decode).transpose()
}

pub(super) fn tombstoned(connection: &Connection, id: &str) -> Result<bool> {
    let exists: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_tombstones')",[],|row|row.get(0))?;
    if !exists {
        return Ok(false);
    }
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM memory_tombstones WHERE id=?1)",
        [id],
        |row| row.get(0),
    )?)
}
