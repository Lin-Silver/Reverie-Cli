use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DEFAULT_URL: &str = "https://apihub.agnes-ai.com/v1";
const DEFAULT_MODEL: &str = "agnes-3.0-flash";

pub(super) fn fallback_catalog() -> Vec<Value> {
    [
        ("agnes-2.5-pro-alpha", "Agnes 2.5 Pro Alpha", 1000000u64, 65536u64, true, true),
        ("agnes-2.5-flash", "Agnes 2.5 Flash", 512000, 65536, true, true),
        ("agnes-2.0-flash", "Agnes 2.0 Flash", 512000, 65536, true, true),
        ("agnes-3.0-flash", "Agnes 3.0 Flash", 512000, 65536, true, true),
        ("agnes-3.0-flash-max", "Agnes 3.0 Flash Max", 524288, 131072, true, true),
        ("agnes-2.5-pro", "Agnes 2.5 Pro", 1000000, 65536, true, true),
    ].into_iter().enumerate().map(|(index, (id, name, context, output, vision, thinking))| json!({
        "id":id,"display_name":name,"transport":"openai-chat","context_length":context,
        "max_output_tokens":output,"vision":vision,"thinking":thinking,"tool_calling":true,"catalog_source":"builtin","deprecated":index<3
    })).collect()
}

pub(super) fn visible_fallback(config: &Value) -> Vec<Value> {
    let selected = super::section_text(config, "selected_model_id", DEFAULT_MODEL);
    fallback_catalog()
        .into_iter()
        .filter(|model| {
            model["deprecated"] != true
                || model["id"]
                    .as_str()
                    .is_some_and(|id| id.eq_ignore_ascii_case(&selected))
        })
        .collect()
}

fn thinking_mode(config: &Value, model: &Value) -> String {
    let id = model["id"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mode = super::section_text(config, "thinking_mode", "low").to_ascii_lowercase();
    if id == "agnes-2.5-pro" {
        return "on".into();
    }
    if model["thinking"] != true
        || matches!(
            mode.as_str(),
            "none" | "off" | "false" | "disabled" | "disable" | "no"
        )
    {
        return "none".into();
    }
    if id == "agnes-3.0-flash" {
        return "on".into();
    }
    if id == "agnes-3.0-flash-max" {
        return match mode.as_str() {
            "high" | "max" | "xhigh" => "xhigh",
            "medium" => "medium",
            _ => "low",
        }
        .into();
    }
    match mode.as_str() {
        "medium" => "medium",
        "high" => "high",
        _ => "low",
    }
    .into()
}

fn thinking_options(model: &Value, mode: &str) -> Value {
    match model["id"].as_str().unwrap_or_default() {
        "agnes-2.5-pro" => json!({}),
        "agnes-3.0-flash" => json!({"chat_template_kwargs":{"enable_thinking":mode!="none"}}),
        "agnes-3.0-flash-max" => {
            let mut options = json!({"chat_template_kwargs":{"enable_thinking":mode!="none"}});
            if mode != "none" {
                options["chat_template_kwargs"]["reasoning_effort"] = json!(mode);
            }
            options
        }
        _ if mode != "none" => {
            json!({"thinking":{"type":"enabled","budget_tokens":match mode { "high" => 8192, "medium" => 4096, _ => 1024 }}})
        }
        _ => json!({}),
    }
}

fn api_key(config: &Value, environment: &Environment) -> Option<(String, String)> {
    super::credential(config, environment, &["AGNES_API_KEY", "AGNES_TOKEN"])
}

fn base_url(config: &Value) -> String {
    super::openai_base(
        &super::section_text(config, "api_url", DEFAULT_URL),
        DEFAULT_URL,
    )
}

fn models(config: &Value) -> Vec<Value> {
    config["model_catalog"]["models"]
        .as_array()
        .cloned()
        .unwrap_or_else(fallback_catalog)
}

fn selected(config: &Value) -> Option<Value> {
    let all = models(config);
    let wanted = super::section_text(config, "selected_model_id", DEFAULT_MODEL);
    all.iter()
        .find(|m| {
            m["id"]
                .as_str()
                .unwrap_or_default()
                .eq_ignore_ascii_case(&wanted)
        })
        .cloned()
        .or_else(|| all.first().cloned())
}

pub(super) fn runtime(config: &Value, environment: &Environment) -> Result<Option<Value>, String> {
    if config["enabled"] == false {
        return Ok(None);
    }
    let Some((key, source)) = api_key(config, environment) else {
        return Ok(None);
    };
    let Some(model) = selected(config) else {
        return Ok(None);
    };
    let mode = thinking_mode(config, &model);
    Ok(Some(json!({
        "source":"agnes","model":model["id"],"model_display_name":model["display_name"],
        "transport":"openai-chat","auth_scheme":"bearer","api_key":key,"credential_source":source,
        "base_url":base_url(config),"endpoint":super::section_text(config,"endpoint","/chat/completions"),
        "max_context_tokens":model["context_length"].as_u64().unwrap_or(super::positive(config,"max_context_tokens",512000)),
        "max_tokens":super::output_limit(config,&model,65536),
        "timeout":super::positive(config,"timeout",60),"temperature":config.get("temperature").cloned().unwrap_or(json!(0.7)),
        "top_p":config.get("top_p").cloned().unwrap_or(json!(1.0)),"thinking_mode":mode,
        "vision":model["vision"],"tool_calling":model["tool_calling"],"supports_thinking":model["thinking"],"extra_body":thinking_options(&model,&mode)
    })))
}

pub(super) fn catalog_request(
    config: &Value,
    environment: &Environment,
) -> Result<RequestPlan, String> {
    let Some((key, _)) = api_key(config, environment) else {
        return Err("Agnes API key is required to refresh its model catalog.".into());
    };
    let mut headers = BTreeMap::new();
    headers.insert("authorization".into(), format!("Bearer {key}"));
    headers.insert("accept".into(), "application/json".into());
    headers.insert("user-agent".into(), "ReverieCLI-Agnes/1.0".into());
    Ok(super::request(
        "GET",
        super::append_path(&base_url(config), "/models"),
        headers,
    ))
}

pub(super) fn parse_catalog(payload: &Value) -> Result<CatalogPage, String> {
    let (raw, next) = super::parse_raw_models(payload)?;
    let text_models: Vec<Value> = raw
        .iter()
        .filter(|model| {
            let modalities = model
                .get("output_modalities")
                .or_else(|| model.get("outputModalities"))
                .and_then(Value::as_array);
            match modalities {
                Some(items) if !items.is_empty() => items
                    .iter()
                    .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("text"))),
                _ => {
                    !model["kind"].as_str().is_some_and(|s| {
                        s.eq_ignore_ascii_case("tti") || s.eq_ignore_ascii_case("ttv")
                    }) && !model["id"].as_str().is_some_and(|id| {
                        let id = id.to_ascii_lowercase();
                        id.starts_with("agnes-image-") || id.starts_with("agnes-video-")
                    })
                }
            }
        })
        .cloned()
        .collect();
    let mut models = super::canonicalize_models("agnes", &text_models);
    for model in &mut models {
        for (field, value) in [
            ("context_length", json!(512000)),
            ("max_output_tokens", json!(65536)),
            ("vision", json!(false)),
            ("thinking", json!(false)),
            ("tool_calling", json!(true)),
        ] {
            if model.get(field).is_none() {
                model[field] = value;
            }
        }
    }
    Ok(CatalogPage {
        models,
        next_page_token: next,
    })
}
