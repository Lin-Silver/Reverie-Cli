//! Pinned MCP Apps 2026-01-26 / ext-apps 2.0.3, offline host profile.

use crate::Result;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const MCP_APP_SDK_VERSION: &str = "2.0.3";
pub const MCP_APP_PROTOCOL_VERSION: &str = "2026-01-26";
pub const MCP_APP_MIME: &str = "text/html;profile=mcp-app";

#[derive(Debug, Clone)]
pub struct ValidatedUiResource {
    html: String,
    source: Value,
}

impl ValidatedUiResource {
    pub fn html(&self) -> &str {
        &self.html
    }
    pub fn source(&self) -> &Value {
        &self.source
    }
    pub fn bind_tools(&mut self, bindings: &[(String, String)]) -> Result<()> {
        if bindings.len() > 32 {
            return Err("MCP App tool bindings exceed the 32-tool view limit.".into());
        }
        let mut tools = Map::new();
        for (raw, executor) in bindings {
            for name in [raw, executor] {
                if name.trim().is_empty() || name.len() > 128 || name.chars().any(char::is_control)
                {
                    return Err("MCP App tool binding has an invalid name.".into());
                }
            }
            if tools.insert(raw.clone(), json!(executor)).is_some() {
                return Err("MCP App tool binding names must be unique.".into());
            }
        }
        self.source["tool_bindings"] = Value::Object(tools);
        self.source.as_object_mut().unwrap().remove("cache_key");
        self.source["cache_key"] = json!(hash(&canonical_json(&self.source)?));
        Ok(())
    }
}

pub fn normalize_tool_ui(tool: &Value) -> Value {
    let empty = Map::new();
    let meta = tool
        .get("_meta")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let ui = match meta.get("ui") {
        None => &empty,
        Some(value) => match value.as_object() {
            Some(object) => object,
            None => return json!({"visibility":[]}),
        },
    };
    let mut normalized = ui.clone();
    let visibility = match ui.get("visibility") {
        None => json!(["model", "app"]),
        Some(Value::Array(items))
            if items
                .iter()
                .all(|item| matches!(item.as_str(), Some("model" | "app"))) =>
        {
            json!(items)
        }
        _ => json!([]),
    };
    let uri = ui
        .get("resourceUri")
        .or_else(|| meta.get("ui/resourceUri"))
        .or_else(|| meta.get("openai/outputTemplate"));
    normalized.insert(
        "resourceUri".into(),
        uri.filter(|value| value.is_string())
            .cloned()
            .unwrap_or(Value::Null),
    );
    normalized.insert("visibility".into(), visibility);
    Value::Object(normalized)
}

pub fn public_mcp_result(result: &Value) -> Value {
    fn strip(value: &Value) -> Value {
        match value {
            Value::Object(object) => Value::Object(
                object
                    .iter()
                    .filter(|(key, _)| key.as_str() != "_meta")
                    .map(|(key, value)| (key.clone(), strip(value)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(strip).collect()),
            _ => value.clone(),
        }
    }
    let mut public = Map::new();
    for name in ["content", "structuredContent", "isError"] {
        if let Some(value) = result.get(name) {
            public.insert(
                name.into(),
                if name == "content" {
                    strip(value)
                } else {
                    value.clone()
                },
            );
        }
    }
    Value::Object(public)
}

pub fn validate_ui_resource(
    result: &Value,
    uri: &str,
    binding: &Value,
) -> Result<ValidatedUiResource> {
    validate_uri(uri)?;
    let contents = result
        .get("contents")
        .and_then(Value::as_array)
        .filter(|items| items.len() == 1)
        .ok_or("This profile requires one self-contained HTML resource.")?;
    let entry = contents[0].as_object().ok_or("Invalid MCP App resource.")?;
    let mime = entry
        .get("mimeType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .split(';')
        .map(|part| part.trim().to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(";");
    if entry.get("uri").and_then(Value::as_str) != Some(uri) || mime != MCP_APP_MIME {
        return Err("MCP App resource URI or MIME does not match its declared template.".into());
    }
    let html = entry
        .get("text")
        .and_then(Value::as_str)
        .filter(|html| !html.is_empty() && html.len() <= 2 * 1024 * 1024)
        .ok_or("MCP App HTML is missing or exceeds 2 MiB.")?;
    let empty = Map::new();
    let meta = match entry.get("_meta") {
        None => &empty,
        Some(value) => value.as_object().ok_or("Invalid UI resource metadata.")?,
    };
    let ui = match meta.get("ui") {
        None => &empty,
        Some(value) => value.as_object().ok_or("Invalid UI resource metadata.")?,
    };
    let csp = match ui.get("csp") {
        None => &empty,
        Some(value) => value.as_object().ok_or("Invalid UI CSP.")?,
    };
    let permissions = match ui.get("permissions") {
        None => &empty,
        Some(value) => value.as_object().ok_or("Invalid UI permissions.")?,
    };
    for (name, domains) in csp {
        if !matches!(
            name.as_str(),
            "connectDomains" | "resourceDomains" | "frameDomains" | "baseUriDomains"
        ) || !domains.as_array().is_some_and(Vec::is_empty)
        {
            return Err("Offline MCP Apps profile does not grant requested CSP origins.".into());
        }
    }
    if !permissions.is_empty() || meta.get("openai/widgetCSP").is_some_and(json_truthy) {
        return Err(
            "Offline MCP Apps profile does not grant requested resource permissions or legacy CSP."
                .into(),
        );
    }
    let mut source = binding
        .as_object()
        .cloned()
        .ok_or("MCP App binding must be an object.")?;
    if !source
        .get("server_name")
        .and_then(Value::as_str)
        .is_some_and(|name| {
            !name.is_empty() && name.len() <= 256 && !name.chars().any(char::is_control)
        })
    {
        return Err("MCP App binding requires a kernel-resolved server identity.".into());
    }
    source.insert("kind".into(), json!("mcp"));
    source.insert("resource_uri".into(), json!(uri));
    source.insert("content_hash".into(), json!(hash(html.as_bytes())));
    source.insert("requested_ui".into(), Value::Object(ui.clone()));
    source.insert("granted_csp".into(), json!({}));
    source.insert("granted_permissions".into(), json!({}));
    source.remove("cache_key");
    let mut source = Value::Object(source);
    source["cache_key"] = json!(hash(&canonical_json(&source)?));
    Ok(ValidatedUiResource {
        html: html.into(),
        source,
    })
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
        Value::String(text) => !text.is_empty(),
        Value::Number(number) => number.as_f64() != Some(0.0),
    }
}

fn validate_uri(uri: &str) -> Result<()> {
    let rest = uri
        .strip_prefix("ui://")
        .ok_or("MCP App resources require an exact ui:// URI.")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.is_empty()
        || authority.contains(['@', '\\', '%', '?', '#'])
        || uri.contains(['?', '#'])
        || uri.len() > 8192
        || uri.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(
            "MCP App resources require an exact ui:// URI without credentials, query, or fragment."
                .into(),
        );
    }
    let mut decoded = Vec::new();
    let mut bytes = path.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes
                .next()
                .and_then(|value| (value as char).to_digit(16))
                .ok_or("Invalid URI escape.")?;
            let low = bytes
                .next()
                .and_then(|value| (value as char).to_digit(16))
                .ok_or("Invalid URI escape.")?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte)
        }
    }
    let decoded = std::str::from_utf8(&decoded)?;
    if decoded.contains('\\')
        || decoded.split('/').any(|part| part == "..")
        || decoded.chars().any(char::is_control)
    {
        return Err("Invalid MCP App resource URI.".into());
    }
    Ok(())
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Python schema-1 receipts use sorted, UTF-8 JSON with the default spaced separators.
pub(crate) fn canonical_json(value: &Value) -> Result<Vec<u8>> {
    fn encode(value: &Value, output: &mut String) -> Result<()> {
        match value {
            Value::Object(object) => {
                output.push('{');
                let mut entries: Vec<_> = object.iter().collect();
                entries.sort_by_key(|(name, _)| *name);
                for (index, (key, value)) in entries.into_iter().enumerate() {
                    if index > 0 {
                        output.push_str(", ");
                    }
                    output.push_str(&serde_json::to_string(key)?);
                    output.push_str(": ");
                    encode(value, output)?;
                }
                output.push('}');
            }
            Value::Array(items) => {
                output.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        output.push_str(", ");
                    }
                    encode(item, output)?;
                }
                output.push(']');
            }
            Value::Number(number) if number.is_f64() => output.push_str(&python_float(
                number.as_f64().ok_or("Invalid JSON number.")?,
            )),
            _ => output.push_str(&serde_json::to_string(value)?),
        }
        Ok(())
    }
    let mut output = String::new();
    encode(value, &mut output)?;
    Ok(output.into_bytes())
}

fn python_float(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let raw = value.abs().to_string();
    let (mantissa, exponent) = raw
        .split_once(['e', 'E'])
        .map(|(m, e)| (m, e.parse::<i32>().unwrap()))
        .unwrap_or((&raw, 0));
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let mut digits: String = mantissa.chars().filter(|ch| *ch != '.').collect();
    let leading = digits.bytes().take_while(|byte| *byte == b'0').count();
    digits.drain(..leading);
    let scientific_exponent = exponent + point - leading as i32 - 1;
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if !(-4..16).contains(&scientific_exponent) {
        let tail = if digits.len() > 1 {
            format!(".{}", &digits[1..])
        } else {
            String::new()
        };
        return format!(
            "{sign}{}{tail}e{}{:02}",
            &digits[..1],
            if scientific_exponent < 0 { "-" } else { "+" },
            scientific_exponent.abs()
        );
    }
    let position = scientific_exponent + 1;
    if position <= 0 {
        format!("{sign}0.{}{}", "0".repeat((-position) as usize), digits)
    } else if position as usize >= digits.len() {
        format!(
            "{sign}{digits}{}.0",
            "0".repeat(position as usize - digits.len())
        )
    } else {
        format!(
            "{sign}{}.{}",
            &digits[..position as usize],
            &digits[position as usize..]
        )
    }
}

#[cfg(test)]
#[path = "mcp_apps/tests.rs"]
mod tests;
