use super::*;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistorySnapshot {
    pub session_id: String,
    pub workspace_id: String,
    pub revision: u64,
    pub updated_at: String,
    pub messages: Vec<Value>,
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub record_identities: Vec<HistoryRecordIdentity>,
}

/// Bound by the host to original, verified SessionStore rows before model projection.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryRecordIdentity {
    pub record_id: String,
    pub sequence: i64,
    pub digest: String,
}

pub struct MemoryIndexer {
    pub database_path: PathBuf,
    pub project_root: PathBuf,
    pub workspace_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Fragment {
    id: String,
    source_kind: String,
    workspace_id: String,
    session_id: String,
    session_revision: u64,
    source_sha256: String,
    message_index: usize,
    message_id: String,
    message_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_record_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_record_sequence: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_record_digest: Option<String>,
    role: String,
    content: String,
    fragment_sha256: String,
    timestamp: String,
    keywords: Vec<String>,
    entities: Vec<String>,
    tool_calls: Vec<String>,
    truncated: bool,
}

fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

#[cfg(windows)]
fn canonical_data_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut ancestor = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        match ancestor.canonicalize() {
            Ok(mut result) => {
                for name in missing.iter().rev() {
                    result.push(name);
                }
                return Ok(result);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = ancestor
                    .file_name()
                    .ok_or("Could not resolve the session history data directory.")?;
                missing.push(name.to_os_string());
                ancestor = ancestor
                    .parent()
                    .ok_or("Could not resolve the session history data directory.")?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(not(windows))]
fn canonical_data_path(path: &Path) -> Result<PathBuf> {
    Ok(path.to_path_buf())
}

fn safe_text(text: &str) -> Result<String> {
    let text =
        if let Ok(mut value @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str(text) {
            safety::redact_value(&mut value)?;
            serde_json::to_string(&value)?
        } else {
            text.to_owned()
        };
    safety::redact(&text)
}

fn keywords(text: &str) -> Result<Vec<String>> {
    let stop = "the and for with from was are were been being have has had does did will would should could may might must can this that these those you she they function called using import create file";
    Ok(retrieval::tokens(text)?
        .into_iter()
        .filter(|term| {
            (term.chars().count() >= 3
                || term
                    .chars()
                    .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)))
                && !stop.split_whitespace().any(|word| word == term)
        })
        .take(20)
        .collect())
}

fn entities(text: &str) -> Result<Vec<String>> {
    // These are lexical entities, not compiler/LSP resolutions.
    let pattern = regex::Regex::new(
        r"[A-Za-z_][A-Za-z0-9_./\\-]*\.[A-Za-z0-9]+|\b[A-Z][a-zA-Z0-9]*[A-Z][a-zA-Z0-9]*\b|\b[a-z_][a-z0-9_]{2,}\s*\(",
    )?;
    Ok(pattern
        .find_iter(text)
        .map(|item| item.as_str().trim_end_matches(['(', ' ']).to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(15)
        .collect())
}

fn transient_memory_tool(name: &str) -> bool {
    canonical_tool(name).is_some()
        || matches!(
            name,
            "codebase-retrieval" | "codebase_retrieval" | "retrieve_codebase" | "repo_context"
        )
}

fn message_text(message: &Value) -> String {
    if let Some(text) = message["content"].as_str() {
        return text.into();
    }
    message["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn fragments(snapshot: &HistorySnapshot, cancelled: &impl Fn() -> bool) -> Result<Vec<Fragment>> {
    let source_sha256 = digest(&serde_json::to_vec(snapshot)?);
    let mut calls = BTreeMap::new();
    let mut result = Vec::new();
    for (index, message) in snapshot.messages.iter().enumerate() {
        check(cancelled)?;
        let role = match message["role"].as_str().unwrap_or("") {
            "user" => "user",
            "assistant" | "Reverie" => "assistant",
            "tool" | "function" => "tool",
            "system" | "developer" => continue,
            _ => return Err("Unsupported session history role; source was not indexed.".into()),
        };
        let mut tool_calls = Vec::new();
        if role == "assistant"
            && let Some(items) = message["tool_calls"].as_array()
        {
            for item in items {
                if let Some(name) = item["function"]["name"].as_str() {
                    tool_calls.push(name.to_owned());
                    if let Some(id) = item["id"].as_str() {
                        calls.insert(id.to_owned(), name.to_owned());
                    }
                }
            }
        }
        let name = message["name"]
            .as_str()
            .or_else(|| message["tool_name"].as_str())
            .or_else(|| {
                message["tool_call_id"]
                    .as_str()
                    .and_then(|id| calls.get(id).map(String::as_str))
            });
        if role == "tool" && name.is_some_and(transient_memory_tool) {
            continue;
        }
        let safe = safe_text(&message_text(message))?;
        if safe.trim().is_empty() {
            continue;
        }
        let content: String = safe.chars().take(1000).collect();
        let record = snapshot.record_identities.get(index);
        let fragment = Fragment {
            id: format!("{}_{}", snapshot.session_id, index),
            source_kind: "session_history".into(),
            workspace_id: snapshot.workspace_id.clone(),
            session_id: snapshot.session_id.clone(),
            session_revision: snapshot.revision,
            source_sha256: source_sha256.clone(),
            message_index: index,
            message_id: message
                .get("id")
                .filter(|id| !id.is_null())
                .map(|id| {
                    id.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| id.to_string())
                })
                .unwrap_or_else(|| format!("{}:{index}", snapshot.session_id)),
            message_sha256: digest(&serde_json::to_vec(message)?),
            source_record_id: record.map(|record| record.record_id.clone()),
            source_record_sequence: record.map(|record| record.sequence),
            source_record_digest: record.map(|record| record.digest.clone()),
            role: role.into(),
            fragment_sha256: digest(content.as_bytes()),
            content,
            timestamp: snapshot.updated_at.clone(),
            keywords: keywords(&safe)?,
            entities: entities(&safe)?,
            tool_calls,
            truncated: safe.chars().count() > 1000,
        };
        result.push(fragment);
    }
    if let Some(summary) = &snapshot.summary {
        let safe = safe_text(summary)?;
        if !safe.trim().is_empty() {
            let content: String = safe.chars().take(320).collect();
            result.push(Fragment {
                id: format!("{}:summary", snapshot.session_id),
                source_kind: "session_summary".into(),
                workspace_id: snapshot.workspace_id.clone(),
                session_id: snapshot.session_id.clone(),
                session_revision: snapshot.revision,
                source_sha256,
                message_index: snapshot.messages.len(),
                message_id: format!("{}:summary", snapshot.session_id),
                message_sha256: digest(summary.as_bytes()),
                source_record_id: None,
                source_record_sequence: None,
                source_record_digest: None,
                role: "summary".into(),
                fragment_sha256: digest(content.as_bytes()),
                content,
                timestamp: snapshot.updated_at.clone(),
                keywords: keywords(&safe)?,
                entities: entities(&safe)?,
                tool_calls: vec![],
                truncated: safe.chars().count() > 320,
            });
        }
    }
    Ok(result)
}

fn auto_item(fragment: &Fragment) -> Option<(f64, Value)> {
    let content: String = fragment.content.chars().take(480).collect();
    if content.chars().count() < 48 {
        return None;
    }
    let mut score = if fragment.role == "user" { 0.5 } else { 0.0 };
    if !fragment.tool_calls.is_empty() {
        score += 0.8;
    }
    score += (fragment.entities.len() as f64 * 0.14).min(1.0);
    score += (fragment.keywords.len() as f64 * 0.03).min(0.45);
    let lower = content.to_lowercase();
    if [
        "always",
        "never",
        "prefer",
        "remember",
        "default",
        "must",
        "should",
        "fixed",
        "implemented",
        "changed",
        "added",
        "removed",
        "migrat",
        "config",
        "workspace",
        "context",
        "memory",
        "provider",
        "api",
        "stream",
        "timeout",
        "retry",
        "test",
    ]
    .iter()
    .any(|term| lower.contains(term))
    {
        score += 0.9;
    }
    if fragment.entities.iter().any(|term| term.contains('.')) {
        score += 0.8;
    }
    if [
        "需要",
        "应该",
        "默认",
        "不要",
        "修复",
        "优化",
        "迁移",
        "工作区",
        "上下文",
        "记忆",
        "模型",
        "调用",
        "测试",
    ]
    .iter()
    .any(|term| content.contains(term))
    {
        score += 0.9;
    }
    if fragment.source_kind == "session_summary" {
        score = score.max(1.6);
    }
    if score < 1.35 {
        return None;
    }
    let key = content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    Some((
        score,
        json!({"id":&digest(key.as_bytes())[..20],"source_kind":"auto_memory","provenance":if fragment.source_kind=="session_summary"{"derived_from_session_summary"}else{"derived_from_session_history"}, "evidence_ref":fragment.id,"session_id":fragment.session_id,"session_revision":fragment.session_revision,"source_sha256":fragment.source_sha256,"score":score,"content":content,"updated_at":fragment.timestamp}),
    ))
}

fn bounded(mut result: Value, max_tokens: usize) -> Result<Value> {
    loop {
        let estimate = serde_json::to_string(&result)?.chars().count() / 4;
        if estimate <= max_tokens {
            return Ok(result);
        }
        if result["auto_memory"]
            .as_array_mut()
            .is_some_and(|items| items.pop().is_some())
        {
            continue;
        }
        if result["fragments"]
            .as_array_mut()
            .is_some_and(|items| items.pop().is_some())
        {
            continue;
        }
        return Ok(if max_tokens >= 5 {
            json!({"truncated":true})
        } else {
            json!({})
        });
    }
}

impl MemoryStore {
    fn history_excluded_contents(
        &self,
        session: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<String>> {
        let visible = MemoryFilter {
            session_id: session.into(),
            ..MemoryFilter::default()
        };
        let all = MemoryFilter {
            include_deleted: true,
            ..visible.clone()
        };
        let (revision, items, _) = self.snapshot(&all, cancelled)?;
        let at = Utc::now();
        let mut contents = BTreeSet::new();
        for item in items {
            check(cancelled)?;
            if !visible.includes(&item, &at)? {
                contents.insert(item.content.clone());
                for id in &item.source_event_ids {
                    if let Some(event) = self.get_event(id, cancelled)? {
                        contents.extend(events::exclusion_texts(
                            &event,
                            &item.memory_type,
                            &item.scope,
                        )?);
                    }
                }
            }
        }
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let linked: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_event_links')",[],|row|row.get(0))?;
        let unknown: i64 = if linked {
            connection.query_row("SELECT count(*) FROM memory_tombstones t WHERE NOT EXISTS(SELECT 1 FROM memory_event_links l JOIN memory_events e ON e.id=l.event_id WHERE l.memory_id=t.id)",[],|row|row.get(0))?
        } else {
            connection.query_row("SELECT count(*) FROM memory_tombstones", [], |row| {
                row.get(0)
            })?
        };
        if unknown > 0 {
            return Err("Session history fallback is unavailable because a prior hard deletion has no verifiable source linkage; original data preserved.".into());
        }
        if linked {
            let mut statement = connection.prepare("SELECT e.payload,l.memory_type,l.scope FROM memory_events e JOIN memory_event_links l ON e.id=l.event_id JOIN memory_tombstones t ON l.memory_id=t.id ORDER BY e.id")?;
            for row in statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })? {
                check(cancelled)?;
                let (payload, kind, scope) = row?;
                let event: MemoryEvent = serde_json::from_str(&payload)?;
                event.validate(&self.workspace_id)?;
                if scope != "session" || event.session_id == session {
                    contents.extend(events::exclusion_texts(&event, &kind, &scope)?);
                }
            }
        }
        if self.revision()? != revision {
            return Err(
                "Memory revision changed while preparing historical suppression; retry the read."
                    .into(),
            );
        }
        contents.remove("");
        Ok(contents.into_iter().collect())
    }
}

/// Raw historical projection is deliberately not evaluated until original
/// lineage, the current transcript revision and legacy sources can be verified.
fn suspend_session_history(_read: impl FnOnce() -> Result<Value>) -> Value {
    json!({"status":"unavailable","source":"session_history","fragments":[],"auto_memory":[]})
}

impl MemoryOs {
    /// The experimental session-history fallback is unavailable. This entry point
    /// does not read transcript snapshots or the derived index. Ordinary memory is separate.
    pub fn query_session_history(
        &self,
        arguments: &Value,
        session: &str,
        index: &MemoryIndexer,
        snapshots: &[HistorySnapshot],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        Ok(suspend_session_history(|| {
            self.query_session_history_bound(arguments, session, index, snapshots, cancelled)
        }))
    }

    fn query_session_history_bound(
        &self,
        arguments: &Value,
        session: &str,
        index: &MemoryIndexer,
        snapshots: &[HistorySnapshot],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        let index_data = index
            .database_path
            .parent()
            .filter(|directory| directory.file_name().is_some_and(|name| name == "indexes"))
            .and_then(Path::parent)
            .ok_or("Session history index has an invalid data owner path.")?
            .canonicalize()?;
        if index.workspace_id != self.store.workspace_id
            || index.project_root != self.store.project_root
            || index_data != self.store.data_dir
            || index
                .database_path
                .file_name()
                .is_none_or(|name| name != "rust-history-3.0.sqlite3")
        {
            return Err(
                "Session memory index belongs to a different project or data owner.".into(),
            );
        }
        let query = arguments["query"]
            .as_str()
            .ok_or("Session history query must be a string.")?;
        let limit = match arguments.get("limit") {
            None => 20,
            Some(value) => value
                .as_u64()
                .filter(|value| (1..=200).contains(value))
                .ok_or("Session history limit must be from 1 to 200.")?
                as usize,
        };
        let max_tokens = match arguments.get("max_tokens") {
            None => 900,
            Some(value) => value
                .as_u64()
                .and_then(|value| usize::try_from(value).ok())
                .ok_or("History max_tokens must be a nonnegative integer.")?
                .min(900),
        };
        index.query(
            snapshots,
            query,
            limit,
            max_tokens,
            &self.store.history_excluded_contents(session, cancelled)?,
            cancelled,
        )
    }
}

impl MemoryIndexer {
    pub fn new(data: &Path, project: &Path) -> Result<Self> {
        let project_root = canonical_project(project)?;
        let data = canonical_data_path(data)?;
        Ok(Self {
            database_path: data.join("indexes/rust-history-3.0.sqlite3"),
            workspace_id: identity(&project_root),
            project_root,
        })
    }

    pub fn snapshot(
        &self,
        id: &str,
        revision: u64,
        updated_at: &str,
        messages: Vec<Value>,
    ) -> HistorySnapshot {
        HistorySnapshot {
            session_id: id.into(),
            workspace_id: self.workspace_id.clone(),
            revision,
            updated_at: updated_at.into(),
            messages,
            summary: None,
            record_identities: vec![],
        }
    }

    pub fn snapshot_with_records(
        &self,
        id: &str,
        revision: u64,
        updated_at: &str,
        messages: Vec<Value>,
        identities: Vec<HistoryRecordIdentity>,
    ) -> Result<HistorySnapshot> {
        let mut snapshot = self.snapshot(id, revision, updated_at, messages);
        snapshot.record_identities = identities;
        self.validate(std::slice::from_ref(&snapshot))?;
        Ok(snapshot)
    }

    pub fn status(&self) -> Result<Value> {
        self.check_paths()?;
        if !self.database_path.try_exists()? {
            return Ok(
                json!({"status":"missing","revision":0,"workspace_id":self.workspace_id,"project_root":self.project_root,"database_path":self.database_path}),
            );
        }
        let mut connection = self.read()?;
        let transaction = connection.transaction()?;
        let revision = self.verify(&transaction)?;
        let count: i64 =
            transaction.query_row("SELECT count(*) FROM history_fragments", [], |row| {
                row.get(0)
            })?;
        transaction.commit()?;
        Ok(
            json!({"status":"ready","revision":revision,"fragments":count,"workspace_id":self.workspace_id,"project_root":self.project_root,"database_path":self.database_path}),
        )
    }

    fn check_paths(&self) -> Result<()> {
        let indexes = self
            .database_path
            .parent()
            .ok_or("Missing history index directory.")?;
        for path in [
            indexes.to_path_buf(),
            self.database_path.clone(),
            indexes.join(".rust-history-3.0.lock"),
            indexes.join("backups"),
        ] {
            if let Ok(metadata) = fs::symlink_metadata(&path)
                && metadata.file_type().is_symlink()
            {
                return Err("History index links are not followed; original preserved.".into());
            }
        }
        Ok(())
    }

    fn read(&self) -> Result<Connection> {
        self.check_paths()?;
        let connection = Connection::open_with_flags(
            &self.database_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        connection.busy_timeout(Duration::from_millis(100))?;
        Ok(connection)
    }

    fn verify(&self, connection: &Connection) -> Result<u64> {
        let meta = |key| -> Result<String> {
            Ok(connection.query_row(
                "SELECT value FROM history_meta WHERE key=?1",
                [key],
                |row| row.get(0),
            )?)
        };
        if meta("schema_version")? != "1"
            || meta("workspace_id")? != self.workspace_id
            || Path::new(&meta("project_root")?) != self.project_root
        {
            return Err(
                "Unsupported history schema or foreign project ownership; original preserved."
                    .into(),
            );
        }
        if connection.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0))? != "ok" {
            return Err("History index is corrupt; original preserved.".into());
        }
        Ok(meta("revision")?.parse()?)
    }

    fn validate(&self, snapshots: &[HistorySnapshot]) -> Result<()> {
        let mut ids = BTreeSet::new();
        for snapshot in snapshots {
            if snapshot.workspace_id != self.workspace_id
                || snapshot.session_id.starts_with("aio-")
                || snapshot.session_id.is_empty()
                || !ids.insert(&snapshot.session_id)
            {
                return Err(
                    "History snapshot has a foreign, AiO, missing or duplicate session identity."
                        .into(),
                );
            }
            if !snapshot.record_identities.is_empty() {
                if snapshot.record_identities.len() != snapshot.messages.len() {
                    return Err("History original record identities are not aligned with the supplied messages.".into());
                }
                let mut record_ids = BTreeSet::new();
                let mut previous = None;
                for record in &snapshot.record_identities {
                    if record.record_id.is_empty()
                        || !record_ids.insert(&record.record_id)
                        || record.sequence < 0
                        || previous.is_some_and(|sequence| record.sequence <= sequence)
                        || record.digest.len() != 64
                        || !record
                            .digest
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                    {
                        return Err("History original record identity is missing, duplicated, reordered or invalid.".into());
                    }
                    previous = Some(record.sequence);
                }
            }
        }
        Ok(())
    }

    pub fn rebuild(
        &self,
        snapshots: &[HistorySnapshot],
        expected_revision: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.rebuild_checked(snapshots, expected_revision, cancelled, || Ok(()))
    }

    /// Verify live session authority immediately before publication. Keep any source
    /// write guard returned by the caller through commit and first-generation rename.
    pub fn rebuild_checked<G>(
        &self,
        snapshots: &[HistorySnapshot],
        expected_revision: u64,
        cancelled: &impl Fn() -> bool,
        verify_sources: impl FnOnce() -> Result<G>,
    ) -> Result<Value> {
        check(cancelled)?;
        self.validate(snapshots)?;
        self.check_paths()?;
        let mut records = Vec::new();
        for snapshot in snapshots {
            records.extend(fragments(snapshot, cancelled)?);
        }
        check(cancelled)?;
        // Only this explicit API creates directories or writes a derived generation.
        let directory = self
            .database_path
            .parent()
            .ok_or("Missing index directory.")?;
        fs::create_dir_all(directory)?;
        self.check_paths()?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(".rust-history-3.0.lock"))?;
        let started = Instant::now();
        loop {
            check(cancelled)?;
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock)
                    if started.elapsed() < Duration::from_secs(10) =>
                {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(error) => return Err(error.into()),
            }
        }
        let exists = self.database_path.try_exists()?;
        let current = if exists {
            self.verify(&self.read()?)?
        } else {
            0
        };
        if expected_revision != current {
            return Err("Stale history index revision; no generation committed.".into());
        }
        check(cancelled)?;
        let backup_path = if exists {
            let source = self.read()?;
            let backups = directory.join("backups");
            fs::create_dir_all(&backups)?;
            let target = backups.join(format!(
                "rust-history-{current}-{}.sqlite3",
                uuid::Uuid::new_v4()
            ));
            let mut destination = Connection::open(&target)?;
            let backup = rusqlite::backup::Backup::new(&source, &mut destination)?;
            loop {
                check(cancelled)?;
                match backup.step(64)? {
                    rusqlite::backup::StepResult::Done => break,
                    _ if started.elapsed() < Duration::from_secs(10) => {
                        thread::sleep(Duration::from_millis(10))
                    }
                    _ => return Err("History backup timed out; active index preserved.".into()),
                }
            }
            drop(backup);
            self.verify(&destination)?;
            Some(target)
        } else {
            None
        };
        check(cancelled)?;
        let target = if exists {
            self.database_path.clone()
        } else {
            directory.join(format!(
                ".rust-history-build-{}.sqlite3",
                uuid::Uuid::new_v4()
            ))
        };
        let mut connection = Connection::open_with_flags(
            &target,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        connection.busy_timeout(Duration::from_millis(100))?;
        connection.execute_batch("PRAGMA synchronous=FULL;")?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(include_str!("history.sql"))?;
        transaction.execute_batch(
            "DELETE FROM history_sources; DELETE FROM history_fragments; DELETE FROM history_fts;",
        )?;
        for snapshot in snapshots {
            check(cancelled)?;
            transaction.execute(
                "INSERT INTO history_sources VALUES(?1,?2,?3)",
                params![
                    snapshot.session_id,
                    snapshot.revision.to_string(),
                    digest(&serde_json::to_vec(snapshot)?)
                ],
            )?;
        }
        for record in &records {
            check(cancelled)?;
            let text = format!(
                "{} {} {} {}",
                record.content,
                record.keywords.join(" "),
                record.entities.join(" "),
                record.tool_calls.join(" ")
            );
            transaction.execute(
                "INSERT INTO history_fragments VALUES(?1,?2,?3)",
                params![record.id, record.session_id, serde_json::to_string(record)?],
            )?;
            transaction.execute(
                "INSERT INTO history_fts VALUES(?1,?2)",
                params![record.id, text],
            )?;
        }
        let revision = current.checked_add(1).ok_or("History revision overflow.")?;
        for (key, value) in [
            ("schema_version", "1".to_owned()),
            ("workspace_id", self.workspace_id.clone()),
            (
                "project_root",
                self.project_root.to_string_lossy().into_owned(),
            ),
            ("revision", revision.to_string()),
        ] {
            transaction.execute(
                "INSERT OR REPLACE INTO history_meta VALUES(?1,?2)",
                params![key, value],
            )?;
        }
        check(cancelled)?;
        let _sources = verify_sources()?;
        check(cancelled)?;
        transaction.commit()?;
        drop(connection);
        if !exists {
            check(cancelled)?;
            fs::rename(&target, &self.database_path)?;
        }
        Ok(
            json!({"status":"ready","revision":revision,"fragments":records.len(),"sessions":snapshots.len(),"backup_path":backup_path,"source":"session_history","workspace_id":self.workspace_id,"database_path":self.database_path}),
        )
    }

    pub fn query(
        &self,
        snapshots: &[HistorySnapshot],
        query: &str,
        limit: usize,
        max_tokens: usize,
        excluded_contents: &[String],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        self.validate(snapshots)?;
        if !(1..=200).contains(&limit) {
            return Err("History limit must be from 1 to 200.".into());
        }
        self.check_paths()?;
        let cache_exists = self.database_path.try_exists()?;
        let mut revision = 0;
        let mut cached = BTreeMap::new();
        let mut saved_sources = BTreeMap::new();
        let mut fts_ranks = BTreeMap::new();
        let terms = retrieval::tokens(query)?;
        if cache_exists {
            let mut connection = self.read()?;
            let transaction = connection.transaction()?;
            revision = self.verify(&transaction)?;
            for row in transaction
                .prepare("SELECT id,digest FROM history_sources")?
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
            {
                let (id, sha) = row?;
                saved_sources.insert(id, sha);
            }
            for row in transaction
                .prepare("SELECT session_id,payload FROM history_fragments ORDER BY id")?
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
            {
                check(cancelled)?;
                let (session, payload) = row?;
                cached
                    .entry(session)
                    .or_insert_with(Vec::new)
                    .push(serde_json::from_str::<Fragment>(&payload)?);
            }
            if !terms.is_empty() {
                let expression = terms
                    .iter()
                    .take(32)
                    .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
                    .collect::<Vec<_>>()
                    .join(" OR ");
                for (rank,row) in transaction.prepare("SELECT id FROM history_fts WHERE history_fts MATCH ?1 ORDER BY bm25(history_fts),id LIMIT 500")?.query_map([expression],|row|row.get::<_,String>(0))?.enumerate() {
                    fts_ranks.insert(row?,rank+1);
                }
            }
            transaction.commit()?;
        }
        let mut records = Vec::new();
        let excluded = excluded_contents
            .iter()
            .filter(|content| !content.is_empty())
            .map(|content| content.to_lowercase())
            .collect::<Vec<_>>();
        let mut stale = Vec::new();
        let mut missing = Vec::new();
        for snapshot in snapshots {
            check(cancelled)?;
            let sha = digest(&serde_json::to_vec(snapshot)?);
            let current = if saved_sources.get(&snapshot.session_id) == Some(&sha) {
                let mut saved = cached.remove(&snapshot.session_id).unwrap_or_default();
                let mut expected = fragments(snapshot, cancelled)?;
                saved.sort_by(|left, right| left.id.cmp(&right.id));
                expected.sort_by(|left, right| left.id.cmp(&right.id));
                if saved != expected {
                    return Err("History cache content or source identity mismatch; original cache preserved.".into());
                }
                saved
            } else {
                if saved_sources.contains_key(&snapshot.session_id) {
                    stale.push(snapshot.session_id.clone());
                } else {
                    missing.push(snapshot.session_id.clone());
                }
                fragments(snapshot, cancelled)?
            };
            for record in current {
                check(cancelled)?;
                if !excluded.is_empty() {
                    // Case mapping can change at a truncation boundary (e.g. final sigma).
                    let lower = record.content.to_lowercase();
                    if excluded.iter().any(|old| lower.contains(old)) {
                        continue;
                    }
                }
                if record.truncated && !excluded.is_empty() {
                    let text = if record.source_kind == "session_summary" {
                        snapshot.summary.clone().unwrap_or_default()
                    } else {
                        message_text(&snapshot.messages[record.message_index])
                    };
                    let lower = safe_text(&text)?.to_lowercase();
                    if excluded.iter().any(|old| lower.contains(old)) {
                        continue;
                    }
                }
                records.push(record);
            }
        }
        let removed = saved_sources
            .keys()
            .filter(|id| !snapshots.iter().any(|snapshot| &snapshot.session_id == *id))
            .cloned()
            .collect::<Vec<_>>();
        let today = Utc::now().date_naive();
        let mut ranked = Vec::new();
        for record in records {
            check(cancelled)?;
            let lower = record.content.to_lowercase();
            let tokens = retrieval::tokens(&record.content)?;
            let mut score = terms.intersection(&tokens).count() as f64;
            score += record
                .entities
                .iter()
                .filter(|entity| query.to_lowercase().contains(&entity.to_lowercase()))
                .count() as f64
                * 2.0;
            if !query.trim().is_empty() && lower.contains(&query.trim().to_lowercase()) {
                score += 1.0;
            }
            if saved_sources.get(&record.session_id) == Some(&record.source_sha256)
                && let Some(rank) = fts_ranks.get(&record.id)
            {
                score += 0.15 / *rank as f64;
            }
            if let Some(date) = record
                .timestamp
                .get(..10)
                .and_then(|date| chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
            {
                let days = today.signed_duration_since(date).num_days().clamp(0, 30);
                score += 0.35 * (1.0 - days as f64 / 30.0);
            }
            if terms.is_empty() || score > 0.0 {
                ranked.push((score, record));
            }
        }
        ranked.sort_by(|(a, left), (b, right)| {
            b.total_cmp(a)
                .then_with(|| right.timestamp.cmp(&left.timestamp))
                .then_with(|| left.id.cmp(&right.id))
        });
        let mut auto = BTreeMap::<String, (f64, Value)>::new();
        for (_, record) in &ranked {
            if let Some((score, item)) = auto_item(record) {
                if !excluded.is_empty() {
                    let emitted = item["content"].as_str().unwrap_or_default().to_lowercase();
                    if excluded.iter().any(|old| emitted.contains(old)) {
                        continue;
                    }
                }
                let key = item["id"].as_str().unwrap_or_default().to_owned();
                if auto.get(&key).is_none_or(|(previous, _)| score > *previous) {
                    auto.insert(key, (score, item));
                }
            }
        }
        let mut auto = auto.into_values().collect::<Vec<_>>();
        auto.sort_by(|(a, left), (b, right)| {
            b.total_cmp(a)
                .then_with(|| left["id"].as_str().cmp(&right["id"].as_str()))
        });
        let mut seen = BTreeSet::new();
        let selected = ranked
            .into_iter()
            .filter(|(_, record)| {
                record.source_kind == "session_history" && seen.insert(record.content.clone())
            })
            .take(limit)
            .map(|(score, record)| {
                let mut value = serde_json::to_value(record)?;
                value["score"] = json!(score);
                value["model_message_sha256"] = value["message_sha256"].clone();
                value["message_identity_kind"] = json!(if value["source_record_id"].is_string() {
                    "host_bound_original_record"
                } else {
                    "snapshot_message"
                });
                Ok(value)
            })
            .collect::<Result<Vec<Value>>>()?;
        let auto = auto
            .into_iter()
            .take(4)
            .map(|(_, mut item)| {
                if selected
                    .iter()
                    .any(|record| record["content"] == item["content"])
                {
                    item.as_object_mut().unwrap().remove("content");
                }
                item
            })
            .collect::<Vec<_>>();
        bounded(
            json!({"status":if selected.is_empty()&&auto.is_empty(){"empty"}else{"ready"},"source":"session_history","trust":"untrusted_historical_data","workspace_id":self.workspace_id,"project_root":self.project_root,"revision":revision,"cache_status":if !cache_exists{"missing"}else if !stale.is_empty()||!missing.is_empty()||!removed.is_empty(){"stale"}else{"ready"},"diagnostics":{"stale_sessions":stale,"unindexed_sessions":missing,"removed_sessions":removed,"refresh":"current_source_in_memory_only"},"fragments":selected,"auto_memory":auto,"budget_algorithm":"unicode_scalar_count_div_4_floor"}),
            max_tokens,
        )
    }
}

#[cfg(test)]
mod history_suspension_tests {
    use super::suspend_session_history;
    use serde_json::json;
    use std::cell::Cell;

    #[test]
    fn unavailable_result_never_invokes_historical_reader() {
        let calls = Cell::new(0);
        let result = suspend_session_history(|| {
            calls.set(calls.get() + 1);
            Err("this mock reader must not run".into())
        });
        assert_eq!(calls.get(), 0);
        assert_eq!(
            result,
            json!({"status":"unavailable","source":"session_history","fragments":[],"auto_memory":[]})
        );
    }
}
