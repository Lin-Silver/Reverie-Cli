use crate::Result;
use serde_json::{Map, Value, json};
use std::{env, io, sync::LazyLock};

pub(crate) mod named;

#[cfg(test)]
#[path = "models/opencode_tests.rs"]
mod opencode_tests;

static ENV_NAME: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").unwrap());

pub fn api_key_environment_names() -> Vec<String> {
    let mut names: Vec<_> = env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            let upper = name.to_ascii_uppercase();
            (ENV_NAME.is_match(&name)
                && ["KEY", "TOKEN", "SECRET"]
                    .iter()
                    .any(|part| upper.contains(part))
                && !value.to_str()?.trim().is_empty())
            .then_some(name)
        })
        .collect();
    names.sort_unstable();
    names
}

pub fn normalize_key_edit(model: &mut Map<String, Value>) -> io::Result<()> {
    if let Some(value) = model.get_mut("api_key_env") {
        let name = match value {
            Value::Null => "",
            Value::String(name) => name.trim(),
            _ => {
                return Err(io::Error::other(
                    "API key environment variable must be a name.",
                ));
            }
        };
        if !name.is_empty() && !ENV_NAME.is_match(name) {
            return Err(io::Error::other(
                "Invalid API key environment variable name.",
            ));
        }
        *value = json!(name);
    }
    if model
        .get("api_key_env")
        .and_then(Value::as_str)
        .is_some_and(|name| !name.is_empty())
    {
        model.insert("api_key".into(), json!(""));
    } else if let Some(key) = model.get("api_key") {
        if key.as_str().is_some_and(|key| !key.trim().is_empty()) {
            model.insert("api_key_env".into(), json!(""));
        } else {
            // Desktop edits leave masked keys blank. An explicit clearFields removes the key.
            model.remove("api_key");
        }
    }
    Ok(())
}

pub fn api_key(model: &Value) -> (&'static str, Option<String>) {
    if let Some(literal) = model["api_key"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return ("config", Some(literal.to_owned()));
    }
    let Some(name) = model["api_key_env"].as_str().filter(|s| !s.is_empty()) else {
        return ("none", None);
    };
    let key = env::var(name).ok().filter(|s| !s.trim().is_empty());
    ("env", key)
}

const SETTINGS: &[&str] = &[
    "mode",
    "browser_profile",
    "max_context_tokens",
    "stream_responses",
    "auto_index",
    "thinking_output_style",
    "tool_output_style",
    "thinking_tool",
    "api_compatibility",
    "api_timeout",
    "api_max_retries",
    "api_initial_backoff",
    "api_proxy",
    "security",
    "writer_mode",
    "gamer_mode",
    "atlas_mode",
    "text_to_image",
    "text_to_video",
    "subagents",
    "compaction_message_mode",
    "compaction_message_threshold",
];

pub fn without_secrets(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .filter(|(key, _)| {
                    !matches!(
                        key.to_ascii_lowercase().as_str(),
                        "api_key"
                            | "custom_headers"
                            | "authorization"
                            | "password"
                            | "token"
                            | "access_token"
                            | "refresh_token"
                            | "cookie"
                    )
                })
                .map(|(key, value)| {
                    if key.eq_ignore_ascii_case("api_proxy")
                        && let Some((scheme, authority)) =
                            value.as_str().and_then(|s| s.split_once("://"))
                        && let Some((_, address)) = authority.rsplit_once('@')
                    {
                        return (key.clone(), json!(format!("{scheme}://{address}")));
                    }
                    (key.clone(), without_secrets(value))
                })
                .collect(),
        ),
        Value::Array(items) => json!(items.iter().map(without_secrets).collect::<Vec<_>>()),
        _ => value.clone(),
    }
}

pub(crate) fn public_url(value: &str) -> String {
    let address = value.split(['?', '#']).next().unwrap_or_default();
    let (prefix, rest) = match address.find("://") {
        Some(index) => address.split_at(index + 3),
        None => ("", address),
    };
    let authority_end = rest.find(['/', '\\']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{prefix}{host}{tail}")
}

fn url_field(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "base_url" | "api_url" | "models_url" | "endpoint" | "models_endpoint" | "api_proxy"
    )
}

pub(crate) fn public_view(value: &Value) -> Value {
    fn redact(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    if url_field(key)
                        && let Some(raw) = value.as_str()
                    {
                        *value = json!(public_url(raw));
                    } else {
                        redact(value);
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    redact(item);
                }
            }
            _ => {}
        }
    }
    let mut view = without_secrets(value);
    redact(&mut view);
    view
}

pub(crate) fn preserve_redacted_urls(
    existing: &Value,
    edits: &mut Map<String, Value>,
    payload: &Value,
) {
    for (key, value) in edits {
        if url_field(key)
            && payload["replaceUrlFields"]
                .as_array()
                .is_none_or(|fields| !fields.iter().any(|field| field == key.as_str()))
            && let (Some(raw), Some(submitted)) = (existing[key].as_str(), value.as_str())
            && submitted == public_url(raw)
            && submitted != raw
        {
            *value = json!(raw);
        }
    }
}

pub fn active(config: &Value) -> Option<Value> {
    active_for_execution(config).ok().flatten()
}

pub(crate) fn active_for_execution(config: &Value) -> Result<Option<Value>> {
    Ok(
        match config["active_model_source"].as_str().unwrap_or("standard") {
            "standard" => standard(config).cloned(),
            "modelscope" => crate::modelscope::runtime(&config["modelscope"]),
            "nvidia" => crate::nvidia::runtime(&config["nvidia"]),
            "opencode" => crate::opencode::runtime(&config["opencode"]),
            "custom" => custom_runtime(config)?,
            source if named::supported(source) => named::runtime(config, source)?,
            _ => None,
        },
    )
}

fn custom_runtime(config: &Value) -> io::Result<Option<Value>> {
    let section = crate::custom_providers::project_section(&config["custom_providers"])?;
    let provider_id = section["active_provider_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| io::Error::other("No custom provider is selected."))?;
    let providers = section["providers"].as_array().unwrap();
    let matches: Vec<_> = providers
        .iter()
        .filter(|provider| provider["id"] == provider_id)
        .collect();
    let [provider] = matches.as_slice() else {
        return Err(io::Error::other(
            "Saved custom provider is unavailable or ambiguous.",
        ));
    };
    let provider = *provider;
    if provider["enabled"] == false {
        return Ok(None);
    }
    let model_id = provider["selected_model_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| io::Error::other("No custom provider model is selected."))?;
    let models = provider["models"]
        .as_array()
        .ok_or_else(|| io::Error::other("Custom provider model catalog is missing."))?;
    let selected: Vec<_> = models
        .iter()
        .filter(|model| model["id"] == model_id)
        .collect();
    let [selected] = selected.as_slice() else {
        return Err(io::Error::other(
            "Selected custom provider model is unavailable or ambiguous.",
        ));
    };
    let selected = *selected;
    let (_, key) = crate::custom_providers::api_key_with(provider, |name| env::var(name).ok());
    let Some(key) = key else {
        return Ok(None);
    };
    let context = provider["model_context_limits"]
        .as_object()
        .and_then(|limits| {
            limits.iter().find_map(|(name, value)| {
                name.eq_ignore_ascii_case(model_id)
                    .then(|| positive_limit(value))
                    .flatten()
            })
        })
        .or_else(|| positive_limit(&selected["context_length"]))
        .or_else(|| positive_limit(&provider["max_context_tokens"]))
        .unwrap_or(128000);
    let output = positive_limit(&provider["max_tokens"]).unwrap_or(16384);
    let output = positive_limit(&selected["max_output_tokens"])
        .map_or(output, |model_limit| output.min(model_limit));
    let reasoning = custom_reasoning_level(provider, selected);
    let mut extra = json!({});
    let top_p = 1.0;
    if !reasoning.is_empty() {
        let target = model_id.to_ascii_lowercase();
        extra = json!({"reasoning_effort":reasoning,"reasoning":{"effort":reasoning,"enabled":true,"exclude":false},
            "include_reasoning":true,"enable_thinking":true,"reasoning_format":"parsed",
            "chat_template_kwargs":{"enable_thinking":true,"thinking":true}});
        if target.contains("glm") {
            extra["chat_template_kwargs"]["clear_thinking"] = json!(false);
        }
        let budget = reasoning_budget(reasoning, output);
        if budget > 0 {
            extra["reasoning"]["max_tokens"] = json!(budget);
            extra["thinking_budget"] = json!(budget);
            extra["thinking"] = json!({"type":"enabled","budget_tokens":budget});
        }
        if provider["format"] == "openai-responses" {
            extra = json!({"reasoning":{"effort":reasoning,"summary":"detailed"},
                "include":["reasoning.encrypted_content"]});
        } else if provider["format"] == "anthropic" {
            extra = json!({});
            if budget > 0 {
                extra["thinking"] = json!({"type":"enabled","budget_tokens":budget});
            }
        }
    }
    let transport = crate::provider::transport_name(text(provider, "format"))
        .map_err(|error| io::Error::other(error.to_string()))?;
    let base_url = crate::custom_providers::base_url(text(provider, "base_url"));
    Ok(Some(json!({"model":model_id,
        "model_display_name":selected.get("display_name").and_then(Value::as_str).filter(|name|!name.is_empty()).unwrap_or(model_id),
        "model_source":"custom","custom_provider_id":provider_id,"provider":transport,
        "base_url":base_url,"endpoint":"","api_key":key,"max_tokens":output,
        "max_output_tokens":output,"max_context_tokens":context,"request_timeout":positive_limit(&provider["timeout"]).unwrap_or(60),
        "supports_vision":selected["vision"].as_bool().unwrap_or(provider["supports_vision"]==true),
        "tool_calling":selected["tool_calling"].as_bool().unwrap_or(true),
        "thinking_mode":if reasoning.is_empty(){"false"}else{reasoning},"reasoning_effort":reasoning,
        "temperature":1.0,"top_p":top_p,"extra_body":extra,
        "custom_headers":provider.get("custom_headers").cloned().unwrap_or_else(||json!({}))})))
}

fn positive_limit(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|value| *value > 0)
}

fn custom_reasoning_level(provider: &Value, model: &Value) -> &'static str {
    if provider["thinking"] != true
        || provider["reasoning_effort"] == "off"
        || model["reasoning"] == false
    {
        return "";
    }
    let wanted = match provider["reasoning_effort"].as_str().unwrap_or("max") {
        "minimal" => 1,
        "low" => 2,
        "medium" => 3,
        "high" => 4,
        "xhigh" => 5,
        _ => 6,
    };
    let levels = model["reasoning_levels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|value| {
            let rank = match value.trim().to_ascii_lowercase().as_str() {
                "minimal" | "min" | "low" => 1,
                "medium" | "med" | "normal" => 3,
                "high" => 4,
                "xhigh" | "x-high" | "ultra" => 5,
                "max" | "maximum" => 6,
                _ => return None,
            };
            Some((value, rank))
        })
        .collect::<Vec<_>>();
    if levels.is_empty() {
        return match wanted {
            6 | 4 => "high",
            5 => "xhigh",
            3 => "medium",
            2 => "low",
            _ => "minimal",
        };
    }
    levels
        .iter()
        .filter(|(_, rank)| *rank <= wanted)
        .max_by_key(|(_, rank)| *rank)
        .or_else(|| levels.iter().min_by_key(|(_, rank)| *rank))
        .map(|(value, _)| match value.to_ascii_lowercase().as_str() {
            "minimal" | "min" => "minimal",
            "low" => "low",
            "medium" | "med" | "normal" => "medium",
            "xhigh" | "x-high" | "ultra" => "xhigh",
            "max" | "maximum" => "max",
            _ => "high",
        })
        .unwrap_or("high")
}

fn reasoning_budget(level: &str, output: u64) -> u64 {
    if level.is_empty() || output <= 1024 {
        return 0;
    }
    let share = match level {
        "minimal" => 0.20,
        "low" => 0.35,
        "medium" => 0.55,
        "high" => 0.70,
        _ => 0.80,
    };
    ((output as f64 * share) as u64).min(output - 1024)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

fn standard(config: &Value) -> Option<&Value> {
    config["models"]
        .as_array()?
        .get(config["active_model_index"].as_u64().unwrap_or(0) as usize)
}

// Match Python ModelConfig.from_dict's UUIDv5 for inventories predating profile_id.
// Python's json.dumps uses ", " and escapes non-ASCII characters as UTF-16.
pub(crate) fn fill_profile_ids(items: &mut [Value]) {
    for model in items {
        if !model.is_object()
            || model["profile_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        {
            continue;
        }
        let parts = [
            "provider",
            "base_url",
            "endpoint",
            "model",
            "model_display_name",
        ]
        .map(|key| model[key].to_string());
        let mut name = String::new();
        for ch in format!("[{}]", parts.join(", ")).chars() {
            if ch < '\u{7f}' {
                name.push(ch);
            } else {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    use std::fmt::Write;
                    write!(name, "\\u{unit:04x}").unwrap();
                }
            }
        }
        model["profile_id"] = json!(
            uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, name.as_bytes())
                .simple()
                .to_string()
        );
    }
}

pub(crate) fn profile_index(items: &[Value], id: &Value) -> io::Result<usize> {
    let id = id
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| io::Error::other("Invalid model profile id."))?;
    let mut matches = items
        .iter()
        .enumerate()
        .filter(|(_, model)| model["profile_id"] == id);
    let (index, _) = matches
        .next()
        .ok_or_else(|| io::Error::other("Model profile not found."))?;
    if matches.next().is_some() {
        return Err(io::Error::other("Ambiguous model profile id."));
    }
    Ok(index)
}

pub(crate) fn edit_index(items: &[Value], payload: &Value) -> io::Result<usize> {
    if let Some(id) = payload.get("profileId") {
        return profile_index(items, id);
    }
    payload["index"]
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        .filter(|i| *i < items.len())
        .ok_or_else(|| io::Error::other("Missing or out-of-range model index."))
}

pub(crate) fn selection_index(items: &[Value], name: &str, profile: &Value) -> io::Result<usize> {
    if !profile.is_null() {
        let index = profile_index(items, profile)?;
        if items[index]["model"] == name {
            return Ok(index);
        }
    } else if let Some(index) = items.iter().position(|m| m["model"] == name) {
        return Ok(index);
    }
    Err(io::Error::other("Model not found."))
}

pub fn active_summary(config: &Value) -> Value {
    if let Some(source) = config["active_model_source"]
        .as_str()
        .filter(|source| named::supported(source))
    {
        return named::summary(config, source);
    }
    active(config).map(|model| json!({"id":model["model"],"profile_id":model["profile_id"],"display_name":model.get("model_display_name").unwrap_or(&model["model"]),"provider":model.get("provider").and_then(Value::as_str).unwrap_or("openai-chat")})).unwrap_or(Value::Null)
}

pub fn sources(config: &Value) -> Value {
    let models: Vec<Value> = config["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|model| {
            let mut safe = public_view(model);
            safe["id"] = model["model"].clone();
            safe["context_length"] = model["max_context_tokens"].clone();
            safe["display_name"] = model
                .get("model_display_name")
                .unwrap_or(&model["model"])
                .clone();
            safe["description"] = json!(model["description"].as_str().unwrap_or_default());
            safe["transport"] = json!(model["provider"].as_str().unwrap_or("openai-chat"));
            safe["vision"] = json!(model["supports_vision"].as_bool().unwrap_or(false));
            safe["tool_calling"] = json!(true);
            safe["thinking"] = json!(false);
            let (source, key) = api_key(model);
            safe["api_key_configured"] = json!(key.is_some());
            safe["api_key_source"] = json!(source);
            safe["reasoning"] = json!({"control":"none","options":[],"value":""});
            safe
        })
        .collect();
    let active = active_summary(config);
    let manual = standard(config);
    let mut result = json!({"active_source":config["active_model_source"].as_str().unwrap_or("standard"),"active_model":active,"sources":[{"id":"standard","display_name":"Manual Model","active":config["active_model_source"].as_str().unwrap_or("standard")=="standard","selected_model_id":manual.map(|m|&m["model"]),"selected_profile_id":manual.map(|m|&m["profile_id"]),"selected_reasoning":{"control":"none","options":[],"value":""},"models":models,"config_fields":[],"catalog_live":false},crate::modelscope::source(config),crate::nvidia::source(config),crate::opencode::source(config),crate::custom_providers::views::source(config)]});
    result["sources"].as_array_mut().unwrap().extend(
        crate::named_providers::SOURCE_IDS
            .iter()
            .map(|source| named::view(config, source)),
    );
    public_view(&result)
}

pub fn capture(config: &Value) -> Value {
    capture_with_previous(config, &Value::Null)
}

pub(crate) fn capture_with_previous(config: &Value, previous: &Value) -> Value {
    let source = config["active_model_source"].as_str().unwrap_or("standard");
    let reference = if source == "custom" {
        let provider = config["custom_providers"]["active_provider_id"]
            .as_str()
            .unwrap_or_default();
        let row = config["custom_providers"]["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["id"] == provider);
        json!({ "source":"custom", "model":row.and_then(|row|row["selected_model_id"].as_str()).unwrap_or_default(),
            "profile_id":"", "provider_id":provider })
    } else if source == "modelscope" {
        crate::modelscope::reference(&config["modelscope"])
    } else if source == "nvidia" {
        crate::nvidia::reference(&config["nvidia"])
    } else if source == "opencode" {
        crate::opencode::reference(&config["opencode"])
    } else if named::supported(source) {
        crate::named_providers::session_reference(config, source)
    } else {
        let model = standard(config);
        json!({"source":config["active_model_source"].as_str().unwrap_or("standard"),"model":model.and_then(|m|m["model"].as_str()).unwrap_or_default(),"profile_id":model.and_then(|m|m["profile_id"].as_str()).unwrap_or_default()})
    };
    let settings = Map::from_iter(SETTINGS.iter().filter_map(|key| {
        config
            .get(*key)
            .map(|value| (key.to_string(), without_secrets(value)))
    }));
    let mut settings = without_secrets(&Value::Object(settings))
        .as_object()
        .unwrap()
        .clone();
    settings
        .entry("browser_profile")
        .or_insert_with(|| json!("persistent"));
    settings
        .entry("compaction_message_mode")
        .or_insert_with(|| json!(false));
    settings
        .entry("compaction_message_threshold")
        .or_insert_with(|| json!(95));
    settings
        .entry("thinking_tool")
        .or_insert_with(|| json!(false));
    settings
        .entry("api_compatibility")
        .or_insert_with(|| json!(false));
    settings
        .entry("thinking_output_style")
        .or_insert_with(|| json!("full"));
    let provider_settings = match source {
        "modelscope" => crate::modelscope::session_settings(&config["modelscope"]),
        "nvidia" => crate::nvidia::session_settings(&config["nvidia"]),
        "opencode" => crate::opencode::session_settings(&config["opencode"]),
        "custom" => {
            let provider = reference["provider_id"].as_str().unwrap_or_default();
            let row = config["custom_providers"]["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["id"] == provider);
            custom_session_settings(row.unwrap_or(&Value::Null))
        }
        source if named::supported(source) => {
            crate::named_providers::session_settings(config, source)
        }
        _ => json!({}),
    };
    let pin_source = if previous.get("pinned_skills").is_some() {
        previous
    } else {
        config
    };
    let mut snapshot = json!({"version":1,"model_ref":reference,"settings":settings,"provider_settings":provider_settings,"model_settings":{},"rules":previous.get("rules").cloned().unwrap_or_else(||json!("")),"pinned_skills":pin_source.get("pinned_skills").cloned().unwrap_or_else(||json!([])),"pinned_skill_bindings":pin_source.get("pinned_skill_bindings").cloned().unwrap_or_else(||json!({})),"plugins":previous.get("plugins").cloned().unwrap_or_else(||json!({}))});
    if source == "custom" {
        let mut limits = previous
            .get("custom_context_limits")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let (Some(id), Some(saved)) = (
            previous["model_ref"]["provider_id"].as_str(),
            previous["provider_settings"]["model_context_limits"].as_object(),
        ) && !saved.is_empty()
        {
            limits.insert(id.to_owned(), Value::Object(saved.clone()));
        }
        if let Some(id) = snapshot["model_ref"]["provider_id"].as_str() {
            limits.remove(id);
        }
        if !limits.is_empty() {
            snapshot["custom_context_limits"] = Value::Object(limits);
        }
    }
    snapshot
}

pub fn resolve(defaults: &Value, snapshot: &Value) -> Result<Value> {
    resolve_selection(defaults, snapshot, SelectionUse::Execution)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectionUse {
    Execution,
    State,
    Catalog,
}

pub(super) fn resolve_selection(
    defaults: &Value,
    snapshot: &Value,
    purpose: SelectionUse,
) -> Result<Value> {
    if snapshot["version"] != 1 || !snapshot["settings"].is_object() {
        return Err("Invalid conversation configuration.".into());
    }
    let source = snapshot["model_ref"]["source"]
        .as_str()
        .unwrap_or("standard");
    if !matches!(
        source,
        "standard" | "modelscope" | "nvidia" | "opencode" | "custom"
    ) && !named::supported(source)
    {
        return Err(format!("Provider source {source} has not yet been migrated.").into());
    }
    let mut config = defaults.clone();
    let pins = crate::skills::SkillPins::from_saved(snapshot)?;
    config["pinned_skills"] = json!(pins.names);
    config["pinned_skill_bindings"] = json!(pins.bindings);
    config["active_model_source"] = json!(source);
    let reference = &snapshot["model_ref"];
    if named::supported(source) {
        let cfg = &mut config[source];
        if cfg.is_null() {
            *cfg = json!({});
        }
        if !cfg.is_object() {
            return Err(format!("Invalid {source} configuration.").into());
        }
        apply_provider_settings(source, cfg, &snapshot["provider_settings"]);
        if let Some(id) = reference["model"].as_str().filter(|id| !id.is_empty())
            && let Err(error) = named::choose(source, cfg, id, None)
        {
            if purpose == SelectionUse::Execution {
                return Err(error.into());
            }
            cfg["selected_model_id"] = json!(id);
        }
    } else if source == "custom" {
        apply_custom_selection(&mut config, snapshot, purpose)?;
    } else if matches!(source, "modelscope" | "nvidia" | "opencode") {
        let cfg = &mut config[source];
        if !cfg.is_null() && !cfg.is_object() {
            return Err(format!("Invalid {source} configuration.").into());
        }
        apply_provider_settings(source, cfg, &snapshot["provider_settings"]);
        if source == "opencode" {
            if let Some(id) = reference["model"].as_str() {
                cfg["selected_model_id"] = json!(id);
            }
            if purpose == SelectionUse::Execution && crate::opencode::runtime(cfg).is_none() {
                return Err(crate::opencode::unavailable(cfg).into());
            }
        } else if let Some(id) = reference["model"].as_str().filter(|s| !s.is_empty())
            && let Err(error) = choose_provider(source, cfg, id, None)
            && purpose != SelectionUse::Catalog
        {
            return Err(error.into());
        }
    } else if let Some(model) = reference["model"].as_str().filter(|s| !s.is_empty()) {
        let items = config["models"]
            .as_array()
            .ok_or("Model inventory is missing.")?;
        let matches: Vec<usize> = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let same = match reference["profile_id"].as_str().filter(|id| !id.is_empty()) {
                    Some(id) => item["profile_id"] == id,
                    None => item["model"] == model,
                };
                same.then_some(index)
            })
            .collect();
        let index = match matches.as_slice() {
            [index] => *index,
            _ if purpose == SelectionUse::Execution => {
                return Err("Saved conversation model profile is unavailable or ambiguous.".into());
            }
            // An out-of-range index leaves the catalog visible without selecting a replacement.
            _ => items.len(),
        };
        config["active_model_index"] = json!(index);
    }
    for key in SETTINGS {
        if let Some(value) = snapshot["settings"].get(*key) {
            config[*key] = if *key == "api_proxy" {
                resolve_proxy(&defaults[*key], value)
            } else if matches!(*key, "text_to_image" | "text_to_video") {
                resolve_media_credentials(&defaults[*key], value, key)
            } else {
                value.clone()
            };
        }
    }
    let model_limit = if named::supported(source) {
        let view = named::view(&config, source);
        view["models"]
            .as_array()
            .and_then(|models| {
                models
                    .iter()
                    .find(|model| model["id"] == view["selected_model_id"])
            })
            .and_then(|model| model["context_length"].as_u64())
            .map(|limit| {
                config[source]["max_context_tokens"]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .unwrap_or(limit)
                    .min(limit)
            })
    } else {
        active(&config).and_then(|model| model["max_context_tokens"].as_u64())
    };
    if let Some(limit) = model_limit.filter(|limit| *limit > 0) {
        config["max_context_tokens"] = json!(
            config["max_context_tokens"]
                .as_u64()
                .filter(|n| *n > 0)
                .unwrap_or(limit)
                .min(limit)
        );
    }
    Ok(config)
}

pub(crate) fn resolve_proxy(default: &Value, saved: &Value) -> Value {
    let saved_address = without_secrets(&json!({"api_proxy":saved}))["api_proxy"].clone();
    let default_address = without_secrets(&json!({"api_proxy":default}))["api_proxy"].clone();
    if saved_address == default_address {
        default.clone()
    } else {
        saved_address
    }
}

fn resolve_media_credentials(default: &Value, saved: &Value, section: &str) -> Value {
    fn restore(default: &Value, saved: &mut Value) {
        if !saved.is_object()
            || !default.is_object()
            || saved["base_url"] != default["base_url"]
            || saved["api_url"] != default["api_url"]
            || saved["api_format"].as_str().unwrap_or("openai")
                != default["api_format"].as_str().unwrap_or("openai")
            || saved["api_key_env"].as_str().unwrap_or("")
                != default["api_key_env"].as_str().unwrap_or("")
        {
            return;
        }
        if saved.get("api_key").is_none()
            && let Some(key) = default.get("api_key")
        {
            saved["api_key"] = key.clone();
        }
    }
    let mut resolved = saved.clone();
    if let Some(source) = saved["active_source"].as_str() {
        if default.get("active_source").is_none() && default.get("base_url").is_some() {
            let mut legacy = json!({section:saved});
            if !legacy[section][source].is_null() && !legacy[section][source].is_object() {
                return resolved;
            }
            if legacy[section][source].is_null() {
                legacy[section][source] = json!({});
            }
            // Normalize identity without consulting retained legacy credentials.
            // The marker is removed before matching the current connection.
            legacy[section][source]["api_key"] = json!("snapshot-identity-only");
            legacy[source] = json!({"api_key":"snapshot-identity-only"});
            let migration = crate::media_generation::migrate_legacy_media(&legacy);
            let selected = if section == "text_to_video" {
                &migration.text_to_video
            } else {
                &migration.text_to_image
            };
            let mut normalized = serde_json::to_value(selected).expect("MediaConfig serializes");
            normalized.as_object_mut().unwrap().remove("api_key");
            if migration.needs_attention.is_empty() {
                restore(default, &mut normalized);
            } else {
                normalized["enabled"] = json!(false);
            }
            return normalized;
        }
        if let Some(section) = resolved.get_mut(source) {
            restore(&default[source], section);
        }
    } else {
        restore(default, &mut resolved);
    }
    resolved
}

pub(crate) fn apply_provider_settings(source: &str, cfg: &mut Value, settings: &Value) {
    match source {
        "modelscope" => crate::modelscope::apply_session_settings(cfg, settings),
        "nvidia" => crate::nvidia::apply_session_settings(cfg, settings),
        "opencode" => crate::opencode::apply_session_settings(cfg, settings),
        source if named::supported(source) => named::apply_settings(source, cfg, settings),
        _ => {}
    }
}

fn custom_session_settings(provider: &Value) -> Value {
    let mut settings = Map::new();
    for key in [
        "reasoning_effort",
        "thinking",
        "model_context_limits",
        "max_tokens",
        "timeout",
    ] {
        if let Some(value) = provider.get(key) {
            settings.insert(key.to_owned(), value.clone());
        }
    }
    Value::Object(settings)
}

fn apply_custom_selection(
    config: &mut Value,
    snapshot: &Value,
    purpose: SelectionUse,
) -> Result<()> {
    let mut section = crate::custom_providers::project_section(&config["custom_providers"])?;
    if let Some(limits) = snapshot["custom_context_limits"].as_object() {
        for provider in section["providers"].as_array_mut().unwrap() {
            if let Some(saved) = limits
                .get(provider["id"].as_str().unwrap_or_default())
                .and_then(Value::as_object)
            {
                let current = provider["model_context_limits"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                let mut merged = current;
                merged.extend(saved.clone());
                provider["model_context_limits"] = Value::Object(merged);
            }
        }
    }
    let provider_id = snapshot["model_ref"]["provider_id"]
        .as_str()
        .unwrap_or_default();
    let model_id = snapshot["model_ref"]["model"].as_str().unwrap_or_default();
    let matches: Vec<_> = section["providers"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, provider)| provider["id"] == provider_id)
        .map(|(index, _)| index)
        .collect();
    let provider_index = match matches.as_slice() {
        [index] => Some(*index),
        _ if purpose == SelectionUse::Execution => {
            return Err("Saved custom provider is unavailable or ambiguous.".into());
        }
        _ => None,
    };
    section["active_provider_id"] = json!(provider_id);
    if let Some(index) = provider_index {
        let provider = &mut section["providers"][index];
        if !model_id.is_empty() {
            provider["selected_model_id"] = json!(model_id);
        }
        let mut settings = custom_session_settings(provider);
        let saved = &snapshot["provider_settings"];
        for key in ["reasoning_effort", "thinking", "max_tokens", "timeout"] {
            if let Some(value) = saved.get(key) {
                settings[key] = value.clone();
            }
        }
        if let Some(saved) = saved["model_context_limits"].as_object() {
            let current = provider["model_context_limits"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            let mut merged = current;
            merged.extend(saved.clone());
            settings["model_context_limits"] = Value::Object(merged);
        }
        for (key, value) in settings.as_object().unwrap() {
            provider[key] = value.clone();
        }
        if purpose == SelectionUse::Execution && custom_runtime(&json!({
            "active_model_source":"custom",
            "custom_providers":{"active_provider_id":provider_id,"providers":section["providers"]}
        }))?
        .is_none()
        {
            return Err("Saved custom provider runtime is unavailable.".into());
        }
    }
    config["active_model_source"] = json!("custom");
    config["custom_providers"] = section;
    if purpose == SelectionUse::Execution && provider_index.is_none() {
        return Err("Saved custom provider is unavailable or ambiguous.".into());
    }
    Ok(())
}

pub(crate) fn choose_provider(
    source: &str,
    cfg: &mut Value,
    id: &str,
    choice: Option<&str>,
) -> io::Result<()> {
    match source {
        "modelscope" => crate::modelscope::choose(cfg, id, choice),
        "nvidia" => crate::nvidia::choose(cfg, id, choice),
        "opencode" => crate::opencode::choose(cfg, id, choice),
        source if named::supported(source) => named::choose(source, cfg, id, choice),
        _ => Err(io::Error::other("Unknown provider source.")),
    }
}

pub fn assign_setting(
    settings: &mut Map<String, Value>,
    key: &str,
    value: &Value,
) -> std::io::Result<()> {
    let target = if matches!(key, "permission_mode" | "auto_review_fallback") {
        settings
            .entry("security")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| std::io::Error::other("Invalid security settings."))?
    } else {
        settings
    };
    target.insert(key.to_owned(), value.clone());
    Ok(())
}

pub(crate) fn assign_public_setting(
    settings: &mut Map<String, Value>,
    key: &str,
    value: &Value,
    payload: &Value,
) -> std::io::Result<()> {
    let existing = json!({key:settings.get(key)});
    let mut edits = Map::from_iter([(key.to_owned(), value.clone())]);
    preserve_redacted_urls(&existing, &mut edits, payload);
    assign_setting(settings, key, &edits[key])
}

pub fn validate_setting(key: &str, value: &Value) -> Result<()> {
    match key {
        "browser_profile" if matches!(value.as_str(), Some("persistent" | "ephemeral")) => Ok(()),
        "permission_mode"
            if value
                .as_str()
                .is_some_and(|v| crate::permissions::MODES.contains(&v)) =>
        {
            Ok(())
        }
        "auto_review_fallback"
            if value
                .as_str()
                .is_some_and(|v| crate::permissions::FALLBACKS.contains(&v)) =>
        {
            Ok(())
        }
        "mode"
            if value.as_str().is_some_and(|v| {
                [
                    "reverie",
                    "atlas",
                    "reverie-atlas",
                    "writer",
                    "aio",
                    "gamer",
                    "reverie-gamer",
                ]
                .contains(&v)
            }) =>
        {
            Ok(())
        }
        "stream_responses"
        | "auto_index"
        | "compaction_message_mode"
        | "thinking_tool"
        | "api_compatibility"
            if value.is_boolean() =>
        {
            Ok(())
        }
        "compaction_message_threshold" if value.as_u64().is_some_and(|n| n > 0) => Ok(()),
        "api_timeout" if value.as_u64().is_some_and(|value| value > 0) => Ok(()),
        "api_max_retries" if value.as_u64().is_some() => Ok(()),
        "api_initial_backoff"
            if value
                .as_f64()
                .is_some_and(|value| value.is_finite() && value >= 0.0) =>
        {
            Ok(())
        }
        "api_proxy" if value.is_string() => Ok(()),
        "max_context_tokens" if value.as_u64().is_some_and(|v| v > 0) => Ok(()),
        "thinking_output_style"
            if value
                .as_str()
                .is_some_and(|v| ["hidden", "compact", "full"].contains(&v)) =>
        {
            Ok(())
        }
        "tool_output_style"
            if value
                .as_str()
                .is_some_and(|v| ["minimal", "compact", "condensed", "full"].contains(&v)) =>
        {
            Ok(())
        }
        _ => Err(format!("Invalid or not yet migrated setting: {key}").into()),
    }
}

pub fn settings(config: &Value, path: &std::path::Path, workspace_mode: bool) -> Value {
    let mut items: Vec<Value> = ["mode","stream_responses","auto_index","max_context_tokens","thinking_output_style","tool_output_style","api_timeout","api_max_retries","api_initial_backoff","api_proxy"].iter().map(|key| {
        let value=config.get(*key).map(|value|public_view(&json!({*key:value}))[*key].clone()).unwrap_or_else(||match *key {"api_timeout"=>json!(60),"api_max_retries"=>json!(5),"api_initial_backoff"=>json!(1.0),"api_proxy"=>json!(""),"thinking_output_style"=>json!("full"),_=>Value::Null});
        json!({"name":key,"key":key,"kind":if *key=="api_proxy"{"text"}else if *key=="api_initial_backoff"{"float"}else if value.is_boolean(){"bool"}else if value.is_number(){"int"}else{"choice"},"description":"","value":value,"choices":match *key {"mode"=>json!(["reverie","atlas","writer","aio","gamer"]),"thinking_output_style"=>json!(["hidden","compact","full"]),"tool_output_style"=>json!(["minimal","compact","condensed","full"]),_=>Value::Null}})
    }).collect();
    let security = &config["security"];
    items.extend([
        json!({"name":"Thinking Tool","key":"thinking_tool","kind":"bool",
            "value":config["thinking_tool"].as_bool().unwrap_or(false),"experimental":true,
            "description":"Experimental. Record a public analysis or plan summary as a tool call; this does not expose hidden model reasoning."}),
        json!({"name":"Broad API Compatibility","key":"api_compatibility","kind":"bool",
            "value":config["api_compatibility"].as_bool().unwrap_or(false),"experimental":true,
            "description":"Experimental. Use non-streaming text instructions for compatible text-only gateways. Tool permissions remain unchanged."}),
        json!({"name":"计次模式","key":"compaction_message_mode","kind":"bool",
            "value":config["compaction_message_mode"].as_bool().unwrap_or(false),
            "description":"按原始 assistant 消息数触发常规压缩；保留 82% handoff 和硬容量保护。"}),
        json!({"name":"计次模式阈值","key":"compaction_message_threshold","kind":"int","min":1,
            "value":config["compaction_message_threshold"].as_u64().filter(|n|*n>0).unwrap_or(95),
            "description":"自上次成功压缩以来的原始 assistant 消息数；工具、重试和流分块不单独计次。"}),
        json!({"name":"Browser profile","key":"browser_profile","kind":"choice","value":config["browser_profile"].as_str().unwrap_or("persistent"),"choices":["persistent","ephemeral"],"labels":{"persistent":"Dedicated persistent profile","ephemeral":"Temporary run profile"},"description":"Storage for Chrome in Reverie."}),
        json!({"name":"Permission mode","key":"permission_mode","kind":"choice","value":crate::permissions::mode(security),"choices":crate::permissions::MODES,"labels":{"strict":"Strict","normal":"Normal","auto":"Auto","full_access":"Full Access"},"description":"Approval policy for model tool calls."}),
        json!({"name":"Auto review fallback","key":"auto_review_fallback","kind":"choice","value":crate::permissions::fallback(security),"choices":crate::permissions::FALLBACKS,"labels":{"wait":"Wait for a human","deny":"Deny and continue"},"description":"Wait for human approval or deny the call while independent work continues."})
    ]);
    let media = crate::media_generation::migrate_legacy_media(config);
    let mut image =
        public_view(&serde_json::to_value(&media.text_to_image).expect("MediaConfig serializes"));
    let mut video =
        public_view(&serde_json::to_value(&media.text_to_video).expect("MediaConfig serializes"));
    image["has_api_key"] = json!(!media.text_to_image.api_key.is_empty());
    video["has_api_key"] = json!(!media.text_to_video.api_key.is_empty());
    json!({"items":items,"config_path":path,"workspace_mode":workspace_mode,
        "media":{"text_to_image":image,"text_to_video":video,"diagnostics":media.needs_attention}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experimental_settings_validate_explicit_booleans_only() {
        for key in ["thinking_tool", "api_compatibility"] {
            for enabled in [false, true] {
                assert!(
                    validate_setting(key, &json!(enabled)).is_ok(),
                    "{key}={enabled}"
                );
            }
            for invalid in [Value::Null, json!("false"), json!(0), json!({}), json!([])] {
                assert!(validate_setting(key, &invalid).is_err(), "{key}={invalid}");
            }
        }
    }

    #[test]
    fn experimental_settings_are_discoverable_and_explicitly_labelled() {
        let view = settings(&json!({}), std::path::Path::new("fixture.json"), false);
        let items = view["items"].as_array().unwrap();
        for key in ["thinking_tool", "api_compatibility"] {
            let item = items
                .iter()
                .find(|item| item["key"] == key)
                .unwrap_or_else(|| panic!("Missing experimental setting {key}"));
            assert_eq!(item["kind"], "bool");
            assert_eq!(item["value"], false);
            assert_eq!(item["experimental"], true);
            assert!(
                item["description"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty())
            );
        }
        let style = items
            .iter()
            .find(|item| item["key"] == "thinking_output_style")
            .unwrap();
        assert_eq!(style["value"], "full");
        assert_eq!(style["choices"], json!(["hidden", "compact", "full"]));
    }

    #[test]
    fn new_snapshots_pin_experimental_defaults_instead_of_following_future_global_switches() {
        let defaults = json!({"models":[],"active_model_source":"standard"});
        let saved = capture(&defaults);
        assert_eq!(saved["settings"]["thinking_tool"], false);
        assert_eq!(saved["settings"]["api_compatibility"], false);
        assert_eq!(saved["settings"]["thinking_output_style"], "full");
        let mut changed = defaults;
        changed["thinking_tool"] = json!(true);
        changed["api_compatibility"] = json!(true);
        changed["thinking_output_style"] = json!("hidden");
        let restored = resolve(&changed, &saved).unwrap();
        assert_eq!(restored["thinking_tool"], false);
        assert_eq!(restored["api_compatibility"], false);
        assert_eq!(restored["thinking_output_style"], "full");
    }

    #[test]
    fn legacy_snapshots_keep_existing_experimental_setting_inheritance_without_rewriting() {
        let defaults = json!({"models":[],"active_model_source":"standard",
            "thinking_tool":true,"api_compatibility":true,"thinking_output_style":"compact"});
        let saved = json!({"version":1,"model_ref":{"source":"standard"},"settings":{},"rules":"  原文😀\r\n  "});
        let original = saved.clone();
        let restored = resolve(&defaults, &saved).unwrap();
        assert_eq!(restored["thinking_tool"], true);
        assert_eq!(restored["api_compatibility"], true);
        assert_eq!(restored["thinking_output_style"], "compact");
        assert_eq!(saved, original);
    }

    #[test]
    fn media_execution_restores_only_matching_current_credentials_without_freezing_secrets() {
        let configured = json!({"base_url":"https://media.invalid/v1","api_key":"media-secret","default_model":"original","enabled":true});
        let mut saved = without_secrets(&configured);
        saved["default_model"] = json!("selected-model");
        assert_eq!(
            resolve_media_credentials(&configured, &saved, "text_to_image")["api_key"],
            "media-secret"
        );
        assert!(saved.get("api_key").is_none());
        saved["base_url"] = json!("https://other.invalid/v1");
        assert!(
            resolve_media_credentials(&configured, &saved, "text_to_image")
                .get("api_key")
                .is_none()
        );
        saved["base_url"] = configured["base_url"].clone();
        saved["api_format"] = json!("agnes");
        assert!(
            resolve_media_credentials(&configured, &saved, "text_to_image")
                .get("api_key")
                .is_none()
        );
    }

    #[test]
    fn public_provider_urls_hide_credentials_without_changing_runtime_routes() {
        let address = "https://fixture-user:fixture-password@gateway.invalid/private?token=fixture-query#fixture-fragment";
        let raw = json!({"active_model_source":"standard", "active_model_index":0,
            "models":[{"model":"fixture","base_url":address,"endpoint":"/v1/chat?token=fixture-query"}],
            "custom_providers":{"providers":[{"id":"relay","name":"relay","base_url":address,"format":"openai-chat","enabled":false,"models":[]}]}});
        let original = raw.clone();
        let public = sources(&raw);
        for marker in [
            "fixture-user",
            "fixture-password",
            "fixture-query",
            "fixture-fragment",
        ] {
            assert!(!public.to_string().contains(marker), "Leaked {marker}");
        }
        assert_eq!(
            public["sources"][0]["models"][0]["base_url"],
            "https://gateway.invalid/private"
        );
        assert_eq!(active(&raw).unwrap()["base_url"], address);
        assert_eq!(without_secrets(&raw)["models"][0]["base_url"], address);
        assert_eq!(raw, original);
        assert_eq!(
            public_url("https://Gateway.invalid/Tenant/@path"),
            "https://Gateway.invalid/Tenant/@path"
        );
        assert_eq!(
            public_url("user:password@gateway.invalid/v1?secret=value"),
            "gateway.invalid/v1"
        );
        let settings = settings(
            &json!({"api_proxy":address}),
            std::path::Path::new("fixture.json"),
            false,
        );
        assert!(!settings.to_string().contains("fixture-password"));
        assert!(!settings.to_string().contains("fixture-query"));
    }

    #[test]
    fn public_url_form_round_trip_keeps_original_route_and_allows_explicit_replacement() {
        let address = "https://user:password@gateway.invalid/v1?token=keep#fragment";
        let existing = json!({"base_url":address});
        let mut edits = Map::from_iter([
            ("base_url".to_owned(), json!(public_url(address))),
            ("name".to_owned(), json!("renamed")),
        ]);
        preserve_redacted_urls(&existing, &mut edits, &json!({}));
        assert_eq!(edits["base_url"], address);
        assert_eq!(edits["name"], "renamed");
        edits.insert("base_url".into(), json!("https://changed.invalid/v1"));
        preserve_redacted_urls(&existing, &mut edits, &json!({}));
        assert_eq!(edits["base_url"], "https://changed.invalid/v1");
        edits.insert("base_url".into(), json!(public_url(address)));
        preserve_redacted_urls(
            &existing,
            &mut edits,
            &json!({"replaceUrlFields":["base_url"]}),
        );
        assert_eq!(edits["base_url"], "https://gateway.invalid/v1");
    }

    #[test]
    fn public_proxy_setting_keeps_private_route_until_explicitly_replaced() {
        let address = "http://user:password@gateway.invalid/private?token=keep#fragment";
        let mut settings = Map::from_iter([("api_proxy".to_owned(), json!(address))]);
        let view = json!(public_url(address));
        assign_public_setting(&mut settings, "api_proxy", &view, &json!({})).unwrap();
        assert_eq!(settings["api_proxy"], address);
        assign_public_setting(
            &mut settings,
            "api_proxy",
            &view,
            &json!({"replaceUrlFields":["api_proxy"]}),
        )
        .unwrap();
        assert_eq!(settings["api_proxy"], view);
        assign_public_setting(&mut settings, "api_proxy", &json!(""), &json!({})).unwrap();
        assert_eq!(settings["api_proxy"], "");
    }

    #[test]
    fn saved_proxy_resolves_matching_configured_credentials_without_freezing_secrets() {
        let mut defaults = json!({"active_model_source":"standard","models":[{"model":"fixture","profile_id":"fixture"}],"active_model_index":0,
            "api_proxy":"http://user:first@proxy.invalid:1234/path?route=one#fragment"});
        let saved = capture(&defaults);
        assert_eq!(
            saved["settings"]["api_proxy"],
            "http://proxy.invalid:1234/path?route=one#fragment"
        );
        assert!(!saved.to_string().contains("user:first"));
        assert_eq!(
            resolve(&defaults, &saved).unwrap()["api_proxy"],
            defaults["api_proxy"]
        );
        defaults["api_proxy"] =
            json!("http://user:rotated@proxy.invalid:1234/path?route=one#fragment");
        assert_eq!(
            resolve(&defaults, &saved).unwrap()["api_proxy"],
            defaults["api_proxy"]
        );
        defaults["api_proxy"] =
            json!("http://other:private@proxy.invalid:1234/path?route=two#fragment");
        assert_eq!(
            resolve(&defaults, &saved).unwrap()["api_proxy"],
            saved["settings"]["api_proxy"]
        );
        let mut disabled = saved.clone();
        disabled["settings"]["api_proxy"] = json!("");
        assert_eq!(resolve(&defaults, &disabled).unwrap()["api_proxy"], "");
        assert_eq!(
            saved["settings"]["api_proxy"],
            "http://proxy.invalid:1234/path?route=one#fragment"
        );
    }

    #[test]
    fn custom_provider_public_form_save_keeps_hidden_url_without_catalog_refresh() {
        let address = "https://user:password@gateway.invalid/v1?token=keep#fragment";
        let mut record = json!({"id":"relay","name":"relay","base_url":address,"format":"openai-chat","enabled":false,"models":[]});
        let view = crate::custom_providers::views::provider(&json!({}), &record);
        assert!(
            !crate::custom_providers::patch(
                &mut record,
                &json!({"patch":{"base_url":view["base_url"],"name":"renamed"}})
            )
            .unwrap()
        );
        assert_eq!(record["base_url"], address);
        assert_eq!(record["name"], "renamed");
        assert!(
            crate::custom_providers::patch(
                &mut record,
                &json!({"patch":{"base_url":view["base_url"]},"replaceUrlFields":["base_url"]})
            )
            .unwrap()
        );
        assert_eq!(record["base_url"], "https://gateway.invalid/v1");
    }

    #[test]
    fn configuration_capture_keeps_pin_names_and_bindings_from_one_source() {
        let binding = json!({"research":{"kind":"local","scope":"User","path":"canonical/research/SKILL.md"}});
        let config = json!({"pinned_skills":["Research"],"pinned_skill_bindings":binding});
        let saved = capture(&config);
        assert_eq!(saved["pinned_skill_bindings"], binding);
        let resolved = resolve(&config, &saved).unwrap();
        assert_eq!(resolved["pinned_skill_bindings"], binding);
        let unbound = capture_with_previous(&config, &json!({"pinned_skills":["Research"]}));
        assert_eq!(unbound["pinned_skill_bindings"], json!({}));
        assert_eq!(
            resolve(&config, &unbound).unwrap()["pinned_skill_bindings"],
            json!({})
        );
        let mut invalid = saved;
        invalid["pinned_skill_bindings"] = json!({"research":{"kind":"other"}});
        assert!(resolve(&config, &invalid).is_err());
    }

    #[test]
    fn nvidia_named_source_exposes_its_catalog_without_secrets() {
        let config = json!({"active_model_source":"nvidia","models":[],"nvidia":{
            "api_key":"nvidia-fixture-secret","selected_model_id":"meta/muse-glimmer-30b"}});
        let sources = sources(&config);
        let source = sources["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == "nvidia")
            .expect("NVIDIA source");
        assert_eq!(source["models"].as_array().unwrap().len(), 12);
        assert_eq!(source["selected_model_id"], "meta/muse-glimmer-30b");
        assert_eq!(source["selected_reasoning"]["value"], "high");
        assert_eq!(source["api_key_source"], "config");
        assert!(!sources.to_string().contains("nvidia-fixture-secret"));
        assert_eq!(active(&config).unwrap()["model"], "meta/muse-glimmer-30b");
    }

    #[test]
    fn nvidia_cached_catalog_exposes_only_public_model_and_reasoning_fields() {
        let mut config = json!({"active_model_source":"nvidia","nvidia":{"api_key":"fixture"}});
        config["nvidia"]["model_catalog"] = json!({
            "connection_key":crate::nvidia::connection_key(&config["nvidia"]),
            "models":[{"id":"fixture/public","display_name":"Public model","context_length":12345,
                "vision":true,"vision_modalities":["image"],"thinking":true,"thinking_control":"effort",
                "thinking_options":[{"id":"high","label":"High","description":"Public choice",
                    "authorization":"nested-fixture-secret"}],"default_thinking_choice":"high",
                "api_key":"row-fixture-secret","headers":{"Authorization":"header-fixture-secret"},
                "unknown_private_metadata":"private-fixture-secret"}]
        });
        let public = sources(&config);
        let source = public["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == "nvidia")
            .unwrap();
        assert_eq!(source["models"][0]["id"], "fixture/public");
        assert_eq!(source["models"][0]["context_length"], 12345);
        assert_eq!(source["models"][0]["vision_modalities"], json!(["image"]));
        assert_eq!(source["models"][0]["reasoning"]["value"], "high");
        assert_eq!(
            source["selected_reasoning"]["options"][0]["description"],
            "Public choice"
        );
        assert!(!public.to_string().contains("fixture-secret"));
        assert!(
            source["models"][0]
                .get("unknown_private_metadata")
                .is_none()
        );
    }

    #[test]
    fn nvidia_session_freezes_execution_parameters_but_uses_current_credentials() {
        let mut defaults = json!({"active_model_source":"nvidia","models":[],"nvidia":{
            "api_key":"old-nvidia-secret","api_url":"http://localhost:7001/v1",
            "selected_model_id":"z-ai/glm-5.3-flash","reasoning_effort":"max",
            "max_tokens":400,"timeout":35}});
        let saved = capture(&defaults);
        assert_eq!(saved["model_ref"]["source"], "nvidia");
        assert_eq!(saved["model_ref"]["model"], "z-ai/glm-5.3-flash");
        assert!(!saved.to_string().contains("secret"));
        assert!(!saved.to_string().contains("localhost"));
        defaults["nvidia"] = json!({"api_key":"new-nvidia-secret","api_url":"http://localhost:7002/v1",
            "selected_model_id":"openai/gpt-oss-20b","reasoning_effort":"low","max_tokens":500,"timeout":90});
        let config = resolve(&defaults, &saved).unwrap();
        let model = active(&config).unwrap();
        assert_eq!(model["model"], "z-ai/glm-5.3-flash");
        assert_eq!(model["api_key"], "new-nvidia-secret");
        assert_eq!(model["base_url"], "http://localhost:7002/v1");
        assert_eq!(model["max_tokens"], 400);
        assert_eq!(model["request_timeout"], 35);
        assert_eq!(model["extra_body"]["reasoning_effort"], "max");
        assert_eq!(
            defaults["nvidia"]["selected_model_id"],
            "openai/gpt-oss-20b"
        );
    }

    #[test]
    fn nvidia_disabled_and_missing_key_never_fall_back_to_manual_models() {
        for cfg in [
            json!({"api_key":"fixture","enabled":false}),
            json!({"api_key_env":"REVERIE_NVIDIA_MISSING_TEST_KEY_43B8"}),
        ] {
            let config = json!({"active_model_source":"nvidia","active_model_index":0,
                "models":[{"model":"manual","api_key":"manual-secret"}],"nvidia":cfg});
            assert!(active(&config).is_none());
            assert!(active_summary(&config).is_null());
            assert!(
                sources(&config)["sources"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|source| source["id"] == "nvidia")
            );
        }
    }

    #[test]
    fn nvidia_saved_missing_model_allows_catalog_reselection_but_not_execution() {
        let config =
            json!({"active_model_source":"nvidia","models":[],"nvidia":{"api_key":"fixture"}});
        let saved = json!({"version":1,"settings":{},"model_ref":{"source":"nvidia","model":"missing/removed-model"}});
        assert!(resolve(&config, &saved).is_err());
        let view = resolve_selection(&config, &saved, SelectionUse::Catalog).unwrap();
        assert!(
            sources(&view)["sources"]
                .as_array()
                .unwrap()
                .iter()
                .any(|source| source["id"] == "nvidia")
        );
    }

    #[test]
    fn nvidia_profiles_preserve_sampling_output_limits_and_reasoning_contracts() {
        let cases = [
            (
                "meta/muse-glimmer-30b",
                131072,
                16384,
                0.95,
                json!({"reasoning_effort":"high","top_k":64}),
            ),
            (
                "minimaxai/minimax-m3.1-flash",
                262144,
                65536,
                0.95,
                json!({"chat_template_kwargs":{"reasoning_effort":"high"}}),
            ),
            (
                "nvidia/nemotron-3.5-lightning-30b-a3b",
                1048576,
                16384,
                0.95,
                json!({"chat_template_kwargs":{"enable_thinking":true},"reasoning_budget":16384}),
            ),
            (
                "mistralai/mistral-large-4-1t-a52b",
                262144,
                16384,
                0.95,
                json!({"reasoning_effort":"high"}),
            ),
            (
                "nvidia/nemotron-3.5-bolt-e4b",
                65536,
                16384,
                0.95,
                json!({"chat_template_kwargs":{"enable_thinking":true},"skip_special_tokens":false}),
            ),
            (
                "nvidia/nemotron-3-ultra-550b-a55b",
                1000000,
                16384,
                0.95,
                json!({"chat_template_kwargs":{"enable_thinking":true},"reasoning_budget":16384}),
            ),
            (
                "poolside/laguna-xs-2.1",
                262000,
                8192,
                1.0,
                json!({"top_k":20,"min_p":0.0}),
            ),
            (
                "nvidia/nemotron-3.5-super-vl-120b-a12b",
                262144,
                16384,
                0.95,
                json!({"reasoning_effort":"high"}),
            ),
            (
                "deepseek-ai/deepseek-v4.1-flash",
                1048576,
                262144,
                0.95,
                json!({}),
            ),
            (
                "z-ai/glm-5.3-flash",
                1048576,
                16384,
                0.95,
                json!({"reasoning_effort":"max","chat_template_kwargs":{"clear_thinking":true}}),
            ),
            (
                "stepfun-ai/step-5-preview",
                1048576,
                4096,
                0.95,
                json!({"top_k":0}),
            ),
            (
                "openai/gpt-oss-20b",
                131072,
                4096,
                1.0,
                json!({"reasoning_effort":"medium"}),
            ),
        ];
        for (id, context, output, top_p, extra) in cases {
            let config = json!({"active_model_source":"nvidia","nvidia":{"api_key":"fixture","selected_model_id":id}});
            let model = active(&config).expect(id);
            assert_eq!(model["max_context_tokens"], context, "{id}");
            assert_eq!(model["max_tokens"], output, "{id}");
            assert_eq!(model["temperature"], 1.0, "{id}");
            assert_eq!(model["top_p"], top_p, "{id}");
            assert_eq!(model["extra_body"], extra, "{id}");
            let mut config = config;
            config["nvidia"]["max_tokens"] = json!(2000000);
            let cap = match id {
                "meta/muse-glimmer-30b" | "nvidia/nemotron-3-ultra-550b-a55b" => 16384,
                "nvidia/nemotron-3.5-lightning-30b-a3b" => 32768,
                "minimaxai/minimax-m3.1-flash" | "nvidia/nemotron-3.5-bolt-e4b" => 65536,
                "mistralai/mistral-large-4-1t-a52b" => 262144,
                "poolside/laguna-xs-2.1" => 8192,
                "nvidia/nemotron-3.5-super-vl-120b-a12b" => 131072,
                "openai/gpt-oss-20b" => 4096,
                _ => 1048576,
            };
            assert_eq!(active(&config).unwrap()["max_tokens"], cap, "{id}");
        }
    }

    #[test]
    fn resolved_capacity_uses_the_model_ceiling_and_preserves_lower_saved_limits() {
        let inventory: Value =
            serde_json::from_str(include_str!("../../../resources/nvidia-catalog.json")).unwrap();
        for row in inventory.as_array().unwrap() {
            for user_limit in [2_097_152u64, 32_768] {
                let defaults = json!({"active_model_source":"nvidia","max_context_tokens":user_limit,
                    "nvidia":{"api_key":"synthetic-capacity-key","selected_model_id":row["id"]}});
                let saved = capture(&defaults);
                let original_defaults = defaults.clone();
                let original_saved = saved.clone();
                let effective = resolve(&defaults, &saved).unwrap();
                let expected = user_limit.min(row["context_length"].as_u64().unwrap());
                assert_eq!(effective["max_context_tokens"], expected, "{}", row["id"]);
                let usage = crate::host::describe_context_usage(&[], &effective);
                assert_eq!(usage["max_tokens"], expected);
                assert_eq!(usage["compaction_tokens"], expected * 70 / 100);
                assert_eq!(usage["rotation_tokens"], expected * 82 / 100);
                assert_eq!(defaults, original_defaults);
                assert_eq!(saved, original_saved);
                assert_eq!(saved["settings"]["max_context_tokens"], user_limit);
            }
        }
    }

    #[test]
    fn nvidia_toggle_and_budget_survive_session_restore() {
        let mut config = json!({"active_model_source":"nvidia","nvidia":{"api_key":"fixture",
            "selected_model_id":"nvidia/nemotron-3.5-lightning-30b-a3b","enable_thinking":false,"reasoning_budget":700}});
        let saved = capture(&config);
        config["nvidia"]["enable_thinking"] = json!(true);
        config["nvidia"]["reasoning_budget"] = json!(900);
        let restored = resolve(&config, &saved).unwrap();
        assert_eq!(
            active(&restored).unwrap()["extra_body"],
            json!({"chat_template_kwargs":{"enable_thinking":false}})
        );
        assert_eq!(saved["provider_settings"]["reasoning_budget"], 700);
        assert_eq!(
            active(&config).unwrap()["extra_body"]["reasoning_budget"],
            900
        );
    }

    #[test]
    fn legacy_profile_identity_matches_python_and_survives_edits() {
        let mut rows = [
            json!({"provider":"openai-chat","base_url":"http://localhost/v1","model":"same","model_display_name":"中文😀"}),
        ];
        fill_profile_ids(&mut rows);
        let expected = "28da62b68cf25fbf933ad8dad118d54e";
        assert_eq!(rows[0]["profile_id"], expected);
        rows[0]["model_display_name"] = json!("edited");
        fill_profile_ids(&mut rows);
        assert_eq!(rows[0]["profile_id"], expected);
    }

    #[test]
    fn a_missing_or_ambiguous_saved_profile_can_be_reselected_but_cannot_run() {
        let defaults = json!({"active_model_index":0, "models":[
            {"model":"shared", "profile_id":"a"}, {"model":"shared", "profile_id":"b"}
        ]});
        for id in ["deleted", ""] {
            let saved = json!({"version":1, "settings":{"mode":"writer"},
                "model_ref":{"source":"standard", "model":"shared", "profile_id":id}});
            for purpose in [SelectionUse::State, SelectionUse::Catalog] {
                let view = resolve_selection(&defaults, &saved, purpose).unwrap();
                assert_eq!(view["mode"], "writer");
                assert_eq!(view["models"], defaults["models"]);
                assert!(active_summary(&view).is_null());
            }
            assert!(resolve(&defaults, &saved).is_err());
        }
    }

    #[test]
    fn explicit_profile_never_falls_back_to_a_name_or_index() {
        let mut rows = [
            json!({"model":"same","profile_id":"a"}),
            json!({"model":"same","profile_id":"b"}),
        ];
        assert_eq!(selection_index(&rows, "same", &json!("b")).unwrap(), 1);
        assert_eq!(
            edit_index(&rows, &json!({"index":0,"profileId":"b"})).unwrap(),
            1
        );
        assert!(edit_index(&rows, &json!({"index":0,"profileId":"gone"})).is_err());
        assert_eq!(edit_index(&rows, &json!({"index":0})).unwrap(), 0);
        rows[0]["profile_id"] = json!("b");
        assert!(selection_index(&rows, "same", &json!("b")).is_err());
        assert!(edit_index(&rows, &json!({"index":0,"profileId":"b"})).is_err());
    }
}

#[cfg(test)]
#[path = "models/custom_tests.rs"]
mod custom_tests;

#[cfg(test)]
#[path = "models/media_snapshot_tests.rs"]
mod media_snapshot_tests;
