use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DEFAULT_URL: &str = "https://aihubmix.com/v1";
const DEFAULT_MODEL: &str = "gpt-5.5-free";

pub(super) fn fallback_catalog() -> Vec<Value> {
    [
        ("gpt-5.5-free", "GPT-5.5 Free", "medium"),
        ("gpt-5.5-free-high", "GPT-5.5 Free High", "high"),
        ("gpt-5.5-free-low", "GPT-5.5 Free Low", "low"),
        ("gpt-4o-free", "GPT-4o Free", ""),
        ("gpt-4.1-free", "GPT-4.1 Free", ""),
    ].into_iter().map(|(id, name, reasoning)| json!({
        "id":id,"display_name":name,"transport":"openai-chat","context_length":128000,
        "max_output_tokens":16384,"reasoning_variant":reasoning,"reasoning":!reasoning.is_empty(),
        "vision":true,"tool_calling":true,"catalog_source":"builtin"
    })).collect()
}

fn api_key(config: &Value, environment: &Environment) -> Option<(String, String)> {
    super::credential(config, environment, &["AIHUBMIX_API_KEY", "AIHUBMIX_TOKEN"])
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
    let wanted =
        super::section_text(config, "selected_model_id", DEFAULT_MODEL).to_ascii_lowercase();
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
    let mut out = json!({
        "source":"aihubmix","model":model["id"],"model_display_name":model["display_name"],
        "transport":"openai-chat","auth_scheme":"bearer","api_key":key,"credential_source":source,
        "base_url":base_url(config),"endpoint":super::section_text(config,"endpoint","/chat/completions"),
        "max_context_tokens":model["context_length"].as_u64().unwrap_or(super::positive(config,"max_context_tokens",128000)),
        "max_tokens":super::output_limit(config,&model,16384),"timeout":super::positive(config,"timeout",60),
        "temperature":config.get("temperature").cloned().unwrap_or(json!(0.7)),"top_p":config.get("top_p").cloned().unwrap_or(json!(1.0)),
        "vision":model["vision"],"tool_calling":model["tool_calling"],"reasoning":model["reasoning"],
        "reasoning_variant":model["reasoning_variant"]
    });
    if let Some(headers) = config.get("custom_headers") {
        out["custom_headers"] = headers.clone();
    }
    Ok(Some(out))
}

pub(super) fn catalog_request(
    config: &Value,
    environment: &Environment,
) -> Result<RequestPlan, String> {
    let Some((key, _)) = api_key(config, environment) else {
        return Err("AIhubMix API key is required to refresh its model catalog.".into());
    };
    let mut headers = BTreeMap::new();
    headers.insert("authorization".into(), format!("Bearer {key}"));
    headers.insert("accept".into(), "application/json".into());
    Ok(super::request(
        "GET",
        super::append_path(&base_url(config), "/models"),
        headers,
    ))
}

pub(super) fn parse_catalog(payload: &Value) -> Result<CatalogPage, String> {
    let (raw, next) = super::parse_raw_models(payload)?;
    Ok(CatalogPage {
        models: super::canonicalize_models("aihubmix", raw),
        next_page_token: next,
    })
}
