use serde_json::{Value, json};
use std::collections::HashMap;

const ANTHROPIC_AUDIO_NOTICE: &str =
    "MCP audio was returned; this provider does not accept audio input.";
const RESPONSES_AUDIO_NOTICE: &str =
    "MCP audio was returned; this Responses transport does not accept audio input.";

/// Add only transient MCP content to a request copy, after every adjacent tool result.
/// `transport` is the canonical name returned by `provider::transport_name`.
pub(super) fn project(
    messages: &[Value],
    contents: &HashMap<String, Vec<Value>>,
    transport: &str,
) -> Vec<Value> {
    let mut request = Vec::with_capacity(messages.len());
    let mut pending_media = Vec::new();
    for message in messages {
        if message["role"] != "tool" && !pending_media.is_empty() {
            request.push(json!({"role":"user","content":std::mem::take(&mut pending_media)}));
        }
        let mut projected = project_saved_result(message);
        if message["role"] == "tool"
            && let Some(id) = message["tool_call_id"].as_str()
            && let Some(parts) = contents.get(id)
        {
            let extra = supplemental_parts(&projected, parts, transport);
            if !extra.is_empty() {
                if transport == "anthropic" {
                    let mut tool_content = Vec::new();
                    if let Some(text) = projected["content"]
                        .as_str()
                        .filter(|text| !text.is_empty())
                    {
                        tool_content.push(json!({"type":"text","text":text}));
                    }
                    tool_content.extend(extra);
                    projected["mcp_message_content"] = json!(tool_content);
                } else {
                    pending_media.push(
                        json!({"type":"text","text":format!("Media returned by tool {id}:")}),
                    );
                    pending_media.extend(extra);
                }
            }
        }
        request.push(projected);
    }
    if !pending_media.is_empty() {
        request.push(json!({"role":"user","content":pending_media}));
    }
    request
}

fn project_saved_result(message: &Value) -> Value {
    let mut projected = message.clone();
    if let Some(filtered) = saved_model_result(message)
        && !message["content"].as_str().is_some_and(|content| {
            serde_json::from_str::<Value>(content).is_ok_and(|original| original == filtered)
        })
    {
        projected["content"] = json!(filtered.to_string());
    }
    projected
}

pub(super) fn saved_model_result(message: &Value) -> Option<Value> {
    // Native MCP aliases and delivery identities are written by the executor.
    // Arbitrary tool output containing data.mcp does not select this projection.
    if message["role"] == "tool"
        && message["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("mcp_"))
        && message["tool_call_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
        && let Some(content) = message["content"].as_str()
        && let Ok(report) = serde_json::from_str::<Value>(content)
        && ["server_id", "generation"].iter().all(|field| {
            report["data"][field]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        })
        && report["data"]["delivery"] == "completed"
    {
        return Some(
            crate::mcp::model_projection::project_saved_tool_result(&report).unwrap_or(report),
        );
    }
    None
}

fn supplemental_parts(message: &Value, parts: &[Value], transport: &str) -> Vec<Value> {
    let raw = message["content"].as_str().unwrap_or("");
    let report = serde_json::from_str::<Value>(raw).ok();
    let output = report
        .as_ref()
        .and_then(|report| report["output"].as_str())
        .unwrap_or(raw);
    let structured = report
        .as_ref()
        .and_then(|report| report["data"]["mcp"].get("structuredContent"));
    parts
        .iter()
        .filter_map(|part| match part["type"].as_str() {
            Some("image_url") => Some(part.clone()),
            Some("input_audio") => match transport {
                "anthropic" => Some(json!({"type":"text","text":ANTHROPIC_AUDIO_NOTICE})),
                "openai-responses" => Some(json!({"type":"text","text":RESPONSES_AUDIO_NOTICE})),
                _ => Some(part.clone()),
            },
            Some("text") => {
                let text = part["text"].as_str().filter(|text| !text.is_empty())?;
                let present = output.contains(text)
                    || raw.contains(text)
                    || structured.is_some_and(|structured| {
                        serde_json::to_string(structured).is_ok_and(|encoded| encoded == text)
                    });
                (!present).then(|| part.clone())
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
