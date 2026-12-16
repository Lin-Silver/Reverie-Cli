use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROOT: &str = "https://generativelanguage.googleapis.com";
const DEFAULT_MODEL: &str = "gemini-3.8-flash";

pub(super) fn fallback_catalog() -> Vec<Value> {
    vec![
        json!({"id":DEFAULT_MODEL,"display_name":"Gemini 3.8 Flash","transport":"gemini",
        "context_length":1048576,"max_output_tokens":16384,"vision":true,"tool_calling":true,
        "catalog_source":"builtin"}),
    ]
}

fn api_key(config: &Value, environment: &Environment) -> Option<(String, String)> {
    super::credential(config, environment, &["GOOGLE_API_KEY", "GEMINI_API_KEY"])
}

fn base_and_version(config: &Value) -> (String, String) {
    let raw = super::secure_url(&super::section_text(config, "api_url", ROOT), ROOT);
    let (without_fragment, fragment) = raw.split_once('#').unwrap_or((&raw, ""));
    let (path, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    let last = path.rsplit('/').next().unwrap_or_default();
    if last.starts_with('v') && last.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {
        let mut base = path[..path.len() - last.len() - 1]
            .trim_end_matches('/')
            .to_owned();
        if !query.is_empty() {
            base.push('?');
            base.push_str(query);
        }
        if !fragment.is_empty() {
            base.push('#');
            base.push_str(fragment);
        }
        (base, last.to_owned())
    } else {
        (raw, "v1beta".into())
    }
}

fn models(config: &Value) -> Vec<Value> {
    config["model_catalog"]["models"]
        .as_array()
        .cloned()
        .unwrap_or_else(fallback_catalog)
}

fn selected(config: &Value) -> Option<Value> {
    let all = models(config);
    let wanted = super::section_text(config, "selected_model_id", DEFAULT_MODEL)
        .trim_start_matches("models/")
        .to_owned();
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
    let (base, version) = base_and_version(config);
    let mut runtime = json!({
        "source":"gemini","model":model["id"],"model_display_name":model["display_name"],
        "transport":"gemini","auth_scheme":"x-goog-api-key","api_key":key,"credential_source":source,
        "base_url":super::append_path(&base, &format!("/{version}")),"api_version":version,"endpoint":"",
        "max_context_tokens":model["context_length"].as_u64().unwrap_or(super::positive(config,"max_context_tokens",1048576)),
        "max_tokens":super::output_limit(config,&model,16384),
        "timeout":super::positive(config,"timeout",180),"vision":model["vision"],"tool_calling":model["tool_calling"]
    });
    if let Some(level) = config["thinking"]
        .as_str()
        .map(|value| value.to_ascii_lowercase())
        && matches!(level.as_str(), "minimal" | "low" | "medium" | "high")
    {
        runtime["thinking"] =
            json!({"thinkingLevel":level.to_ascii_uppercase(),"includeThoughts":true});
    }
    Ok(Some(runtime))
}

pub(super) fn catalog_request_page(
    config: &Value,
    environment: &Environment,
    page_token: Option<&str>,
) -> Result<RequestPlan, String> {
    let Some((key, _)) = api_key(config, environment) else {
        return Err("Gemini API key is required to refresh its model catalog.".into());
    };
    let (base, version) = base_and_version(config);
    let mut headers = BTreeMap::new();
    headers.insert("x-goog-api-key".into(), key);
    headers.insert("accept".into(), "application/json".into());
    let url = super::append_path(&base, &format!("/{version}/models"));
    let url = page_token
        .map(|token| super::append_query_parameter(&url, "pageToken", token))
        .unwrap_or(url);
    Ok(super::request("GET", url, headers))
}

pub(super) fn parse_catalog(payload: &Value) -> Result<CatalogPage, String> {
    let (raw, next) = super::parse_raw_models(payload)?;
    let supported: Vec<Value> = raw
        .iter()
        .filter(|item| {
            let actions = item
                .get("supportedGenerationMethods")
                .or_else(|| item.get("supported_generation_methods"))
                .or_else(|| item.get("supportedActions"))
                .or_else(|| item.get("supported_actions"))
                .and_then(Value::as_array);
            actions.is_none_or(|items| {
                items.is_empty()
                    || items.iter().any(|v| {
                        v.as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case("generateContent"))
                    })
            })
        })
        .cloned()
        .collect();
    Ok(CatalogPage {
        models: super::canonicalize_models("gemini", &supported),
        next_page_token: next,
    })
}
