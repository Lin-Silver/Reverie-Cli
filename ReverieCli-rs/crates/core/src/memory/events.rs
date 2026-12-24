//! Deterministic event extraction from the frozen MemoryConsolidator contract.
use super::*;
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Seek, SeekFrom},
    sync::OnceLock,
};

static SIGNALS: OnceLock<std::result::Result<[Regex; 3], regex::Error>> = OnceLock::new();

/// A trusted host supplies this in-memory callback after checking source records.
/// None excludes a source from model-derived memory; original evidence is retained.
pub type EventProjector =
    std::sync::Arc<dyn Fn(&MemoryEvent) -> Result<Option<MemoryEvent>> + Send + Sync>;

fn event_schema(connection: &Connection) -> Result<()> {
    connection.execute_batch("CREATE TABLE IF NOT EXISTS memory_events(id TEXT PRIMARY KEY,timestamp TEXT NOT NULL,event_type TEXT NOT NULL,payload TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS idx_memory_events_timestamp ON memory_events(timestamp,id);
        CREATE TABLE IF NOT EXISTS memory_event_links(event_id TEXT NOT NULL,memory_type TEXT NOT NULL,scope TEXT NOT NULL,memory_id TEXT NOT NULL,PRIMARY KEY(event_id,memory_type,scope));")?;
    Ok(())
}

pub(super) fn redact_event(event: MemoryEvent, expected_workspace_id: &str) -> Result<MemoryEvent> {
    event.validate(expected_workspace_id)?;
    let mut value = serde_json::to_value(event)?;
    safety::redact_value(&mut value)?;
    let event: MemoryEvent = serde_json::from_value(value)?;
    event.validate(expected_workspace_id)?;
    Ok(event)
}

pub(super) fn insert_event(connection: &Connection, event: &MemoryEvent) -> Result<()> {
    event_schema(connection)?;
    let payload: Option<String> = connection
        .query_row(
            "SELECT payload FROM memory_events WHERE id=?1",
            [&event.id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(payload) = payload {
        if serde_json::from_str::<MemoryEvent>(&payload)? != *event {
            return Err("Memory event id was reused with a different payload.".into());
        }
    } else {
        connection.execute(
            "INSERT INTO memory_events(id,timestamp,event_type,payload) VALUES(?1,?2,?3,?4)",
            params![
                event.id,
                event.timestamp,
                event.event_type,
                serde_json::to_string(event)?
            ],
        )?;
    }
    Ok(())
}

/// Preserve only already-known source identities before erasing an owned record.
pub(super) fn retain_source_links(connection: &Connection, item: &MemoryItem) -> Result<()> {
    if item.source_event_ids.is_empty() {
        return Ok(());
    }
    event_schema(connection)?;
    for id in &item.source_event_ids {
        connection.execute(
            "INSERT OR IGNORE INTO memory_event_links(event_id,memory_type,scope,memory_id) VALUES(?1,?2,?3,?4)",
            params![id,item.memory_type,item.scope,item.id],
        )?;
    }
    Ok(())
}

/// These strings only exclude obsolete historical data; they are never injected.
pub(super) fn exclusion_texts(
    event: &MemoryEvent,
    memory_type: &str,
    scope: &str,
) -> Result<Vec<String>> {
    let mut result = Vec::new();
    if let Some(content) = event.payload["content"]
        .as_str()
        .filter(|content| !content.is_empty())
    {
        result.push(content.to_owned());
    }
    for item in extracted(event)? {
        if item.memory_type == memory_type && item.scope == scope {
            result.push(item.content);
        }
    }
    Ok(result)
}

fn table_exists(connection: &Connection, name: &str) -> Result<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )?)
}

pub(super) fn management_links(
    connection: &Connection,
    items: &[MemoryItem],
    workspace_id: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<(Vec<MemoryEventLink>, BTreeMap<String, MemoryEvent>)> {
    let mut links = Vec::new();
    if table_exists(connection, "memory_event_links")? {
        let mut statement = connection.prepare(
            "SELECT event_id,memory_type,scope,memory_id FROM memory_event_links ORDER BY memory_id,memory_type,scope,event_id",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            check(cancelled)?;
            links.push(MemoryEventLink {
                event_id: row.get(0)?,
                memory_type: row.get(1)?,
                scope: row.get(2)?,
                memory_id: row.get(3)?,
            });
        }
    }

    let mut ids = items
        .iter()
        .flat_map(|item| item.source_event_ids.iter().cloned())
        .collect::<BTreeSet<_>>();
    ids.extend(links.iter().map(|link| link.event_id.clone()));
    let mut events = BTreeMap::new();
    if table_exists(connection, "memory_events")? {
        let mut statement = connection.prepare("SELECT payload FROM memory_events WHERE id=?1")?;
        for id in ids {
            check(cancelled)?;
            let payload: Option<String> =
                statement.query_row([&id], |row| row.get(0)).optional()?;
            if let Some(payload) = payload {
                let event: MemoryEvent = serde_json::from_str(&payload)?;
                event.validate(workspace_id)?;
                events.insert(event.id.clone(), event);
            }
        }
    }
    Ok((links, events))
}

fn events_exist(connection: &Connection) -> Result<bool> {
    table_exists(connection, "memory_events")
}

impl MemoryStore {
    fn project_event(&self, event: &MemoryEvent) -> Result<Option<MemoryEvent>> {
        let Some(projector) = &self.event_projector else {
            // A native-looking identifier is never evidence of host verification.
            return Ok(
                if event.event_type == "tool_result" && event.id.starts_with("native_") {
                    None
                } else {
                    Some(event.clone())
                },
            );
        };
        let Some(projected) = projector(event)? else {
            return Ok(None);
        };
        if projected.id != event.id
            || projected.timestamp != event.timestamp
            || projected.event_type != event.event_type
            || projected.actor != event.actor
            || projected.session_id != event.session_id
            || projected.workspace_id != event.workspace_id
            || projected.tags != event.tags
        {
            return Err("Memory event projection changed immutable source identity.".into());
        }
        projected.validate(&self.workspace_id)?;
        Ok(Some(projected))
    }

    pub(super) fn model_item(
        &self,
        item: MemoryItem,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<MemoryItem>> {
        if item.provenance != "inferred_from_event" {
            return Ok(Some(item));
        }
        if item.source_event_ids.is_empty() {
            return Ok(if self.event_projector.is_none() {
                Some(item)
            } else {
                None
            });
        }
        let mut views = Vec::new();
        let mut native = false;
        for id in &item.source_event_ids {
            check(cancelled)?;
            let event = match self.get_event(id, cancelled)? {
                None if self.event_projector.is_some() && !id.starts_with("native_") => {
                    self.legacy_model_event(id, cancelled)?
                }
                other => other,
            };
            let Some(event) = event else {
                if self.event_projector.is_some() || id.starts_with("native_") {
                    continue;
                }
                return Ok(Some(item));
            };
            native |= event.event_type == "tool_result" && id.starts_with("native_");
            if self.event_projector.is_none() && !native {
                continue;
            }
            if let Some(projected) = self.project_event(&event)? {
                for view in extracted(&projected)? {
                    if view.memory_type == item.memory_type && view.scope == item.scope {
                        views.push(view);
                    }
                }
            }
        }
        if self.event_projector.is_none() && !native {
            return Ok(Some(item));
        }
        let Some(first) = views.first() else {
            return Ok(None);
        };
        let mut projected = item;
        projected.content = first.content.clone();
        projected.tags = first.tags.clone();
        projected.evidence.clear();
        projected.source_event_ids.clear();
        projected.metadata = first.metadata.clone();
        for view in views {
            for evidence in view.evidence {
                if !projected.evidence.contains(&evidence) {
                    projected.evidence.push(evidence);
                }
            }
            for id in view.source_event_ids {
                if !projected.source_event_ids.contains(&id) {
                    projected.source_event_ids.push(id);
                }
            }
        }
        projected
            .metadata
            .insert("event_projection".into(), json!("host_verified_model_view"));
        projected.metadata.insert(
            "model_content_sha256".into(),
            json!(hex(&sha2::Sha256::digest(projected.content.as_bytes()))),
        );
        Ok(Some(projected))
    }

    // A reference may predate the consolidation tail. A legacy source must not
    // count as a committed native hook or have ambiguous content for one id.
    fn legacy_model_event(
        &self,
        id: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<MemoryEvent>> {
        use std::io::{BufRead, BufReader};
        let path = self.data_dir.join("memory/events.jsonl");
        if !path.try_exists()? {
            return Ok(None);
        }
        let mut found = None;
        for line in BufReader::new(fs::File::open(path)?).split(b'\n') {
            check(cancelled)?;
            let line = line?;
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let event: MemoryEvent = serde_json::from_slice(&line)?;
            if event.id != id {
                continue;
            }
            event.validate(&self.workspace_id)?;
            if found.as_ref().is_some_and(|old| old != &event) {
                return Err("Conflicting legacy memory event identity.".into());
            }
            found = Some(event);
        }
        Ok(found)
    }

    /// Read the already committed event before retrying a transcript-derived hook.
    pub fn get_event(
        &self,
        id: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<MemoryEvent>> {
        check(cancelled)?;
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        if !events_exist(&connection)? {
            return Ok(None);
        }
        let payload: Option<String> = connection
            .query_row(
                "SELECT payload FROM memory_events WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let event = payload
            .map(|payload| -> Result<MemoryEvent> {
                let event: MemoryEvent = serde_json::from_str(&payload)?;
                event.validate(&self.workspace_id)?;
                Ok(event)
            })
            .transpose()?;
        check(cancelled)?;
        Ok(event)
    }
    /// Untruncated event text is retained after the same credential redaction as memory payloads.
    /// Reusing an event id with a different payload is rejected, so host retries are safe.
    pub fn append_event(
        &self,
        event: MemoryEvent,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryEvent> {
        let event = redact_event(event, &self.workspace_id)?;
        self.write(cancelled,|transaction,_| {
            event_schema(transaction)?;
            let existing: Option<String> = transaction.query_row("SELECT payload FROM memory_events WHERE id=?1",[&event.id],|row|row.get(0)).optional()?;
            if let Some(existing) = existing {
                let original: MemoryEvent = serde_json::from_str(&existing)?;
                if original != event { return Err("Memory event id was reused with a different payload.".into()); }
            } else {
                transaction.execute("INSERT INTO memory_events(id,timestamp,event_type,payload) VALUES(?1,?2,?3,?4)",params![event.id,event.timestamp,event.event_type,serde_json::to_string(&event)?])?;
            }
            // Events alone do not change effective memory or invalidate a memory revision.
            Ok((event,false))
        })
    }

    pub fn events_tail(
        &self,
        limit: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<MemoryEvent>> {
        check(cancelled)?;
        if limit == 0 {
            return Ok(vec![]);
        }
        let limit = limit.min(500);
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let mut events = BTreeMap::<String, MemoryEvent>::new();
        if events_exist(&connection)? {
            let mut statement = connection.prepare(
                "SELECT payload FROM memory_events ORDER BY timestamp DESC,id DESC LIMIT ?1",
            )?;
            for encoded in statement.query_map([limit as i64], |row| row.get::<_, String>(0))? {
                check(cancelled)?;
                let event: MemoryEvent = serde_json::from_str(&encoded?)?;
                event.validate(&self.workspace_id)?;
                events.insert(event.id.clone(), event);
            }
        }
        // Legacy JSONL is read only. Every selected event must prove the same owner;
        // an ownerless, mixed or malformed tail fails explicitly before extraction.
        let path = self.data_dir.join("memory/events.jsonl");
        if path.try_exists()? {
            for event in legacy_tail(&path, limit, &self.workspace_id, cancelled)? {
                if let Some(existing) = events.get(&event.id)
                    && existing != &event
                {
                    return Err("Native and legacy memory events conflict for the same id.".into());
                }
                events.insert(event.id.clone(), event);
            }
        }
        let mut events = events.into_values().collect::<Vec<_>>();
        events.sort_by(|left, right| {
            left.timestamp
                .cmp(&right.timestamp)
                .then(left.id.cmp(&right.id))
        });
        let first = events.len().saturating_sub(limit);
        Ok(events.drain(first..).collect())
    }

    pub fn consolidate_recent(
        &self,
        limit: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<MemoryItem>> {
        let events = self.events_tail(limit, cancelled)?;
        self.consolidate_events(&events, cancelled)
    }

    pub(super) fn consolidate_events(
        &self,
        events: &[MemoryEvent],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<MemoryItem>> {
        let legacy = self.inspect_legacy(cancelled)?;
        self.write(cancelled,|transaction,next| {
            event_schema(transaction)?;
            let mut created = Vec::new();
            for event in events {
                check(cancelled)?;
                let Some(projected)=self.project_event(event)? else {continue;};
                for mut item in extracted(&projected)? {
                    check(cancelled)?;
                    if self.event_projector.is_some() { item.metadata.insert("event_projection".into(),json!("host_verified_model_view")); }
                    item = self.prepare(item)?;
                    if tombstoned(transaction,&item.id)? { continue; }
                    let linked: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM memory_event_links WHERE event_id=?1 AND memory_type=?2 AND scope=?3)",params![event.id,item.memory_type,item.scope],|row|row.get(0))?;
                    if linked { continue; }
                    let mut statement = transaction.prepare("SELECT payload FROM memories WHERE memory_type=?1 AND scope=?2")?;
                    let mut rows = statement.query(params![item.memory_type,item.scope])?;
                    let mut known = None;
                    let mut duplicate = None;
                    while let Some(row) = rows.next()? {
                        check(cancelled)?;
                        let existing = decode(&row.get::<_,String>(0)?)?;
                        self.verify_item(&existing)?;
                        if existing.source_event_ids.contains(&event.id) { known = Some(existing.id); break; }
                        if existing.status == "active" && existing.fingerprint() == item.fingerprint()
                            && existing.source == item.source && existing.provenance == item.provenance
                        { duplicate = Some(existing); }
                    }
                    if legacy.ownership == "verified" && legacy.issues.is_empty()
                        && let Some(old) = legacy.records.iter().find(|old|models::memory_type(&old.memory_type).is_ok_and(|kind|kind == item.memory_type) && old.scope == item.scope && old.source_event_ids.contains(&event.id))
                    { known = Some(old.id.clone()); }
                    if let Some(id) = known {
                        transaction.execute("INSERT INTO memory_event_links(event_id,memory_type,scope,memory_id) VALUES(?1,?2,?3,?4)",params![event.id,item.memory_type,item.scope,id])?;
                        continue;
                    }
                    if let Some(mut existing) = duplicate {
                        for evidence in item.evidence { if !existing.evidence.contains(&evidence) { existing.evidence.push(evidence); } }
                        existing.source_event_ids.push(event.id.clone());
                        existing.updated_at = models::now();
                        item = existing;
                    }
                    put(transaction,&item,next,"consolidate")?;
                    // Keep only identifiers so repeated source events cannot recreate a hard-deleted payload.
                    transaction.execute("INSERT INTO memory_event_links(event_id,memory_type,scope,memory_id) VALUES(?1,?2,?3,?4)",params![event.id,item.memory_type,item.scope,item.id])?;
                    created.push(item);
                }
            }
            let changed = !created.is_empty();
            Ok((created,changed))
        })
    }

    pub fn conflicts(&self, cancelled: &impl Fn() -> bool) -> Result<Vec<Value>> {
        self.conflicts_for_session("", cancelled)
    }

    pub(super) fn conflicts_for_session(
        &self,
        session: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Value>> {
        Ok(self
            .load_items(
                &MemoryFilter {
                    session_id: session.into(),
                    ..MemoryFilter::default()
                },
                cancelled,
            )?
            .into_iter()
            .filter_map(|item| {
                item.metadata
                    .get("conflict_ids")
                    .and_then(Value::as_array)
                    .filter(|ids| !ids.is_empty())
                    .map(|ids| json!({"memory":item,"conflict_ids":ids}))
            })
            .collect())
    }

    pub fn event_status(&self) -> Result<Value> {
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let count = if events_exist(&connection)? {
            connection.query_row("SELECT COUNT(*) FROM memory_events", [], |row| {
                row.get::<_, i64>(0)
            })?
        } else {
            0
        };
        Ok(
            json!({"native_count":count,"native_storage":"memory_events","legacy_jsonl_present":self.data_dir.join("memory/events.jsonl").try_exists()?,"credential_redacted":true,"untruncated":true,"automatic_consolidation":false}),
        )
    }
}

fn compact(text: &str, limit: usize) -> Result<String> {
    let text = safety::redact(text)?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= limit {
        return Ok(text);
    }
    Ok(format!(
        "{}...",
        text.chars()
            .take(limit.saturating_sub(3))
            .collect::<String>()
            .trim_end()
    ))
}

fn text<'a>(payload: &'a Value, primary: &str, fallback: &str) -> &'a str {
    payload
        .get(primary)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| payload.get(fallback).and_then(Value::as_str))
        .unwrap_or("")
}

fn user_signal(pattern: &Regex, content: &str) -> bool {
    fn attached(mut chars: impl Iterator<Item = char>) -> bool {
        match chars.next() {
            Some(ch) if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') => true,
            Some('.' | '/' | '\\' | ':') => chars
                .next()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_'),
            _ => false,
        }
    }
    pattern.find_iter(content).any(|found| {
        !found.as_str().is_ascii()
            || !(attached(content[..found.start()].chars().rev())
                || attached(content[found.end()..].chars()))
    })
}

fn extracted(event: &MemoryEvent) -> Result<Vec<MemoryItem>> {
    let signals = SIGNALS.get_or_init(|| Ok([
        Regex::new(r"(?i)\b(always|never|prefer|preference|default|by default|do not|don't|avoid|must|should)\b")?,
        Regex::new(r"(?i)\b(actually|correction|correct|wrong|not that|instead|should be|应当|应该|不是|纠正|默认|不要|只)\b")?,
        Regex::new(r"(?i)\b(decided|decision|choose|adopt|keep|决定|采用|保留)\b")?,
    ])).as_ref().map_err(|error|error.to_string())?;
    let payload = &event.payload;
    type Specification<'a> = (&'a str, &'a str, String, f64, Vec<String>, f64);
    let mut specifications: Vec<Specification<'_>> = Vec::new();
    match event.event_type.as_str() {
        "user_message" => {
            let content = compact(text(payload, "content", "display_text"), 900)?;
            if !content.is_empty() {
                if user_signal(&signals[1], &content) {
                    specifications.push((
                        "project",
                        "user_correction",
                        format!("User correction/preference: {content}"),
                        0.86,
                        vec!["user".into(), "correction".into()],
                        0.02,
                    ));
                } else if user_signal(&signals[0], &content) {
                    specifications.push((
                        "project",
                        "preference",
                        format!("User preference: {content}"),
                        0.74,
                        vec!["user".into(), "preference".into()],
                        0.02,
                    ));
                }
                if user_signal(&signals[2], &content) {
                    specifications.push((
                        "project",
                        "project_decision",
                        format!("Project decision signal from user: {content}"),
                        0.68,
                        vec!["decision".into()],
                        0.02,
                    ));
                }
            }
        }
        "tool_result" => {
            if [payload, &payload["result"]].iter().any(|result| {
                ["not_started", "unknown"].contains(&result["delivery"].as_str().unwrap_or(""))
                    || ["not_started", "unknown"]
                        .contains(&result["data"]["delivery"].as_str().unwrap_or(""))
                    || ["pending_approval", "approval_delivering", "cancelled"]
                        .contains(&result["status"].as_str().unwrap_or(""))
            }) {
                // The original event is durable evidence of uncertainty or cancellation,
                // not proof that the tool executed or produced a confirmed outcome.
                return Ok(vec![]);
            }
            let tool = payload["tool_name"]
                .as_str()
                .or_else(|| payload["name"].as_str())
                .unwrap_or("");
            let success = payload["success"]
                .as_bool()
                .or_else(|| payload["result"]["success"].as_bool())
                .unwrap_or(false);
            let summary = compact(
                payload[if success { "output" } else { "error" }]
                    .as_str()
                    .or_else(|| {
                        payload["result"][if success { "output" } else { "error" }].as_str()
                    })
                    .unwrap_or(""),
                700,
            )?;
            if !success {
                specifications.push((
                    "workflow",
                    "failure_experience",
                    format!("Tool failure: {tool} failed with {summary}"),
                    0.72,
                    vec!["tool".into(), "failure".into(), tool.into()],
                    0.02,
                ));
            } else if [
                "command_exec",
                "str_replace_editor",
                "create_file",
                "delete_file",
                "file_ops",
            ]
            .contains(&tool)
            {
                specifications.push((
                    "workflow",
                    "success_workflow",
                    format!("Successful tool workflow: {tool} completed. {summary}"),
                    0.55,
                    vec!["tool".into(), "success".into(), tool.into()],
                    0.08,
                ));
            }
        }
        "file_diff" => {
            let path = payload["path"].as_str().unwrap_or("");
            let summary = compact(text(payload, "diff", "summary"), 600)?;
            if !path.is_empty() && !summary.is_empty() {
                if event.session_id.is_empty() {
                    return Err("File-diff memory requires its original session identity.".into());
                }
                specifications.push((
                    "session",
                    "fact",
                    format!("File changed during session: {path}. Diff evidence: {summary}"),
                    0.64,
                    vec![
                        "file_diff".into(),
                        path.rsplit('/').next().unwrap_or("").to_lowercase(),
                    ],
                    0.12,
                ));
            }
        }
        "error" | "exception" => {
            let message = compact(text(payload, "message", "error"), 700)?;
            if !message.is_empty() {
                specifications.push((
                    "workflow",
                    "failure_experience",
                    format!("Runtime error experience: {message}"),
                    0.78,
                    vec!["error".into(), "failure".into()],
                    0.02,
                ));
            }
        }
        "explicit_feedback" | "implicit_feedback" => {
            let feedback = compact(text(payload, "feedback", "content"), 900)?;
            if !feedback.is_empty() {
                specifications.push((
                    "project",
                    "feedback",
                    format!("User feedback: {feedback}"),
                    0.82,
                    vec!["feedback".into()],
                    0.02,
                ));
            }
        }
        _ => {}
    }
    specifications.into_iter().map(|(scope,kind,content,confidence,tags,decay)| {
        let mut item = MemoryItem::new(&compact(&content,1200)?,kind,if event.actor.is_empty() {&event.event_type} else {&event.actor},"inferred_from_event")?;
        item.id = format!("mem_{}",uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID,format!("{}:{}:{scope}:{kind}",event.workspace_id,event.id).as_bytes()).simple());
        item.scope = scope.into();
        item.confidence = confidence;
        item.tags = tags.into_iter().filter(|tag|!tag.is_empty()).collect();
        item.decay = decay;
        item.evidence = vec![json!({"event_id":event.id,"event_type":event.event_type,"timestamp":event.timestamp})];
        item.source_event_ids = vec![event.id.clone()];
        item.metadata.insert("workspace_id".into(),json!(event.workspace_id));
        if !event.session_id.is_empty() { item.metadata.insert("session_id".into(),json!(event.session_id)); }
        item.valid_from = event.timestamp.clone();
        Ok(item)
    }).collect()
}

fn legacy_tail(
    path: &Path,
    limit: usize,
    owner: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<MemoryEvent>> {
    let mut file = fs::File::open(path)?;
    let mut position = file.seek(SeekFrom::End(0))?;
    let mut pending = Vec::new();
    let mut events = Vec::new();
    while position > 0 && events.len() < limit {
        check(cancelled)?;
        let size = position.min(65_536) as usize;
        position -= size as u64;
        file.seek(SeekFrom::Start(position))?;
        let mut bytes = vec![0; size];
        file.read_exact(&mut bytes)?;
        bytes.extend_from_slice(&pending);
        let mut lines = bytes
            .split(|byte| *byte == b'\n')
            .map(Vec::from)
            .collect::<Vec<_>>();
        pending = lines.remove(0);
        if position == 0 {
            lines.insert(0, std::mem::take(&mut pending));
        }
        for line in lines
            .into_iter()
            .rev()
            .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        {
            check(cancelled)?;
            let event: MemoryEvent = serde_json::from_slice(&line).map_err(|_|"Legacy event tail contains an invalid record; consolidation is blocked and original preserved.")?;
            event.validate(owner)?;
            events.push(event);
            if events.len() >= limit {
                break;
            }
        }
    }
    Ok(events)
}
