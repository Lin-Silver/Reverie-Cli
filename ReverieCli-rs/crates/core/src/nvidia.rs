use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, sync::LazyLock};

const DEFAULT_URL: &str = "https://integrate.api.nvidia.com/v1";
const DEFAULT_MODEL: &str = "meta/muse-glimmer-30b";
// Migrated from ReverieCli-py/reverie/nvidia.py; this is a fallback, not a live availability claim.
static BUILTIN: LazyLock<Vec<Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../resources/nvidia-catalog.json"))
        .expect("built-in NVIDIA catalog")
});

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default().trim()
}

pub(super) fn base_url(cfg: &Value) -> String {
    let base = text(cfg, "api_url").trim_end_matches('/');
    if base.is_empty() {
        return DEFAULT_URL.into();
    }
    let base = if base.to_ascii_lowercase().ends_with("/chat/completions") {
        &base[..base.len() - "/chat/completions".len()]
    } else {
        base
    };
    if base.contains("://") {
        base.into()
    } else {
        format!("https://{base}")
    }
}

pub(super) fn key(cfg: &Value) -> Option<String> {
    let (source, key) = crate::models::api_key(cfg);
    let key = if source == "none" {
        std::env::var("NVIDIA_API_KEY").ok()
    } else {
        key
    };
    key.map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

pub(super) fn unavailable(cfg: &Value) -> &'static str {
    if cfg["enabled"] == false {
        "NVIDIA is disabled in the provider configuration."
    } else if key(cfg).is_none() {
        "Configure an NVIDIA API key or its environment variable before running a prompt."
    } else {
        "The current NVIDIA catalog has no available model."
    }
}

pub(super) fn connection_key(cfg: &Value) -> String {
    Sha256::digest(format!("{}/models\0{}", base_url(cfg), key(cfg).unwrap_or_default()).as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn catalog(cfg: &Value) -> (&[Value], bool) {
    let cache = &cfg["model_catalog"];
    if cache
        .get("connection_key")
        .or_else(|| cache.get("key"))
        .and_then(Value::as_str)
        == Some(connection_key(cfg).as_str())
        && let Some(rows) = cache["models"].as_array()
    {
        return (rows, true);
    }
    (&BUILTIN, false)
}

fn selected<'a>(cfg: &Value, rows: &'a [Value]) -> Option<&'a Value> {
    let wanted = cfg["selected_model_id"]
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or(DEFAULT_MODEL);
    rows.iter()
        .find(|row| text(row, "id").eq_ignore_ascii_case(wanted))
        .or_else(|| rows.first())
}

fn reasoning(row: &Value, cfg: &Value) -> Value {
    let control = row["thinking_control"]
        .as_str()
        .unwrap_or(if row["thinking"] == true {
            "fixed"
        } else {
            "none"
        });
    let options = row["thinking_options"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if matches!(control, "none" | "fixed") {
        return json!({"control":control,"options":[],"value":if control=="fixed" {"fixed"} else {""}});
    }
    let allows = |id: &str| options.iter().any(|option| option["id"] == id);
    let raw = if control == "toggle" {
        if cfg["enable_thinking"] == false {
            "false"
        } else {
            "true"
        }
    } else {
        text(cfg, "reasoning_effort")
    };
    let normalized = raw.to_ascii_lowercase().replace(['_', '-'], " ");
    let value = match normalized.as_str() {
        "on" | "enabled" | "enable" | "yes" | "1" => "true",
        "off" | "disabled" | "disable" | "false" | "no" | "0" => {
            if allows("false") {
                "false"
            } else {
                "none"
            }
        }
        "non think" | "nonthinking" | "non thinking" | "no thinking" => "none",
        "maximum" => "max",
        "extra high" | "xhigh" => {
            if allows("xhigh") {
                "xhigh"
            } else {
                "max"
            }
        }
        "med" | "normal" => "medium",
        "light" | "low effort" => "low",
        value => value,
    };
    let value = if allows(value) {
        value
    } else if allows(text(row, "default_thinking_choice")) {
        text(row, "default_thinking_choice")
    } else {
        options
            .first()
            .and_then(|option| option["id"].as_str())
            .unwrap_or_default()
    };
    let public_options: Vec<_> = options.iter().map(|option| json!({
        "id":text(option,"id"),"label":text(option,"label"),"description":text(option,"description")
    })).collect();
    json!({"control":control,"options":public_options,"value":value})
}

fn positive(cfg: &Value, field: &str, default: u64) -> u64 {
    cfg[field]
        .as_u64()
        .or_else(|| cfg[field].as_str()?.trim().parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(default)
}

fn budget(cfg: &Value) -> i64 {
    cfg["reasoning_budget"]
        .as_i64()
        .or_else(|| cfg["reasoning_budget"].as_str()?.trim().parse().ok())
        .filter(|n| *n >= -1)
        .unwrap_or(16384)
        .min(32768)
}

pub(super) fn source(config: &Value) -> Value {
    let cfg = &config["nvidia"];
    let (rows, live) = catalog(cfg);
    let selected = selected(cfg, rows);
    let id = selected.map(|row| text(row, "id")).unwrap_or_default();
    let models: Vec<_> = rows.iter().map(|row| {
        let mut model = json!({
        "id":text(row,"id"),"display_name":row["display_name"].as_str().unwrap_or(text(row,"id")),
        "description":text(row,"description"),"transport":"openai-chat",
        "context_length":row["context_length"].as_u64(),"max_output_tokens":row["max_output_tokens"].as_u64(),
        "vision":row["vision"]==true,"vision_modalities":row["vision_modalities"].as_array().map(|values|
            values.iter().filter_map(Value::as_str).filter(|value|matches!(*value,"image"|"video")).collect::<Vec<_>>()).unwrap_or_default(),
        "tool_calling":row["tool_calling"]!=false,"thinking":row["thinking"]==true,
        "reasoning":reasoning(row, if row["id"]==id { cfg } else { &Value::Null }),
        "deprecated":row["deprecated"]==true
        });
        let declaration = &row["tool_calling_declaration"];
        if live
            && declaration["source"].as_str() == Some("provider_catalog")
            && let Some(supported) = declaration["supported"].as_bool()
        {
            model["tool_calling_declaration"] =
                json!({"source":"provider_catalog","supported":supported});
        }
        model
    }).collect();
    let key_source = if key(cfg).is_none() {
        "none"
    } else if text(cfg, "api_key").is_empty() {
        "env"
    } else {
        "config"
    };
    json!({"id":"nvidia","display_name":"NVIDIA","active":config["active_model_source"]=="nvidia",
        "enabled":cfg["enabled"]!=false,"api_key_source":key_source,"selected_model_id":id,
        "selected_reasoning":selected.map(|row|reasoning(row,cfg)).unwrap_or_else(||json!({"control":"none","options":[],"value":""})),
        "models":models,"catalog_live":live,"config_fields":[
            {"key":"api_key","label":"API key","kind":"secret"},{"key":"api_key_env","label":"API key environment variable","kind":"text"},
            {"key":"api_url","label":"API URL","kind":"url"},{"key":"endpoint","label":"Request endpoint (Step 5)","kind":"text"},
            {"key":"timeout","label":"Timeout (seconds)","kind":"int","min":10,"max":3600},
            {"key":"max_tokens","label":"Maximum output tokens","kind":"int","min":1,"max":1048576},
            {"key":"reasoning_budget","label":"Reasoning budget (Lightning)","kind":"int","min":-1,"max":32768}],
        "config":{"values":{"api_key_env":text(cfg,"api_key_env"),"api_url":base_url(cfg),"endpoint":text(cfg,"endpoint"),
            "timeout":positive(cfg,"timeout",60),"max_tokens":selected.map(|row|output(cfg,row)).unwrap_or(16384),"reasoning_budget":budget(cfg)},
            "configured_secrets":{"api_key":!text(cfg,"api_key").is_empty()}}})
}

pub(super) fn choose(cfg: &mut Value, id: &str, choice: Option<&str>) -> io::Result<()> {
    let (rows, _) = catalog(cfg);
    let row = rows
        .iter()
        .find(|row| text(row, "id").eq_ignore_ascii_case(id))
        .ok_or_else(|| io::Error::other("NVIDIA model not found in the current catalog."))?;
    let mut settings = cfg.clone();
    if settings.is_null() {
        settings = json!({});
    }
    if let Some(choice) = choice {
        if row["thinking_control"] == "toggle" {
            let value = choice.trim().to_ascii_lowercase();
            settings["enable_thinking"] = json!(!matches!(
                value.as_str(),
                "false" | "off" | "disabled" | "disable" | "none" | "no" | "0"
            ));
        } else {
            settings["reasoning_effort"] = json!(choice);
        }
    }
    let reasoning = reasoning(row, &settings);
    let id = row["id"].clone();
    let display = row["display_name"].clone();
    let control = reasoning["control"].as_str().unwrap_or_default();
    if control == "toggle" {
        settings["enable_thinking"] = json!(reasoning["value"] != "false");
    } else if control == "effort" {
        settings["reasoning_effort"] = reasoning["value"].clone();
        settings["enable_thinking"] = json!(reasoning["value"] != "none");
    }
    settings["selected_model_id"] = id;
    settings["selected_model_display_name"] = display;
    *cfg = settings;
    Ok(())
}

pub(super) fn reference(cfg: &Value) -> Value {
    let (rows, _) = catalog(cfg);
    json!({"source":"nvidia","model":selected(cfg,rows).map(|row|text(row,"id")).unwrap_or_default(),"profile_id":""})
}

fn output(cfg: &Value, row: &Value) -> u64 {
    positive(
        cfg,
        "max_tokens",
        positive(row, "default_max_tokens", 16384),
    )
    .min(positive(row, "max_output_tokens", 16384))
}

pub(super) fn session_settings(cfg: &Value) -> Value {
    let (rows, _) = catalog(cfg);
    let row = selected(cfg, rows).unwrap_or(&Value::Null);
    json!({"reasoning_effort":reasoning(row,cfg)["value"],"enable_thinking":cfg["enable_thinking"]!=false,
        "reasoning_budget":budget(cfg),"timeout":positive(cfg,"timeout",60),"max_tokens":output(cfg,row)})
}

pub(super) fn apply_session_settings(cfg: &mut Value, settings: &Value) {
    for field in [
        "reasoning_effort",
        "enable_thinking",
        "reasoning_budget",
        "timeout",
        "max_tokens",
    ] {
        if let Some(value) = settings.get(field) {
            cfg[field] = value.clone();
        }
    }
}

pub(super) fn runtime(cfg: &Value) -> Option<Value> {
    if cfg["enabled"] == false {
        return None;
    }
    let (rows, _) = catalog(cfg);
    let row = selected(cfg, rows)?;
    let id = text(row, "id");
    let reasoning = reasoning(row, cfg);
    let effort = &reasoning["value"];
    let mut extra = json!({});
    let mut top_p = 0.95;
    match id.to_ascii_lowercase().as_str() {
        "meta/muse-glimmer-30b" => extra = json!({"reasoning_effort":effort,"top_k":64}),
        "minimaxai/minimax-m3.1-flash" => {
            extra = json!({"chat_template_kwargs":{"reasoning_effort":effort}})
        }
        "nvidia/nemotron-3.5-lightning-30b-a3b" => {
            let enabled = effort != "false";
            extra = json!({"chat_template_kwargs":{"enable_thinking":enabled}});
            if enabled {
                extra["reasoning_budget"] =
                    json!(if budget(cfg) == 0 { 16384 } else { budget(cfg) });
            }
        }
        "mistralai/mistral-large-4-1t-a52b" => extra = json!({"reasoning_effort":"high"}),
        "nvidia/nemotron-3.5-bolt-e4b" => {
            extra = json!({"chat_template_kwargs":{"enable_thinking":effort!="false"},"skip_special_tokens":false})
        }
        "nvidia/nemotron-3-ultra-550b-a55b" => {
            extra =
                json!({"chat_template_kwargs":{"enable_thinking":true},"reasoning_budget":16384})
        }
        "poolside/laguna-xs-2.1" => {
            top_p = 1.0;
            extra = json!({"top_k":20,"min_p":0.0});
        }
        "nvidia/nemotron-3.5-super-vl-120b-a12b" => extra = json!({"reasoning_effort":effort}),
        "z-ai/glm-5.3-flash" => {
            extra =
                json!({"reasoning_effort":effort,"chat_template_kwargs":{"clear_thinking":true}})
        }
        "stepfun-ai/step-5-preview" => extra = json!({"top_k":0}),
        "openai/gpt-oss-20b" => {
            top_p = 1.0;
            extra = json!({"reasoning_effort":effort});
        }
        _ if reasoning["control"] == "effort" => extra = json!({"reasoning_effort":effort}),
        _ if reasoning["control"] == "toggle" => {
            extra = json!({"chat_template_kwargs":{"enable_thinking":effort!="false"}})
        }
        _ => {}
    }
    Some(
        json!({"model":id,"model_display_name":row["display_name"].as_str().unwrap_or(id),"model_source":"nvidia",
        "provider":"openai-chat","base_url":base_url(cfg),"api_key":key(cfg)?,
        "endpoint":if row["transport"]=="request" {text(cfg,"endpoint")} else {""},
        "max_tokens":output(cfg,row),"request_timeout":positive(cfg,"timeout",60),
        "max_context_tokens":positive(row,"context_length",131072),"supports_vision":row["vision"]==true,
        "vision_modalities":row["vision_modalities"],"tool_calling":row["tool_calling"]!=false,
        "preserve_reasoning_history":row["preserve_reasoning_history"]==true,
        "temperature":1.0,"top_p":top_p,"extra_body":extra}),
    )
}

pub(super) async fn fetch(cfg: &Value, proxy: &str) -> crate::Result<Option<Value>> {
    let Some(token) = key(cfg) else {
        return Ok(None);
    };
    if cfg["enabled"] == false {
        return Ok(None);
    }
    let models = crate::provider_catalog::fetch_with_tool_declarations(
        "NVIDIA",
        &base_url(cfg),
        &token,
        proxy,
        &BUILTIN,
    )
    .await?;
    Ok(Some(
        json!({"connection_key":connection_key(cfg),"models":models}),
    ))
}

pub(super) fn patch(cfg: &mut Value, payload: &Value) -> io::Result<()> {
    let mut fields = payload["patch"]
        .as_object()
        .cloned()
        .ok_or_else(|| io::Error::other("Provider patch must be an object."))?;
    if fields
        .get("api_key")
        .is_some_and(|value| !value.is_string())
    {
        return Err(io::Error::other("API key must be text."));
    }
    crate::models::normalize_key_edit(&mut fields)?;
    let valid_url = |value: &str| {
        reqwest::Url::parse(value).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        })
    };
    for (name, value) in &fields {
        match name.as_str() {
            "api_key" | "api_key_env" if value.is_string() => {}
            "timeout" if value.as_u64().is_some_and(|n| (10..=3600).contains(&n)) => {}
            "max_tokens" if value.as_u64().is_some_and(|n| (1..=1048576).contains(&n)) => {}
            "reasoning_budget" if value.as_i64().is_some_and(|n| (-1..=32768).contains(&n)) => {}
            "api_url" if value.is_string() => {
                if !valid_url(&base_url(&json!({"api_url":value}))) {
                    return Err(io::Error::other("Invalid NVIDIA API URL."));
                }
            }
            "endpoint" if value.is_string() => {
                let endpoint = value.as_str().unwrap().trim();
                let valid = if reqwest::Url::parse(endpoint).is_ok() {
                    valid_url(endpoint)
                } else {
                    !endpoint.contains(['?', '#', '\\'])
                        && !endpoint.contains("://")
                        && !endpoint.starts_with("//")
                };
                if !valid {
                    return Err(io::Error::other("Invalid NVIDIA request endpoint."));
                }
            }
            _ => return Err(io::Error::other(format!("Invalid NVIDIA setting: {name}"))),
        }
    }
    let clear_key = match payload.get("clearFields") {
        None => false,
        Some(Value::Array(fields)) if fields.iter().all(|field| field == "api_key") => {
            !fields.is_empty()
        }
        _ => return Err(io::Error::other("Unknown secret field.")),
    };
    if cfg.is_null() {
        *cfg = json!({});
    }
    let config = cfg
        .as_object_mut()
        .ok_or_else(|| io::Error::other("Invalid NVIDIA configuration."))?;
    if clear_key {
        config.insert("api_key".into(), json!(""));
    }
    if let Some(endpoint) = fields.get_mut("endpoint") {
        let value = endpoint.as_str().unwrap().trim();
        *endpoint = json!(if matches!(
            value.to_ascii_lowercase().as_str(),
            "clear" | "none" | "default" | "off"
        ) {
            ""
        } else {
            value
        });
    }
    config.extend(fields);
    Ok(())
}

#[cfg(test)]
mod tests;
