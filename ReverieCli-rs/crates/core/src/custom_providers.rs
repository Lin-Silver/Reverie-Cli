use serde_json::{Value, json};
use std::{collections::HashSet, fs, io, path::Path};

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default().trim()
}

fn field<'a>(value: &'a Value, name: &str) -> &'a str {
    text(&value[name])
}

fn first_text<'a>(value: &'a Value, names: &[&str]) -> &'a str {
    names
        .iter()
        .map(|name| field(value, name))
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

fn slug(raw: &str) -> String {
    let mut result = String::new();
    let mut separator = false;
    for letter in raw.trim().to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            if separator && !result.is_empty() {
                result.push('-');
            }
            result.push(letter);
            separator = false;
        } else {
            separator = true;
        }
    }
    result.truncate(48);
    result
}

pub(crate) fn normalize_format(raw: &str) -> &'static str {
    match raw.trim().to_lowercase().replace('_', "-").as_str() {
        "openai-responses" | "responses" | "openai-response" | "openai-res" => "openai-responses",
        "anthropic" | "claude" | "messages" | "anthropic-messages" => "anthropic",
        "gemini" => "gemini",
        _ => "openai-chat",
    }
}

pub(crate) fn base_url(raw: &str) -> String {
    let mut base = raw.trim().trim_end_matches('/').to_owned();
    if base.is_empty() {
        return base;
    }
    if !base.starts_with("http://") && !base.starts_with("https://") {
        base.insert_str(0, "https://");
    }
    loop {
        let lowered = base.to_ascii_lowercase();
        let suffix = [
            "/chat/completions",
            "/completions",
            "/responses",
            "/messages",
            "/models",
        ]
        .into_iter()
        .find(|suffix| lowered.ends_with(suffix));
        match suffix {
            Some(suffix) => {
                base.truncate(base.len() - suffix.len());
                base.truncate(base.trim_end_matches('/').len());
            }
            None => return base,
        }
    }
}

pub(crate) fn models_url(record: &Value) -> io::Result<String> {
    if !record.is_object() {
        return Err(invalid("Custom provider must be an object"));
    }
    let base = base_url(field(record, "base_url"));
    if base.is_empty() {
        return Ok(base);
    }
    if normalize_format(first_text(record, &["format", "provider"])) == "gemini" {
        let parse = |value: &str| {
            reqwest::Url::parse(value).map_err(|_| invalid("Invalid Gemini model catalog URL"))
        };
        let mut url = parse(&base)?;
        // Only the documented Gemini list parameters are carried into the
        // catalog request. Credentials still come from the existing headers.
        let pagination: Vec<_> = ["pageSize", "pageToken"]
            .into_iter()
            .filter_map(|name| {
                url.query_pairs()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| (name, value.into_owned()))
            })
            .collect();
        url.set_query(None);
        url.set_fragment(None);
        let base = base_url(url.as_str());
        let tail = base.rsplit('/').next().unwrap_or_default();
        let version = tail.strip_prefix('v').unwrap_or_default();
        let major_end = version
            .find(|letter: char| !letter.is_ascii_digit())
            .unwrap_or(version.len());
        let rest = &version[major_end..];
        let numbered_suffix = |suffix: &str| {
            rest.strip_prefix(suffix)
                .is_some_and(|digits| digits.chars().all(|letter| letter.is_ascii_digit()))
        };
        let explicit = major_end > 0
            && (rest.is_empty() || numbered_suffix("beta") || numbered_suffix("alpha"));
        let suffix = if explicit {
            "/models"
        } else {
            "/v1beta/models"
        };
        let mut endpoint = parse(&format!("{base}{suffix}"))?;
        if !pagination.is_empty() {
            endpoint.query_pairs_mut().extend_pairs(pagination);
        }
        return Ok(endpoint.to_string());
    }
    Ok(format!("{base}/models"))
}

fn positive_integer(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|value| value.trim().parse().ok()))
        .filter(|number| *number > 0)
}

fn context_token_limit(value: &Value) -> Option<u64> {
    let number = if let Some(value) = value.as_str() {
        let mut raw = value
            .trim()
            .to_ascii_lowercase()
            .replace([',', '_', ' '], "");
        for suffix in ["tokens", "token", "tok"] {
            if let Some(value) = raw.strip_suffix(suffix) {
                raw = value.to_owned();
                break;
            }
        }
        let multiplier = if raw.ends_with('k') {
            raw.pop();
            1000.0
        } else if raw.ends_with('m') {
            raw.pop();
            1000000.0
        } else {
            1.0
        };
        raw.parse::<f64>().ok()? * multiplier
    } else {
        value.as_f64()?
    };
    (number.is_finite() && number >= 1000.0).then(|| number.min(10000000.0) as u64)
}

fn coerce_bool(value: &Value, default: bool) -> bool {
    if let Some(value) = value.as_bool() {
        return value;
    }
    if let Some(value) = value.as_f64() {
        return value != 0.0;
    }
    match text(value).to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" | "enable" | "enabled" => true,
        "false" | "no" | "off" | "0" | "disable" | "disabled" | "none" => false,
        _ => default,
    }
}

fn reasoning_rank(raw: &str) -> Option<usize> {
    match raw.trim().to_lowercase().replace(' ', "_").as_str() {
        "off" | "none" | "no" | "false" | "disable" | "disabled" | "never" | "hidden" => Some(0),
        "minimal" | "min" | "minimum" | "lowest" | "brief" | "tiny" => Some(1),
        "low" | "short" | "fast" | "quick" => Some(2),
        "medium" | "med" | "default" | "balanced" | "normal" | "standard" | "auto" | "mid" => {
            Some(3)
        }
        "high" | "long" | "deep" | "thorough" => Some(4),
        "xhigh" | "x_high" | "x-high" | "extra_high" | "extra-high" | "very_high" | "very-high"
        | "veryhigh" | "ultra" | "deepest" | "xtreme" => Some(5),
        "max" | "maximum" | "highest" | "full" | "true" | "on" | "yes" | "always" => Some(6),
        _ => None,
    }
}

fn reasoning_effort(value: &Value) -> Option<&'static str> {
    const LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];
    if let Some(value) = value.as_bool() {
        return Some(if value { "max" } else { "off" });
    }
    if let Some(value) = value.as_f64() {
        return Some(if value.trunc() <= 0.0 { "off" } else { "max" });
    }
    let raw = text(value);
    if !raw.is_empty() && raw.bytes().all(|letter| letter.is_ascii_digit()) {
        return Some(if raw.bytes().all(|letter| letter == b'0') {
            "off"
        } else {
            "max"
        });
    }
    reasoning_rank(raw).map(|rank| LEVELS[rank])
}

pub(crate) fn project_record(raw: &Value) -> io::Result<Value> {
    if !raw.is_object() {
        return Err(invalid("Custom provider must be an object"));
    }
    let id = slug(first_text(raw, &["id", "name"]));
    if id.is_empty() {
        return Err(invalid("Custom provider requires an ASCII id or name"));
    }
    let mut record = raw.clone();
    record["id"] = json!(id);
    let name = field(raw, "name");
    record["name"] = json!(if name.is_empty() { &id } else { name });
    record["base_url"] = json!(base_url(field(raw, "base_url")));
    for key in [
        "api_key",
        "api_key_env",
        "selected_model_id",
        "selected_model_display_name",
    ] {
        record[key] = json!(field(raw, key));
    }
    record["format"] = json!(normalize_format(first_text(raw, &["format", "provider"])));
    record["enabled"] = json!(coerce_bool(&raw["enabled"], true));
    record["supports_vision"] = json!(coerce_bool(&raw["supports_vision"], false));
    let mut thinking = coerce_bool(&raw["thinking"], true);
    let mut depth = reasoning_effort(&raw["reasoning_effort"]).unwrap_or("max");
    if !thinking {
        depth = "off";
    } else if depth == "off" {
        thinking = false;
    }
    record["thinking"] = json!(thinking);
    record["reasoning_effort"] = json!(depth);
    for (key, default) in [
        ("max_context_tokens", 128000),
        ("max_tokens", 16384),
        ("timeout", 60),
    ] {
        record[key] = json!(positive_integer(&raw[key]).unwrap_or(default));
    }
    let mut limits = serde_json::Map::new();
    if let Some(raw_limits) = raw["model_context_limits"].as_object() {
        for (key, value) in raw_limits {
            let key = key.trim().to_lowercase();
            if !key.is_empty()
                && let Some(limit) = context_token_limit(value)
            {
                limits.insert(key, json!(limit));
            }
        }
    }
    record["model_context_limits"] = Value::Object(limits);
    let mut headers = serde_json::Map::new();
    if let Some(raw_headers) = raw["custom_headers"].as_object() {
        for (key, value) in raw_headers {
            let key = key.trim();
            let value = text(value);
            if !key.is_empty() && !value.is_empty() {
                headers.insert(key.to_owned(), json!(value));
            }
        }
    }
    record["custom_headers"] = Value::Object(headers);
    if let Some(catalog) = raw["model_catalog"].as_object() {
        let current = catalog::connection_key(&record)?;
        let saved = catalog.get("connection_key").or_else(|| catalog.get("key"));
        record["models"] = if saved.and_then(Value::as_str) == Some(current.as_str()) {
            catalog
                .get("models")
                .filter(|models| models.is_array())
                .cloned()
                .unwrap_or_else(|| json!([]))
        } else {
            json!([])
        };
    } else if !raw["models"].is_array() {
        record["models"] = json!([]);
    }
    let synced = raw["models_synced_at"]
        .as_f64()
        .or_else(|| {
            raw["models_synced_at"]
                .as_str()
                .and_then(|value| value.trim().parse::<f64>().ok())
        })
        .filter(|number| number.is_finite() && *number > 0.0)
        .unwrap_or(0.0);
    record["models_synced_at"] = json!(synced);
    Ok(record)
}

pub(crate) fn project_section(raw: &Value) -> io::Result<Value> {
    if !raw.is_object() {
        return Err(invalid("Custom provider section must be an object"));
    }
    let mut providers = Vec::new();
    match raw.get("providers") {
        None => {}
        Some(Value::Array(rows)) => {
            for row in rows {
                providers.push(project_record(row)?);
            }
        }
        Some(Value::Object(rows)) => {
            for (key, row) in rows {
                if !row.is_object() {
                    return Err(invalid("Custom provider mapping value must be an object"));
                }
                let mut row = row.clone();
                if field(&row, "id").is_empty() {
                    row["id"] = json!(key);
                }
                providers.push(project_record(&row)?);
            }
        }
        _ => return Err(invalid("Custom providers must be an array or mapping")),
    }
    let mut seen = HashSet::new();
    for row in &providers {
        if !seen.insert(field(row, "id").to_owned()) {
            return Err(invalid("Duplicate normalized custom provider id"));
        }
    }
    let active = slug(field(raw, "active_provider_id"));
    let mut section = raw.clone();
    section["active_provider_id"] = json!(if seen.contains(&active) { &active } else { "" });
    section["providers"] = json!(providers);
    Ok(section)
}

pub(crate) fn find(section: &Value, reference: &str) -> io::Result<Value> {
    let wanted = reference.trim().to_lowercase();
    if wanted.is_empty() {
        return Err(invalid("Custom provider reference is empty"));
    }
    let normalized = slug(&wanted);
    let section = project_section(section)?;
    let rows = section["providers"].as_array().unwrap();
    if let Some(row) = rows
        .iter()
        .find(|row| field(row, "id") == normalized || field(row, "name").to_lowercase() == wanted)
    {
        return Ok(row.clone());
    }
    let matches: Vec<_> = rows
        .iter()
        .filter(|row| {
            !normalized.is_empty()
                && (field(row, "id").starts_with(&normalized)
                    || field(row, "name").to_lowercase().contains(&wanted))
        })
        .collect();
    match matches.as_slice() {
        [row] => Ok((*row).clone()),
        [] => Err(invalid("Custom provider not found")),
        _ => Err(invalid("Custom provider reference is ambiguous")),
    }
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|letter| letter.is_ascii_alphabetic() || letter == '_')
        && chars.all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
}

pub(crate) fn create(section: &Value, payload: &Value) -> io::Result<Value> {
    if !payload.is_object() {
        return Err(invalid("Custom provider inputs must be an object"));
    }
    let name = field(payload, "name");
    let id = slug(name);
    if id.is_empty() {
        return Err(invalid(
            "Custom provider requires a name with an ASCII slug",
        ));
    }
    if [
        "standard",
        "custom",
        "codex",
        "aihubmix",
        "agnes",
        "sensenova",
        "nvidia",
        "modelscope",
        "gemini",
        "opencode",
    ]
    .contains(&id.as_str())
    {
        return Err(invalid("Custom provider name is reserved"));
    }
    let section = project_section(section)?;
    let rows = section["providers"].as_array().unwrap();
    if rows.len() >= 64 {
        return Err(invalid("Custom provider creation limit is 64"));
    }
    if rows.iter().any(|row| field(row, "id") == id) {
        return Err(invalid("Custom provider id already exists"));
    }
    let base = base_url(field(payload, "base_url"));
    if base.is_empty() {
        return Err(invalid("Custom provider base URL is required"));
    }
    let env = field(payload, "api_key_env");
    if !env.is_empty() && !valid_env_name(env) {
        return Err(invalid("Invalid custom provider API key environment name"));
    }
    let key = if env.is_empty() {
        field(payload, "api_key")
    } else {
        ""
    };
    if key.is_empty() && env.is_empty() {
        return Err(invalid(
            "Custom provider API key or environment name is required",
        ));
    }
    let format = payload.get("format").unwrap_or(&payload["provider_format"]);
    project_record(
        &json!({"id":id, "name":name, "base_url":base, "api_key":key,
        "api_key_env":env, "format":normalize_format(text(format))}),
    )
}

pub(crate) fn api_key_with(
    record: &Value,
    mut environment: impl FnMut(&str) -> Option<String>,
) -> (String, Option<String>) {
    let stored = field(record, "api_key");
    if !stored.is_empty() {
        return ("config".to_owned(), Some(stored.to_owned()));
    }
    let explicit = field(record, "api_key_env");
    if !explicit.is_empty()
        && let Some(value) = environment(explicit).filter(|value| !value.trim().is_empty())
    {
        return ("env".to_owned(), Some(value.trim().to_owned()));
    }
    let id = field(record, "id");
    if !id.is_empty() {
        let mut derived = String::new();
        let mut separator = false;
        for letter in id.to_uppercase().chars() {
            if letter.is_ascii_alphanumeric() {
                if separator && !derived.is_empty() {
                    derived.push('_');
                }
                derived.push(letter);
                separator = false;
            } else {
                separator = true;
            }
        }
        if let Some(value) = environment(&format!("REVERIE_{derived}_API_KEY"))
            .filter(|value| !value.trim().is_empty())
        {
            return ("env".to_owned(), Some(value.trim().to_owned()));
        }
    }
    ("none".to_owned(), None)
}

fn capability(raw: &Value, names: &[&str]) -> Option<bool> {
    names
        .iter()
        .find_map(|name| raw["capabilities"][*name].as_bool())
        .or_else(|| names.iter().find_map(|name| raw[*name].as_bool()))
}

fn catalog_reasoning_levels(raw: &Value) -> Vec<String> {
    let candidates = [
        "reasoning_efforts",
        "reasoning_effort",
        "supported_reasoning_efforts",
        "reasoning_levels",
        "thinking_levels",
    ]
    .into_iter()
    .find_map(|key| {
        let value = &raw[key];
        value
            .as_array()
            .filter(|values| !values.is_empty())
            .or_else(|| {
                [
                    "levels",
                    "values",
                    "options",
                    "supported",
                    "efforts",
                    "choices",
                ]
                .into_iter()
                .find_map(|inner| value[inner].as_array().filter(|values| !values.is_empty()))
            })
    });
    let mut levels = Vec::new();
    let mut seen = HashSet::new();
    for value in candidates.into_iter().flatten() {
        let value = text(value);
        if !value.is_empty() && seen.insert(value.to_lowercase()) {
            levels.push(value.to_owned());
        }
    }
    levels.sort_by_key(|level| reasoning_rank(level).unwrap_or(3));
    levels
}

fn catalog_reasoning_default(raw: &Value) -> String {
    let stored = field(raw, "reasoning_default");
    if !stored.is_empty() {
        return stored.to_owned();
    }
    for key in ["reasoning_efforts", "reasoning_effort", "reasoning"] {
        let value = &raw[key];
        let candidate = if value.is_object() {
            first_text(value, &["default", "default_effort", "value", "effort"])
        } else {
            text(value)
        };
        if !candidate.is_empty() {
            return candidate.to_owned();
        }
    }
    String::new()
}

fn infer_vision(raw: &Value, id: &str) -> bool {
    if let Some(vision) = capability(raw, &["vision", "image", "images"]) {
        return vision;
    }
    for value in [
        &raw["input_modalities"],
        &raw["modalities"],
        &raw["supported_input_modalities"],
        &raw["architecture"]["input_modalities"],
    ] {
        if let Some(values) = value.as_array().filter(|values| !values.is_empty()) {
            return values.iter().any(|value| {
                matches!(
                    text(value).to_ascii_lowercase().as_str(),
                    "image" | "vision"
                )
            });
        }
    }
    let lowered = id.to_lowercase();
    [
        "vision",
        "-vl",
        "vl-",
        "omni",
        "gpt-4o",
        "gpt-4.1",
        "gpt-5",
        "claude-3",
        "claude-4",
        "claude-5",
        "claude-opus",
        "claude-sonnet",
        "claude-haiku",
        "gemini",
        "llava",
        "qwen-vl",
        "internvl",
        "pixtral",
    ]
    .into_iter()
    .any(|hint| lowered.contains(hint))
}

pub(crate) fn parse_catalog(payload: &Value) -> io::Result<Vec<Value>> {
    let raw_models = payload
        .as_array()
        .or_else(|| {
            ["data", "models", "results"]
                .into_iter()
                .find_map(|key| payload[key].as_array())
        })
        .ok_or_else(|| invalid("Custom provider model catalog must contain an array"))?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for item in raw_models {
        let raw = if item.is_string() {
            json!({"id":text(item)})
        } else {
            item.clone()
        };
        if !raw.is_object() {
            continue;
        }
        let id = first_text(&raw, &["id", "model", "name"]);
        if id.is_empty() || !seen.insert(id.to_lowercase()) {
            continue;
        }
        let mut model = raw.clone();
        model["id"] = json!(id);
        let display = first_text(&raw, &["display_name", "name"]);
        model["display_name"] = json!(if display.is_empty() { id } else { display });
        for key in ["description", "owned_by"] {
            model[key] = json!(field(&raw, key));
        }
        let source = field(&raw, "catalog_source");
        model["catalog_source"] = json!(if source.is_empty() { "api" } else { source });
        for (destination, aliases) in [
            (
                "context_length",
                &[
                    "context_length",
                    "context_window",
                    "max_context_tokens",
                    "max_input_tokens",
                ][..],
            ),
            (
                "max_output_tokens",
                &["max_output_tokens", "max_output_length", "max_tokens"][..],
            ),
        ] {
            let value = aliases
                .iter()
                .filter_map(|key| raw.get(*key))
                .find(|value| !value.is_null() && **value != json!(0) && **value != json!(""));
            model[destination] = json!(value.and_then(positive_integer));
        }
        let levels = catalog_reasoning_levels(&raw);
        let declared = raw["capabilities"]
            .as_object()
            .and_then(|caps| {
                ["reasoning", "thinking", "reasoning_content"]
                    .into_iter()
                    .find_map(|key| caps.get(key).and_then(Value::as_bool))
            })
            .or_else(|| {
                [
                    "reasoning",
                    "thinking",
                    "supports_reasoning",
                    "supports_thinking",
                ]
                .into_iter()
                .find_map(|key| raw[key].as_bool())
            });
        let features = raw["supported_features"].as_array();
        model["reasoning"] = json!(
            declared
                .or_else(|| features.map(|features| features
                    .iter()
                    .any(|value| matches!(text(value), "reasoning" | "thinking"))))
                .or_else(|| (!levels.is_empty()).then_some(true))
        );
        model["reasoning_levels"] = json!(levels);
        model["reasoning_default"] = json!(catalog_reasoning_default(&raw));
        model["vision"] = json!(infer_vision(&raw, id));
        model["tool_calling"] = json!(
            capability(&raw, &["tools", "tool_calling", "function_calling"])
                .or_else(
                    || features.map(|features| features.iter().any(|value| matches!(
                        text(value),
                        "tools" | "tool_calling" | "function_calling"
                    )))
                )
                .unwrap_or(true)
        );
        models.push(model);
    }
    models.sort_by_cached_key(|model| field(model, "id").to_lowercase());
    Ok(models)
}

pub(crate) fn patch(record: &mut Value, payload: &Value) -> io::Result<bool> {
    if !record.is_object() || !payload.is_object() {
        return Err(invalid(
            "Custom provider record and patch payload must be objects",
        ));
    }
    let edits = payload
        .get("patch")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("Custom provider patch must be an object"))?;
    let supported = [
        "name",
        "base_url",
        "api_key",
        "api_key_env",
        "custom_headers",
        "format",
        "enabled",
        "thinking",
        "reasoning_effort",
    ];
    if edits.keys().any(|key| !supported.contains(&key.as_str())) {
        return Err(invalid("Unsupported custom provider patch field"));
    }
    let mut edits = edits.clone();
    crate::models::preserve_redacted_urls(record, &mut edits, payload);
    let clear = match payload.get("clearFields") {
        None => Vec::new(),
        Some(Value::Array(values))
            if values
                .iter()
                .all(|value| matches!(value.as_str(), Some("api_key" | "custom_headers"))) =>
        {
            values.iter().filter_map(Value::as_str).collect()
        }
        _ => {
            return Err(invalid(
                "Only custom provider api_key and custom_headers fields can be cleared",
            ));
        }
    };
    let mut updated = record.clone();
    let mut refresh = false;
    if let Some(value) = edits.get("custom_headers") {
        let headers = value
            .as_object()
            .ok_or_else(|| invalid("Custom headers must be an object of text values"))?;
        let mut names = std::collections::HashSet::new();
        for (name, value) in headers {
            let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| invalid("Invalid custom header name"))?;
            let text = value
                .as_str()
                .ok_or_else(|| invalid("Custom header values must be text"))?;
            reqwest::header::HeaderValue::from_str(text)
                .map_err(|_| invalid("Invalid custom header value"))?;
            if !names.insert(name) {
                return Err(invalid("Duplicate custom header name"));
            }
        }
        refresh |= updated.get("custom_headers") != Some(value);
        updated["custom_headers"] = value.clone();
    }
    for key in ["name", "base_url", "api_key", "api_key_env", "format"] {
        let Some(value) = edits.get(key) else {
            continue;
        };
        let value = value
            .as_str()
            .ok_or_else(|| invalid("Custom provider text patch field must be a string"))?
            .trim();
        match key {
            "name" => {
                if value.is_empty() {
                    return Err(invalid("Custom provider name cannot be empty"));
                }
                updated[key] = json!(value);
            }
            "base_url" => {
                let base = base_url(value);
                if base.is_empty() {
                    return Err(invalid("Custom provider base URL is required"));
                }
                refresh |= base != base_url(field(record, key));
                updated[key] = json!(base);
            }
            "api_key" if !value.is_empty() => {
                refresh |= value != field(record, key);
                updated[key] = json!(value);
            }
            "api_key_env" => {
                if !value.is_empty() && !valid_env_name(value) {
                    return Err(invalid("Invalid custom provider API key environment name"));
                }
                refresh |= value != field(record, key);
                updated[key] = json!(value);
                if !value.is_empty() {
                    updated["api_key"] = json!("");
                }
            }
            "format" => {
                let format = normalize_format(value);
                refresh |= format != normalize_format(field(record, key));
                updated[key] = json!(format);
            }
            _ => {}
        }
    }
    if let Some(value) = edits.get("enabled") {
        updated["enabled"] = json!(coerce_bool(value, true));
    }
    if let Some(value) = edits.get("thinking") {
        let thinking = coerce_bool(value, true);
        updated["thinking"] = json!(thinking);
        if !thinking {
            updated["reasoning_effort"] = json!("off");
        } else if reasoning_effort(&updated["reasoning_effort"]) == Some("off") {
            updated["reasoning_effort"] = json!("max");
        }
    }
    if let Some(value) = edits.get("reasoning_effort") {
        let depth = reasoning_effort(value)
            .ok_or_else(|| invalid("Unsupported custom provider reasoning depth"))?;
        updated["reasoning_effort"] = json!(depth);
        if !edits.contains_key("thinking") {
            updated["thinking"] = json!(depth != "off");
        }
    }
    if edits.contains_key("thinking") || edits.contains_key("reasoning_effort") {
        if !coerce_bool(&updated["thinking"], true) {
            updated["reasoning_effort"] = json!("off");
        } else if reasoning_effort(&updated["reasoning_effort"]) == Some("off") {
            updated["thinking"] = json!(false);
        }
    }
    if clear.contains(&"api_key") {
        updated["api_key"] = json!("");
    }
    if clear.contains(&"custom_headers") {
        refresh |= updated["custom_headers"]
            .as_object()
            .is_some_and(|headers| !headers.is_empty());
        updated["custom_headers"] = json!({});
    }
    *record = updated;
    Ok(refresh)
}

fn validate_profile_filename(filename: &str) -> io::Result<()> {
    if filename.is_empty()
        || filename
            .chars()
            .any(|letter| letter.is_control() || "<>:\"/\\|?*".contains(letter))
        || !filename.to_ascii_lowercase().ends_with(".json")
    {
        return Err(invalid(
            "Custom provider profile requires a flat JSON filename",
        ));
    }
    let stem = &filename[..filename.len() - 5];
    if stem.trim_matches([' ', '.']).is_empty() {
        return Err(invalid("Custom provider profile filename has no basename"));
    }
    let device = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches([' ', '.'])
        .to_uppercase();
    let numbered_device = ["COM", "LPT"].into_iter().any(|prefix| {
        device.strip_prefix(prefix).is_some_and(|number| {
            matches!(
                number,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) || numbered_device {
        return Err(invalid(
            "Custom provider profile filename is a reserved device name",
        ));
    }
    Ok(())
}

fn reject_profile_links(path: &Path) -> io::Result<()> {
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        let metadata = fs::symlink_metadata(ancestor)?;
        #[cfg(windows)]
        let reparse = {
            use std::os::windows::fs::MetadataExt;
            metadata.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let reparse = false;
        if metadata.file_type().is_symlink() || reparse {
            return Err(invalid(
                "Custom provider profile path contains a link or reparse point",
            ));
        }
    }
    Ok(())
}

fn read_profile(root: &Path, reference: &Value, provider_id: &str) -> io::Result<Value> {
    let filename = reference
        .as_str()
        .ok_or_else(|| invalid("Custom provider profile reference must be a string"))?;
    validate_profile_filename(filename)?;
    let path = root.join(filename);
    reject_profile_links(&path)?;
    if !fs::metadata(&path)?.is_file() {
        return Err(invalid("Custom provider profile must be a regular file"));
    }
    let bytes = fs::read(&path)?;
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let profile: Value = serde_json::from_slice(bytes)
        .map_err(|_| invalid("Custom provider profile contains invalid JSON"))?;
    if !profile.is_object()
        || profile.get("provider_id").and_then(Value::as_str) != Some(provider_id)
        || profile
            .get("id")
            .is_some_and(|id| id.as_str() != Some(provider_id))
        || !profile["models"].is_array()
    {
        return Err(invalid(
            "Custom provider profile identity or inventory does not match its reference",
        ));
    }
    Ok(profile)
}

/// Resolve the three storage layouts into memory, leaving every source file intact.
pub(crate) fn hydrate(index: &Path, legacy_root: &Path, config: &mut Value) -> io::Result<()> {
    if !config.is_object() {
        return Err(invalid("Custom provider config root must be an object"));
    }
    let Some(raw) = config
        .get("custom_providers")
        .or_else(|| config.get("customProviders"))
    else {
        return Ok(());
    };
    let mut section = project_section(raw)?;
    let profile_root = index
        .parent()
        .ok_or_else(|| invalid("Custom provider index has no parent"))?
        .join("Providers");
    for row in section["providers"].as_array_mut().unwrap() {
        let id = field(row, "id").to_owned();
        let file_inventory = row.get("profile").is_some() || row.get("catalog_profile").is_some();
        if let Some(reference) = row.get("profile") {
            let profile = read_profile(&profile_root, reference, &id)?;
            row.as_object_mut()
                .unwrap()
                .extend(profile.as_object().unwrap().clone());
        } else if let Some(reference) = row.get("catalog_profile") {
            let profile = read_profile(legacy_root, reference, &id)?;
            row["models"] = profile["models"].clone();
            row["model_context_limits"] = profile
                .get("model_context_limits")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if let Some(connection) = profile.get("connection_key") {
                if !row["model_catalog"].is_object() {
                    row["model_catalog"] = json!({});
                }
                row["model_catalog"]["connection_key"] = connection.clone();
            }
        }
        if row["model_catalog"].is_object()
            && (file_inventory || row["model_catalog"].get("models").is_none())
        {
            row["model_catalog"]["models"] = row["models"].clone();
        }
        *row = project_record(row)?;
    }
    config["custom_providers"] = section;
    Ok(())
}

#[cfg(test)]
fn test_directory(prefix: &str) -> tempfile::TempDir {
    let root =
        std::env::var_os("REVERIE_TEST_TEMP").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(root)
        .unwrap()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod storage_tests;

#[cfg(test)]
mod regression_tests;

pub(crate) mod catalog;
pub(crate) mod storage;
pub(crate) mod views;

#[cfg(test)]
mod action_tests;
