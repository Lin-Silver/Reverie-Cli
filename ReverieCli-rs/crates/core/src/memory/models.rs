use crate::Result;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};

pub const MEMORY_TYPES: &[&str] = &[
    "instruction",
    "fact",
    "decision",
    "goal",
    "commitment",
    "preference",
    "relationship",
    "context",
    "event",
    "learning",
    "observation",
    "artifact",
    "error",
    "project_decision",
    "failure_experience",
    "success_workflow",
    "procedure",
    "user_correction",
    "tool_guidance",
    "retrieval_ranking",
    "prompt_digest",
    "feedback",
];

pub(super) fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true)
}

pub(super) fn time(value: &str) -> Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(value)?.with_timezone(&Utc))
}

pub(super) fn memory_type(value: &str) -> Result<String> {
    let normalized = value.trim().to_lowercase().replace('-', "_");
    let normalized = match normalized.as_str() {
        "decision" => "project_decision",
        "failure" => "failure_experience",
        "success" | "workflow" => "success_workflow",
        "correction" => "user_correction",
        "guidance" => "tool_guidance",
        other => other,
    };
    if !MEMORY_TYPES.contains(&normalized) {
        return Err("Unsupported project memory type.".into());
    }
    Ok(normalized.into())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MemoryItem {
    pub id: String,
    pub scope: String,
    #[serde(rename = "type", alias = "memory_type")]
    pub memory_type: String,
    pub content: String,
    pub evidence: Vec<Value>,
    pub confidence: f64,
    pub tags: Vec<String>,
    pub decay: f64,
    pub created_at: String,
    pub updated_at: String,
    pub source_event_ids: Vec<String>,
    pub status: String,
    pub metadata: Map<String, Value>,
    pub provenance: String,
    pub source: String,
    pub version: u64,
    pub supersedes: Vec<String>,
    pub superseded_by: String,
    pub valid_from: String,
    pub valid_to: String,
    pub last_accessed_at: String,
    pub access_count: u64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for MemoryItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            scope: "project".into(),
            memory_type: "fact".into(),
            content: String::new(),
            evidence: vec![],
            confidence: 0.5,
            tags: vec![],
            decay: 0.02,
            created_at: String::new(),
            updated_at: String::new(),
            source_event_ids: vec![],
            status: "active".into(),
            metadata: Map::new(),
            provenance: "observed".into(),
            source: String::new(),
            version: 1,
            supersedes: vec![],
            superseded_by: String::new(),
            valid_from: String::new(),
            valid_to: String::new(),
            last_accessed_at: String::new(),
            access_count: 0,
            extra: Map::new(),
        }
    }
}

impl MemoryItem {
    pub fn new(content: &str, kind: &str, source: &str, provenance: &str) -> Result<Self> {
        let item = Self {
            id: format!("mem_{}", uuid::Uuid::new_v4().simple()),
            content: content.into(),
            memory_type: memory_type(kind)?,
            source: source.into(),
            provenance: provenance.into(),
            created_at: now(),
            updated_at: now(),
            valid_from: now(),
            ..Self::default()
        };
        item.validate()?;
        Ok(item)
    }

    pub(super) fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() || self.content.trim().is_empty() || self.version == 0 {
            return Err("Memory requires an id, content and positive version.".into());
        }
        if !["project", "session", "workflow", "procedural"].contains(&self.scope.as_str()) {
            return Err("Unsupported ordinary project memory scope.".into());
        }
        memory_type(&self.memory_type)?;
        if !["active", "superseded", "deleted"].contains(&self.status.as_str()) {
            return Err("Unsupported memory status.".into());
        }
        if !self.confidence.is_finite()
            || !(0.0..=1.0).contains(&self.confidence)
            || !self.decay.is_finite()
            || !(0.0..=1.0).contains(&self.decay)
        {
            return Err("Memory confidence and decay must be finite values from 0 to 1.".into());
        }
        for value in [
            &self.created_at,
            &self.updated_at,
            &self.valid_from,
            &self.valid_to,
            &self.last_accessed_at,
        ] {
            if !value.is_empty() {
                time(value)?;
            }
        }
        // Cancelling a scheduled record before its start yields an empty historical
        // interval. Preserve that lifecycle event without making the whole store unreadable.
        if self.status == "active"
            && !self.valid_from.is_empty()
            && !self.valid_to.is_empty()
            && time(&self.valid_from)? >= time(&self.valid_to)?
        {
            return Err("Memory validity interval must be increasing.".into());
        }
        Ok(())
    }

    pub(super) fn is_open_at(&self, timestamp: &str) -> Result<bool> {
        let at = time(timestamp)?;
        Ok(self.valid_to.is_empty()
            && (self.created_at.is_empty() || time(&self.created_at)? <= at)
            && (self.valid_from.is_empty() || time(&self.valid_from)? <= at))
    }

    pub(super) fn can_reconfirm(&self, incoming: &Self) -> bool {
        self.content == incoming.content
            && self.scope == incoming.scope
            && self.memory_type == incoming.memory_type
            && (self.scope != "session"
                || self.metadata.get("session_id") == incoming.metadata.get("session_id"))
            && self.tags == incoming.tags
            && self.confidence == incoming.confidence
            && self.metadata.get("topic") == incoming.metadata.get("topic")
            && self.supersedes.is_empty()
            && !self.valid_from.is_empty()
            && self.evidence.first().is_some_and(|link| {
                link["event_type"] == "memory_remembered"
                    && self
                        .source_event_ids
                        .first()
                        .is_some_and(|id| link["event_id"] == id.as_str())
            })
    }

    pub(super) fn retain_confirmations_at(&mut self, at: &DateTime<Utc>) {
        let mut later = std::collections::BTreeSet::new();
        self.evidence.retain(|link| {
            if link["event_type"] == "memory_remembered"
                && let Some(id) = link["event_id"].as_str()
                && let Some(date) = link["reconfirmed_at"].as_str()
                && time(date).is_ok_and(|date| date > *at)
            {
                later.insert(id.to_owned());
                return false;
            }
            true
        });
        self.source_event_ids.retain(|id| !later.contains(id));
    }

    pub(super) fn fingerprint(&self) -> String {
        let normalized = self
            .content
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let mut parts = vec![self.scope.as_str(), self.memory_type.as_str(), &normalized];
        if self.scope == "session" {
            parts.push(
                self.metadata
                    .get("session_id")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
        }
        super::hex(&Sha1::digest(parts.join("\n").as_bytes())[..12])
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryFilter {
    pub scope: String,
    pub memory_type: String,
    pub session_id: String,
    pub min_confidence: f64,
    pub as_of: String,
    pub changed_since: String,
    pub include_deleted: bool,
    pub limit: Option<usize>,
}

impl MemoryFilter {
    pub(super) fn validate(&self) -> Result<()> {
        if !self.scope.is_empty()
            && !["project", "session", "workflow", "procedural"].contains(&self.scope.as_str())
        {
            return Err("Unsupported project memory scope filter.".into());
        }
        if !self.memory_type.is_empty() {
            memory_type(&self.memory_type)?;
        }
        if !self.min_confidence.is_finite() || !(0.0..=1.0).contains(&self.min_confidence) {
            return Err("Memory confidence floor must be from 0 to 1.".into());
        }
        for value in [&self.as_of, &self.changed_since] {
            if !value.is_empty() {
                time(value)?;
            }
        }
        Ok(())
    }

    pub(super) fn includes(&self, item: &MemoryItem, at: &DateTime<Utc>) -> Result<bool> {
        if (!self.scope.is_empty() && item.scope != self.scope)
            || (!self.memory_type.is_empty()
                && memory_type(&item.memory_type)? != memory_type(&self.memory_type)?)
            || item.confidence < self.min_confidence
        {
            return Ok(false);
        }
        // A request with no session identity must never receive session-private records.
        if item.scope == "session"
            && (self.session_id.is_empty()
                || item.metadata.get("session_id").and_then(Value::as_str)
                    != Some(self.session_id.as_str()))
        {
            return Ok(false);
        }
        if self.include_deleted {
            return Ok(true);
        }
        if item.status == "deleted" || (self.as_of.is_empty() && item.status != "active") {
            return Ok(false);
        }
        if (!item.created_at.is_empty() && time(&item.created_at)? > *at)
            || (!item.valid_from.is_empty() && time(&item.valid_from)? > *at)
            || (!item.valid_to.is_empty() && time(&item.valid_to)? <= *at)
            || (!self.changed_since.is_empty()
                && (item.updated_at.is_empty()
                    || time(&item.updated_at)? < time(&self.changed_since)?))
        {
            return Ok(false);
        }
        Ok(true)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemorySearchHit {
    pub item: MemoryItem,
    pub score: f64,
    pub reasons: Vec<String>,
    pub components: std::collections::BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemoryContextPackage {
    pub content: String,
    pub token_estimate: usize,
    pub revision: u64,
    pub legacy_digest: String,
    pub diagnostics: Vec<String>,
    pub memory_ids: Vec<String>,
    pub records: Vec<MemoryItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Remembered {
    pub memory: MemoryItem,
    pub conflicts: Vec<MemoryItem>,
    pub searchable_immediately: bool,
}

/// The frozen Python EventRecord JSON shape. No transcript search or model call is involved.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MemoryEvent {
    pub id: String,
    pub timestamp: String,
    pub event_type: String,
    pub actor: String,
    pub session_id: String,
    pub workspace_id: String,
    pub tags: Vec<String>,
    pub payload: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryEventLink {
    pub event_id: String,
    pub memory_type: String,
    pub scope: String,
    pub memory_id: String,
}

impl MemoryEvent {
    pub fn new(
        event_type: &str,
        payload: Value,
        actor: &str,
        session_id: &str,
        workspace_id: &str,
    ) -> Self {
        Self {
            id: format!("evt_{}", uuid::Uuid::new_v4().simple()),
            timestamp: now(),
            event_type: event_type.trim().to_lowercase(),
            actor: actor.into(),
            session_id: session_id.into(),
            workspace_id: workspace_id.into(),
            tags: vec![],
            payload,
        }
    }

    pub(super) fn validate(&self, expected_owner: &str) -> Result<()> {
        if self.id.is_empty() || self.event_type.is_empty() || !self.payload.is_object() {
            return Err("Memory events require an id, event type and object payload.".into());
        }
        if self.workspace_id != expected_owner {
            return Err("Memory event has a conflicting or unknown project owner.".into());
        }
        time(&self.timestamp)?;
        Ok(())
    }
}
