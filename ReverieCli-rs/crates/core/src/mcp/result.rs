use base64::{
    Engine, alphabet,
    engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig},
};
use serde_json::{Value, json};

mod sampling;
pub(crate) use sampling::sampling_content;

const MEDIA_ENCODED_LIMIT: usize = 12 * 1024 * 1024;
const MEDIA_BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

#[derive(Debug)]
pub(crate) struct FormattedCallResult {
    pub output: String,
    /// Request-only content. The host must not persist these inline media parts.
    pub message_content: Vec<Value>,
    pub is_error: bool,
    /// Public result metadata with inline media bytes removed for saved history.
    pub history_result: Value,
}

/// Format an already credential-redacted MCP result using the frozen Python relay contract.
pub(crate) fn format_call_result(result: &Value) -> FormattedCallResult {
    let mut public = without_private_metadata(result);
    if let Some(structured) = result.get("structuredContent") {
        public["structuredContent"] = structured.clone();
    }
    let history_result = without_binary_payloads(&public);
    let Some(object) = public.as_object() else {
        return FormattedCallResult {
            output: match &public {
                Value::Null => String::new(),
                Value::String(text) => text.trim().to_owned(),
                _ => public.to_string(),
            },
            message_content: Vec::new(),
            is_error: false,
            history_result,
        };
    };
    let mut text_parts = Vec::new();
    let mut message_content = Vec::new();
    if let Some(content) = object.get("content").and_then(Value::as_array) {
        for item in content.iter().filter(|item| item.is_object()) {
            let kind = kind(item);
            match kind.as_str() {
                "text" => {
                    let text = item["text"].as_str().unwrap_or("").trim();
                    if !text.is_empty() {
                        text_parts.push(text.to_owned());
                        if assistant_visible(item) {
                            message_content.push(json!({"type":"text","text":text}));
                        }
                    }
                }
                "resource" | "resource_link" => {
                    let resource = if kind == "resource" {
                        &item["resource"]
                    } else {
                        item
                    };
                    if !resource.is_object() {
                        continue;
                    }
                    let uri = resource["uri"].as_str().unwrap_or("").trim();
                    let mime = resource["mimeType"].as_str().unwrap_or("").trim();
                    if !uri.is_empty() {
                        let label = if mime.is_empty() {
                            uri.to_owned()
                        } else {
                            format!("{uri} ({mime})")
                        };
                        text_parts.push(label.clone());
                        if assistant_visible(item) {
                            message_content.push(json!({"type":"text","text":label}));
                        }
                    }
                    if let Some(text) = resource["text"].as_str().filter(|text| !text.is_empty()) {
                        text_parts.push(text.to_owned());
                        if assistant_visible(item) {
                            message_content.push(json!({"type":"text","text":text}));
                        }
                    }
                    if resource["blob"]
                        .as_str()
                        .is_some_and(|blob| !blob.is_empty())
                    {
                        text_parts.push(
                            "Embedded binary resource; read its URI with read_mcp_resource."
                                .to_owned(),
                        );
                    }
                }
                "image" | "audio" => {
                    let mime = item["mimeType"].as_str().unwrap_or("");
                    let label = format!(
                        "MCP {kind} ({})",
                        if mime.is_empty() {
                            "unspecified MIME type"
                        } else {
                            mime
                        }
                    );
                    text_parts.push(label.clone());
                    if !assistant_visible(item) {
                        continue;
                    }
                    let data = item["data"].as_str().filter(|data| {
                        !data.is_empty()
                            && data.len() <= MEDIA_ENCODED_LIMIT
                            && MEDIA_BASE64.decode(data).is_ok()
                    });
                    match (kind.as_str(), mime, data) {
                        ("image", "image/png" | "image/jpeg" | "image/webp" | "image/gif", Some(data)) => {
                            message_content.push(json!({"type":"image_url","image_url":{"url":format!("data:{mime};base64,{data}")}}));
                        }
                        ("audio", "audio/wav" | "audio/x-wav" | "audio/mpeg" | "audio/mp3", Some(data)) => {
                            message_content.push(json!({"type":"input_audio","input_audio":{"data":data,"format":if mime.contains("wav") {"wav"} else {"mp3"}}}));
                        }
                        _ => message_content.push(json!({"type":"text","text":format!("{label}: invalid, oversized or unsupported media payload.")})),
                    }
                }
                _ => text_parts.push(format!(
                    "MCP content: {}",
                    if kind.is_empty() { "unknown" } else { &kind }
                )),
            }
        }
    }
    let structured = object
        .get("structuredContent")
        .filter(|value| !value.is_null());
    let mut output = text_parts.join("\n\n");
    if let Some(structured) = structured {
        if output.is_empty() {
            output = serde_json::to_string_pretty(structured).expect("JSON values serialize");
        }
        message_content.push(json!({"type":"text","text":structured.to_string()}));
    }
    let is_error = object
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if output.is_empty() {
        output = if is_error {
            "MCP tool reported an error."
        } else {
            "MCP tool completed without model-visible content."
        }
        .to_owned();
    }
    FormattedCallResult {
        output,
        message_content,
        is_error,
        history_result,
    }
}

fn kind(item: &Value) -> String {
    item["type"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

pub(super) fn assistant_visible(item: &Value) -> bool {
    item["annotations"].get("audience").is_none_or(|audience| {
        audience
            .as_array()
            .is_some_and(|audience| audience.iter().any(|role| role == "assistant"))
    })
}

fn without_private_metadata(value: &Value) -> Value {
    match value {
        Value::Object(entries) => Value::Object(
            entries
                .iter()
                .filter(|(key, _)| key.as_str() != "_meta")
                .map(|(key, value)| (key.clone(), without_private_metadata(value)))
                .collect(),
        ),
        Value::Array(entries) => {
            Value::Array(entries.iter().map(without_private_metadata).collect())
        }
        _ => value.clone(),
    }
}

fn without_binary_payloads(value: &Value) -> Value {
    let mut history = value.clone();
    if let Some(content) = history.get_mut("content").and_then(Value::as_array_mut) {
        for item in content {
            match kind(item).as_str() {
                "image" | "audio" => {
                    item.as_object_mut().unwrap().remove("data");
                }
                "resource" => {
                    if let Some(resource) = item.get_mut("resource").and_then(Value::as_object_mut)
                    {
                        resource.remove("blob");
                    }
                }
                _ => {}
            }
        }
    }
    history
}

#[cfg(test)]
mod tests;
