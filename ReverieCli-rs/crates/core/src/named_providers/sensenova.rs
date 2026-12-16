use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROOT: &str = "https://token.sensenova.cn";
const DEFAULT_MODEL: &str = "deepseek-v4-flash";

pub(super) fn fallback_catalog() -> Vec<Value> {
    [
        ("deepseek-v4-flash", "DeepSeek V4 Flash", 1048576u64, 65536u64, false, true, "effort", true, Value::Null),
        ("deepseek-flash", "DeepSeek Flash", 1048576, 65536, false, true, "provider-managed", true, Value::Null),
        ("glm-5.2", "GLM-5.2", 1048576, 131072, false, true, "provider-managed", true, Value::Null),
        ("kimi-k3", "Kimi K3", 1048576, 65536, false, true, "provider-managed", true, json!(1.0)),
        ("sensenova-6.8-flash-lite", "SenseNova 6.8 Flash Lite", 262144, 65536, true, true, "provider-managed", true, Value::Null),
        ("sensenova-6.8-flash", "SenseNova 6.8 Flash", 262144, 65536, true, true, "provider-managed", true, Value::Null),
        ("glm-5.3", "GLM-5.3", 1048576, 131072, false, true, "provider-managed", false, Value::Null),
    ].into_iter().map(|(id, name, context, output, vision, thinking, control, can_disable, temperature)| json!({
        "id":id,"display_name":name,"transport":"anthropic","context_length":context,"max_output_tokens":output,
        "vision":vision,"thinking":thinking,"thinking_control":control,"supports_thinking_disable":can_disable,
        "fixed_temperature":temperature,"tool_calling":true,"catalog_source":"builtin",
        "thinking_options":if control == "effort" { thinking_options() } else { json!([]) },
        "default_thinking_choice":if control == "effort" { "medium" } else { "" }
    })).collect()
}

fn thinking_options() -> Value {
    json!([
        {"id":"none","label":"Non-think","description":"Disable reasoning tokens for faster direct replies."},
        {"id":"low","label":"Low","description":"Low-effort reasoning with lower latency."},
        {"id":"medium","label":"Medium","description":"Provider-recommended balanced reasoning."},
        {"id":"high","label":"High","description":"Detailed reasoning for complex prompts."}
    ])
}

fn normalized_effort(config: &Value) -> String {
    let raw = super::section_text(config, "reasoning_effort", "medium")
        .to_ascii_lowercase()
        .replace('_', "-");
    match raw.as_str() {
        "off" | "false" | "0" | "no" | "non-think" | "nonthink" | "no-thinking" | "none" => "none",
        "light" | "low" => "low",
        "med" | "medium" => "medium",
        "high" => "high",
        "max" => "max",
        _ => "medium",
    }
    .into()
}

fn api_key(config: &Value, environment: &Environment) -> Option<(String, String)> {
    super::credential(config, environment, &["SENSENOVA_API_KEY", "SENSE_API_KEY"])
}

fn sdk_base(config: &Value) -> String {
    let mut base = super::secure_url(&super::section_text(config, "api_url", ROOT), ROOT);
    for suffix in ["/chat/completions", "/messages"] {
        if base.to_ascii_lowercase().ends_with(suffix) {
            base.truncate(base.len() - suffix.len());
            break;
        }
    }
    if !base.to_ascii_lowercase().ends_with("/v1") {
        base.push_str("/v1");
    }
    base.trim_end_matches('/').to_owned()
}

fn messages_base(config: &Value) -> String {
    let mut base = sdk_base(config);
    if base.to_ascii_lowercase().ends_with("/v1") {
        base.truncate(base.len() - 3);
    }
    base.trim_end_matches('/').to_owned()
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
    let cached = config["model_catalog"]["models"].as_array().is_some();
    all.iter().find(|m| m["id"].as_str().unwrap_or_default().eq_ignore_ascii_case(&wanted)).cloned()
        .or_else(|| if cached { all.first().cloned() } else { Some(json!({
            "id":wanted,"display_name":super::section_text(config,"selected_model_display_name",&wanted),
            "context_length":super::positive(config,"max_context_tokens",1048576),
            "max_output_tokens":super::positive(config,"max_tokens",65536),
            "vision":false,"thinking":true,"thinking_control":"provider-managed","tool_calling":true
        })) })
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
    let control = model["thinking_control"].as_str().unwrap_or("none");
    let effort = normalized_effort(config);
    let supports_thinking = model["thinking"].as_bool().unwrap_or(false);
    let mut runtime = json!({
        "source":"sensenova","model":model["id"],"model_display_name":model["display_name"],
        "transport":"anthropic","auth_scheme":"bearer","api_key":key,"credential_source":source,
        "base_url":messages_base(config),"endpoint":"/v1/messages",
        "max_context_tokens":model["context_length"].as_u64().unwrap_or(super::positive(config,"max_context_tokens",1048576)),
        "max_tokens":super::output_limit(config,&model,65536),
        "timeout":super::positive(config,"timeout",300),"temperature":model["fixed_temperature"].as_f64().map(|v|json!(v)).unwrap_or_else(||config.get("temperature").cloned().unwrap_or(json!(0.6))),
        "reasoning_effort":effort,"supports_thinking":supports_thinking,"thinking_control":control,
        "supports_thinking_disable":model["supports_thinking_disable"],"vision":model["vision"],"tool_calling":model["tool_calling"]
    });
    if supports_thinking {
        if effort == "none" {
            if model["supports_thinking_disable"].as_bool().unwrap_or(true) {
                runtime["thinking"] = json!({"type":"disabled"});
            }
        } else if control == "effort" {
            runtime["thinking"] = json!({"type":"adaptive"});
            runtime["output_config"] = json!({"effort":effort});
        }
    }
    Ok(Some(runtime))
}

pub(super) fn catalog_request(
    config: &Value,
    environment: &Environment,
) -> Result<RequestPlan, String> {
    let Some((key, _)) = api_key(config, environment) else {
        return Err("SenseNova API key is required to refresh its model catalog.".into());
    };
    let mut headers = BTreeMap::new();
    headers.insert("authorization".into(), format!("Bearer {key}"));
    headers.insert("accept".into(), "application/json".into());
    Ok(super::request(
        "GET",
        super::append_path(&sdk_base(config), "/models"),
        headers,
    ))
}

pub(super) fn parse_catalog(payload: &Value) -> Result<CatalogPage, String> {
    let (raw, next) = super::parse_raw_models(payload)?;
    let text_models: Vec<Value> = raw
        .iter()
        .filter(|model| {
            let output = model.get("output_modalities").and_then(Value::as_array);
            output.is_none_or(|items| {
                items.is_empty()
                    || items.iter().any(|value| {
                        value
                            .as_str()
                            .is_some_and(|item| item.eq_ignore_ascii_case("text"))
                    })
            })
        })
        .cloned()
        .collect();
    let mut models = super::canonicalize_models("sensenova", &text_models);
    for model in &mut models {
        let Some(id) = model.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(raw_model) = text_models.iter().find(|item| {
            ["id", "model", "name"]
                .iter()
                .find_map(|key| item.get(*key).and_then(Value::as_str))
                .is_some_and(|raw_id| raw_id.eq_ignore_ascii_case(id))
        }) else {
            continue;
        };
        model["transport"] = json!("anthropic");
        if let Some(modalities) = raw_model.get("input_modalities").and_then(Value::as_array) {
            model["vision"] = json!(modalities.iter().any(|value| {
                value
                    .as_str()
                    .is_some_and(|item| item.eq_ignore_ascii_case("image"))
            }));
        }
        if let Some(features) = raw_model
            .get("supported_features")
            .and_then(Value::as_array)
        {
            let reasoning = features.iter().any(|value| {
                value
                    .as_str()
                    .is_some_and(|item| item.eq_ignore_ascii_case("reasoning"))
            });
            model["thinking"] = json!(reasoning);
            model["tool_calling"] = json!(features.iter().any(|value| {
                value
                    .as_str()
                    .is_some_and(|item| item.eq_ignore_ascii_case("tools"))
            }));
            if !reasoning {
                model["thinking_control"] = json!("none");
                model["thinking_options"] = json!([]);
                model["default_thinking_choice"] = json!("");
            } else if !model
                .get("thinking_control")
                .is_some_and(|value| value.is_string())
            {
                model["thinking_control"] = json!("provider-managed");
            }
        } else if !model
            .get("thinking")
            .is_some_and(|value| value.is_boolean())
        {
            model["thinking"] = json!(false);
            model["thinking_control"] = json!("none");
        }
        if !model
            .get("tool_calling")
            .is_some_and(|value| value.is_boolean())
        {
            model["tool_calling"] = json!(true);
        }
    }
    Ok(CatalogPage {
        models,
        next_page_token: next,
    })
}
