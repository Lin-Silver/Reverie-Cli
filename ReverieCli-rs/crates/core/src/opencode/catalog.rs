use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn parse(payload: &Value, base: &str) -> crate::Result<Vec<Value>> {
    let rows = payload
        .as_array()
        .or_else(|| {
            ["data", "models", "results"]
                .iter()
                .find_map(|key| payload[*key].as_array())
        })
        .ok_or("OpenCode API response has no model list.")?;
    let mut result = BTreeMap::new();
    for raw in rows {
        let id = raw
            .as_str()
            .or_else(|| raw["id"].as_str())
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or("OpenCode API contains a model without an ID.")?;
        if result.contains_key(id) {
            return Err("OpenCode API contains duplicate model IDs.".into());
        }
        let api = raw["recommended_api"]
            .as_str()
            .or(raw["api_type"].as_str())
            .or(raw["provider"].as_str())
            .unwrap_or("");
        let (transport, endpoint) = match api {
            "chat-completions" | "openai-chat" => ("openai-chat", "/chat/completions"),
            "responses" | "openai-responses" => ("openai-responses", "/responses"),
            "messages" | "anthropic" | "anthropic-messages" => ("anthropic", "/messages"),
            "generate-content" | "gemini" => ("gemini", ""),
            _ => ("", ""),
        };
        let context = raw["limit"]["context"]
            .as_u64()
            .or(raw["context_length"].as_u64())
            .filter(|n| *n > 0);
        let output = raw["limit"]["output"]
            .as_u64()
            .or(raw["max_output_tokens"].as_u64())
            .filter(|n| *n > 0);
        let tools = raw["capabilities"]["tools"]["supported"]
            .as_bool()
            .or(raw["tool_calling"].as_bool());
        let input = raw["modalities"]["input"]
            .as_array()
            .or(raw["input_modalities"].as_array());
        let modalities: Vec<&str> = ["image", "video"]
            .into_iter()
            .filter(|kind| {
                input.is_some_and(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|value| value == *kind || value.starts_with(&format!("{kind}/")))
                })
            })
            .collect();
        let address = raw["api"][api]["base_url"]
            .as_str()
            .or(raw["base_url"].as_str())
            .unwrap_or(base)
            .trim_end_matches('/');
        let mut reasons = Vec::new();
        if transport.is_empty() {
            reasons.push("Unsupported or unspecified API protocol");
        }
        if context.is_none() {
            reasons.push("API did not specify context capacity");
        }
        if output.is_none() {
            reasons.push("API did not specify output limit");
        }
        if tools.is_none() {
            reasons.push("API did not specify tool capability");
        }
        if input.is_none() {
            reasons.push("API did not specify input modalities");
        } else if !input.is_some_and(|items| {
            items.iter().all(Value::is_string)
                && items.iter().any(|item| {
                    item.as_str()
                        .is_some_and(|s| s == "text" || s.starts_with("text/"))
                })
        }) {
            reasons.push("API did not declare supported text input");
        }
        if !super::valid_url(address) {
            reasons.push("API returned an invalid inference URL");
        }
        if raw["type"]
            .as_str()
            .is_some_and(|kind| !matches!(kind, "chat" | "language"))
        {
            reasons.push("This model type is unavailable for conversation generation");
        }
        let effort = raw["capabilities"]["reasoning"]["effort"].as_array();
        let thinking = raw["capabilities"]["reasoning"]["supported"]
            .as_bool()
            .or(raw["thinking"].as_bool());
        let options: Vec<_> = effort
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|value| json!({"id":value,"label":value,"description":""}))
            .collect();
        let control = if !options.is_empty() {
            "effort"
        } else if thinking == Some(true) {
            "fixed"
        } else {
            "none"
        };
        result.insert(id.to_owned(), json!({
            "id":id,"display_name":raw["name"].as_str().or(raw["display_name"].as_str()).unwrap_or(id),
            "description":raw["description"].as_str().unwrap_or(""),
            "transport":transport,"api_type":api,"base_url":address,"endpoint":endpoint,
            "context_length":context,"max_output_tokens":output,
            "tool_calling":tools,"vision":input.map(|_|!modalities.is_empty()),
            "vision_modalities":modalities,"thinking":thinking,
            "reasoning":{"control":control,"options":options,"value":""},
            "selectable":reasons.is_empty(),"unavailable_reason":reasons.join("; "),
            "metadata_source":"api"
        }));
    }
    Ok(result.into_values().collect())
}
