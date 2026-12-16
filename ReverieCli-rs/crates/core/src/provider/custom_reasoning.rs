use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::sync::{Mutex, OnceLock};

const FIELD_TIERS: [&[&str]; 4] = [
    &[
        "chat_template_kwargs",
        "enable_thinking",
        "clear_thinking",
        "thinking_budget",
        "reasoning_format",
    ],
    &["thinking", "include_reasoning"],
    &["reasoning"],
    &["reasoning_effort"],
];

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Scope {
    provider_id: String,
    model_id: String,
}

impl Scope {
    pub fn for_model(model: &Value) -> Option<Self> {
        if model["model_source"] != "custom" || model["provider"] != "openai-chat" {
            return None;
        }
        let provider_id = model["custom_provider_id"].as_str()?.trim();
        let model_id = model["model"].as_str()?.trim();
        if provider_id.is_empty() || model_id.is_empty() {
            return None;
        }
        Some(Self {
            provider_id: provider_id.to_ascii_lowercase(),
            model_id: model_id.to_lowercase(),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryBoundary {
    // The caller has received a definite HTTP rejection, before reading model
    // output, and still owns the uncancelled request. This never reruns tools.
    BeforeOutput,
    // Output started, cancellation, or uncertain request ownership/side effects.
    Blocked,
}

#[derive(Debug)]
pub struct NarrowedRequest {
    pub body: Value,
    pub dropped_through: u8,
}

#[derive(Default)]
pub struct ReasoningMemory {
    levels: Mutex<HashMap<Scope, u8>>,
}

pub fn process_memory() -> &'static ReasoningMemory {
    static MEMORY: OnceLock<ReasoningMemory> = OnceLock::new();
    MEMORY.get_or_init(ReasoningMemory::default)
}

pub fn rejection_allows_narrowing(status: u16, error_text: &str) -> bool {
    if !(400..500).contains(&status) || status == 429 {
        return false;
    }
    let text = error_text.to_lowercase();
    if FIELD_TIERS
        .iter()
        .flat_map(|fields| fields.iter())
        .any(|field| text.contains(field))
    {
        return true;
    }
    if matches!(status, 400 | 422) {
        return true;
    }
    (text.contains("thinking") || text.contains("extra_body"))
        && [
            "unexpected",
            "unknown",
            "unsupported",
            "not supported",
            "unrecognized",
            "invalid",
            "not permitted",
            "extra field",
            "extra fields",
            "additional propert",
        ]
        .iter()
        .any(|marker| text.contains(marker))
}

fn drop_fields(body: &mut Value, through: u8) {
    if let Some(fields) = body.as_object_mut() {
        for key in FIELD_TIERS
            .iter()
            .take(through as usize)
            .flat_map(|fields| fields.iter())
        {
            fields.remove(*key);
        }
    }
}

impl ReasoningMemory {
    pub fn prepare(&self, scope: &Scope, body: &Value) -> io::Result<Value> {
        let mut prepared = body.clone();
        drop_fields(&mut prepared, self.remembered_level(scope)?);
        Ok(prepared)
    }

    pub fn narrow_after_rejection(
        &self,
        scope: &Scope,
        body: &Value,
        status: u16,
        error_text: &str,
        boundary: RetryBoundary,
    ) -> io::Result<Option<NarrowedRequest>> {
        if boundary != RetryBoundary::BeforeOutput
            || !rejection_allows_narrowing(status, error_text)
        {
            return Ok(None);
        }
        let Some(fields) = body.as_object() else {
            return Ok(None);
        };
        let Some(tier) = FIELD_TIERS
            .iter()
            .position(|keys| keys.iter().any(|key| fields.contains_key(*key)))
        else {
            return Ok(None);
        };
        let through = {
            let mut levels = self
                .levels
                .lock()
                .map_err(|_| io::Error::other("Reasoning memory lock poisoned."))?;
            let level = levels.entry(scope.clone()).or_default();
            *level = (*level).max(tier as u8 + 1);
            *level
        };
        let mut narrowed = body.clone();
        drop_fields(&mut narrowed, through);
        Ok(Some(NarrowedRequest {
            body: narrowed,
            dropped_through: through,
        }))
    }

    pub fn remembered_level(&self, scope: &Scope) -> io::Result<u8> {
        Ok(*self
            .levels
            .lock()
            .map_err(|_| io::Error::other("Reasoning memory lock poisoned."))?
            .get(scope)
            .unwrap_or(&0))
    }

    pub fn forget_provider(&self, provider_id: &str) -> io::Result<()> {
        let id = provider_id.trim().to_ascii_lowercase();
        self.levels
            .lock()
            .map_err(|_| io::Error::other("Reasoning memory lock poisoned."))?
            .retain(|scope, _| scope.provider_id != id);
        Ok(())
    }
}
