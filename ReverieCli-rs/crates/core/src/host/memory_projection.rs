use super::{Result, Run, lock, mcp_content};
use crate::{
    memory::{self, MemoryEvent},
    models,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(super) fn projector(run: &Run) -> Result<memory::EventProjector> {
    let store = run.store.clone();
    let database = lock(&store)?.database_path.canonicalize()?;
    let database = database
        .to_str()
        .ok_or("Memory source database path must be Unicode.")?
        .to_owned();
    Ok(Arc::new(move |event: &MemoryEvent| {
        if !event.id.starts_with("native_") {
            return Ok((!event.payload["tool_name"]
                .as_str()
                .is_some_and(|name| name.starts_with("mcp_")))
            .then(|| event.clone()));
        }
        let (Some(id), Some(digest)) = (
            event.payload["source_record_id"].as_str(),
            event.payload["source_digest"].as_str(),
        ) else {
            return Ok(None);
        };
        let Some(record) = lock(&store)?.memory_source_record(&event.session_id, id)? else {
            return Ok(None);
        };
        if record.digest != digest
            || event.payload["source_sequence"].as_i64() != Some(record.sequence)
        {
            return Ok(None);
        }
        let identity =
            serde_json::to_vec(&(&database, &event.session_id, &record.id, &record.digest))?;
        let expected = format!(
            "native_{}",
            Sha256::digest(identity)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        if event.id != expected {
            return Ok(None);
        }
        let message: Value = serde_json::from_str(&record.payload)?;
        let mut view = event.clone();
        match message["role"].as_str() {
            Some("user") if event.event_type == "user_message" && event.actor == "user" => {
                view.payload["content"] = message
                    .get("raw_prompt")
                    .unwrap_or(&message["content"])
                    .clone();
                view.payload["original_message"] = message;
            }
            Some("tool") if event.event_type == "tool_result" && event.actor == "tool" => {
                if message["name"] != event.payload["tool_name"]
                    || message["tool_call_id"] != event.payload["call_id"]
                {
                    return Ok(None);
                }
                let tool = if message["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("mcp_"))
                {
                    let Some(tool) = mcp_content::saved_model_result(&message) else {
                        return Ok(None);
                    };
                    tool
                } else {
                    message["content"]
                        .as_str()
                        .and_then(|content| serde_json::from_str::<Value>(content).ok())
                        .unwrap_or_else(|| json!({"output":message["content"]}))
                };
                for name in ["success", "output", "error", "status"] {
                    view.payload[name] = tool[name].clone();
                }
                view.payload["delivery"] = tool["data"]["delivery"].clone();
                view.payload["result"] = tool;
            }
            _ => return Ok(None),
        }
        view.payload = models::without_secrets(&view.payload);
        Ok(Some(view))
    }))
}
