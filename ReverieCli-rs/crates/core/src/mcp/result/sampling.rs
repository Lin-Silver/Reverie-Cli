use super::{assistant_visible, format_call_result, kind};
use serde_json::{Value, json};

/// Project validated sampling content into transient model input only.
/// The caller owns protocol validation, prompt/response approval and model choice.
pub(crate) fn sampling_content(content: &Value, transport: &str) -> crate::Result<Vec<Value>> {
    let items = match content {
        Value::Array(items) => items.as_slice(),
        Value::Object(_) => std::slice::from_ref(content),
        _ => return Err("Sampling content must be a content block or an array.".into()),
    };
    let mut parts = Vec::new();
    for item in items {
        if !item.is_object() {
            return Err("Sampling content contains an invalid content block.".into());
        }
        if !assistant_visible(item) {
            continue;
        }
        match kind(item).as_str() {
            "text" => {
                let text = item["text"].as_str().ok_or("Sampling text is required.")?;
                parts.push(json!({"type":"text","text":text}));
            }
            "audio" if transport != "openai-chat" => {
                return Err("The selected model transport does not accept sampling audio.".into());
            }
            "image" | "audio" => {
                let formatted = format_call_result(&json!({"content":[item]}));
                if formatted.message_content.len() != 1
                    || !matches!(
                        formatted.message_content[0]["type"].as_str(),
                        Some("image_url" | "input_audio")
                    )
                {
                    return Err(
                        "Sampling media is invalid, oversized or unsupported by the model mapper."
                            .into(),
                    );
                }
                parts.extend(formatted.message_content);
            }
            _ => return Err("Sampling content has an unsupported block type.".into()),
        }
    }
    Ok(parts)
}

#[cfg(test)]
mod tests;
