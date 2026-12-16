use crate::Result;
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

static PATTERNS: OnceLock<Result<Vec<Regex>>> = OnceLock::new();

pub(super) fn redact(value: &str) -> Result<String> {
    let patterns = PATTERNS.get_or_init(|| {
        [
            r"(?i)\b(?:sk-|ms-|nvapi-)[A-Za-z0-9_\-]{16,}\b",
            r"(?i)\bgh[pousr]_[A-Za-z0-9_]{20,}\b",
            r"(?i)\bbearer\s+[A-Za-z0-9._\-]{12,}",
            r#"(?i)\b(?:api[_-]?key|access[_-]?token|token|secret|password)\s*[:=]\s*['"]?[^'"\s,;]{8,}"#,
            r"(?i)\b[A-Z]:\\Users\\[^\\\s]+",
            r"(?i)/(?:home|Users)/[^/\s]+",
        ].into_iter().map(|pattern| Regex::new(pattern).map_err(Into::into)).collect()
    }).as_ref().map_err(|error| error.to_string())?;
    let mut safe = value.to_owned();
    for pattern in patterns {
        safe = pattern.replace_all(&safe, "[REDACTED]").into_owned();
    }
    Ok(safe)
}

pub(super) fn redact_value(value: &mut Value) -> Result<()> {
    match value {
        Value::String(text) => *text = redact(text)?,
        Value::Array(values) => {
            for value in values {
                redact_value(value)?;
            }
        }
        Value::Object(values) => {
            for (key, value) in values.iter_mut() {
                let key = key.to_ascii_lowercase().replace(['-', '_'], "");
                if [
                    "apikey",
                    "accesstoken",
                    "refreshtoken",
                    "token",
                    "secret",
                    "password",
                    "authorization",
                    "proxyauthorization",
                ]
                .contains(&key.as_str())
                    && !value.is_null()
                    && value != ""
                {
                    *value = Value::String("[REDACTED]".into());
                } else {
                    redact_value(value)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}
