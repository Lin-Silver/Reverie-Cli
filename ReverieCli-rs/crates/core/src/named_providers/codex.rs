use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const DEFAULT_URL: &str = "https://chatgpt.com/backend-api/codex";
const DEFAULT_CONTEXT: u64 = 272000;
const CLIENT_VERSION: &str = "0.144.2";

pub(super) fn fallback_catalog() -> Vec<Value> {
    [
        ("gpt-5.6-sol", "GPT-5.6 Sol", "Highest-capability Codex model for complex, polished work.", "list"),
        ("gpt-5.6-terra", "GPT-5.6 Terra", "General-purpose Codex workhorse for everyday development.", "list"),
        ("gpt-5.6-luna", "GPT-5.6 Luna", "Codex model optimized for clear, repeatable work.", "list"),
        ("gpt-5.5", "GPT-5.5", "Frontier model for complex coding, research, and real-world work.", "list"),
        ("gpt-5.4", "GPT-5.4", "Strong model for everyday coding.", "list"),
        ("gpt-5.4-mini", "GPT-5.4-Mini", "Small, fast, and cost-efficient model for simpler coding tasks.", "list"),
        ("codex-auto-review", "Codex Auto Review", "Automatic approval review model for Codex.", "hide"),
    ].into_iter().map(|(id, display_name, description, visibility)| json!({
        "id":id,"display_name":display_name,"description":description,"transport":"codex",
        "context_length":DEFAULT_CONTEXT,"reasoning_levels":["low","medium","high","xhigh"],
        "reasoning":true,"vision":true,"tool_calling":true,"visibility":visibility,"catalog_source":"builtin"
    })).collect()
}

pub fn auth_file_path(home: &Path) -> PathBuf {
    home.join(".codex").join("auth.json")
}
pub fn models_cache_path(home: &Path) -> PathBuf {
    home.join(".codex").join("models_cache.json")
}

pub fn read_auth_file(path: &Path) -> Result<Option<Value>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|_| "Codex auth file could not be read.")?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| "Codex auth file is not valid JSON.")?;
    if !value.is_object() {
        return Err("Codex auth file must contain an object.".into());
    }
    Ok(Some(value))
}

fn auth_token(auth: Option<&Value>) -> Option<(String, Option<String>)> {
    let raw = auth?;
    if let Some(key) = raw
        .get("OPENAI_API_KEY")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some((key.to_owned(), None));
    }
    let tokens = raw.get("tokens")?;
    let access = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let account = tokens
        .get("account_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Some((access, account))
}

fn parse_url(raw: &str) -> Result<reqwest::Url, String> {
    let mut url =
        reqwest::Url::parse(raw).map_err(|_| "Codex endpoint is not a valid HTTP(S) URL.")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("Codex endpoint is not a valid HTTP(S) URL.".into());
    }
    url.set_fragment(None);
    Ok(url)
}

fn official(url: &reqwest::Url) -> bool {
    matches!(
        url.host_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "chatgpt.com" | "chat.openai.com"
    )
}

fn base(config: &Value) -> Result<reqwest::Url, String> {
    let mut url = parse_url(&super::secure_url(
        &super::section_text(config, "api_url", DEFAULT_URL),
        DEFAULT_URL,
    ))?;
    let path = url.path().trim_end_matches('/');
    let path =
        if official(&url) && (path.is_empty() || path.eq_ignore_ascii_case("/backend-api")) {
            "/backend-api/codex"
        } else {
            path
        }
        .to_owned();
    url.set_path(&path);
    Ok(url)
}

fn request_url(config: &Value) -> Result<reqwest::Url, String> {
    let mut url = base(config)?;
    let endpoint = config["endpoint"].as_str().unwrap_or_default().trim();
    let endpoint = if matches!(
        endpoint.to_ascii_lowercase().as_str(),
        "none" | "off" | "default" | "clear"
    ) {
        ""
    } else {
        endpoint
    };
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        let mut url = parse_url(endpoint)?;
        let path = url.path().trim_end_matches('/').to_owned();
        url.set_path(&path);
        return Ok(url);
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    if endpoint.is_empty() {
        if path.to_ascii_lowercase().ends_with("/responses") {
            return Ok(url);
        }
        if path.to_ascii_lowercase().ends_with("/models") {
            path.truncate(path.len() - "/models".len());
        }
        path.push_str("/responses");
    } else {
        let relative = parse_url(&format!(
            "http://relative.invalid/{}",
            endpoint.trim_start_matches('/')
        ))?;
        for suffix in ["/responses", "/models"] {
            if path.to_ascii_lowercase().ends_with(suffix) {
                path.truncate(path.len() - suffix.len());
                break;
            }
        }
        let addition = relative.path().trim_matches('/');
        if !addition.is_empty()
            && !path
                .to_ascii_lowercase()
                .ends_with(&format!("/{}", addition.to_ascii_lowercase()))
        {
            path.push('/');
            path.push_str(addition);
        }
        if let Some(query) = relative.query().filter(|query| !query.is_empty()) {
            url.set_query(Some(query));
        }
    }
    url.set_path(&path);
    Ok(url)
}

fn credentials(
    config: &Value,
    environment: &Environment,
    auth: Option<&Value>,
    address: &reqwest::Url,
) -> (String, String, Option<String>) {
    let mode = super::section_text(config, "auth_mode", "auto")
        .to_ascii_lowercase()
        .replace('-', "_");
    let mode = match mode.as_str() {
        "local" | "codex_cli" => "codex",
        "key" | "bearer" => "api_key",
        "anonymous" | "off" => "none",
        "codex" | "api_key" | "none" => mode.as_str(),
        _ => "auto",
    };
    if mode == "none" {
        return (String::new(), "none".into(), None);
    }
    let env_name = config
        .get("api_key_env")
        .and_then(Value::as_str)
        .unwrap_or("CODEX_PROXY_API_KEY")
        .trim();
    let key = config["api_key"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            environment
                .get(env_name)
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });
    let is_official = official(address);
    let use_key = mode == "api_key" || (mode == "auto" && !is_official && key.is_some());
    if use_key {
        return (key.unwrap_or_default(), "api_key".into(), None);
    }
    if let Some((token, account)) = auth_token(auth) {
        return (token, "codex".into(), account);
    }
    (String::new(), mode.into(), None)
}

fn models(config: &Value) -> Vec<Value> {
    config["model_catalog"]["models"]
        .as_array()
        .cloned()
        .unwrap_or_else(fallback_catalog)
}

fn selected(config: &Value) -> Option<Value> {
    let wanted = super::section_text(config, "selected_model_id", "");
    if wanted.is_empty() {
        return None;
    }
    let all = models(config);
    if let Some(model) = all.iter().find(|m| {
        m["id"]
            .as_str()
            .unwrap_or_default()
            .eq_ignore_ascii_case(&wanted)
    }) {
        return Some(model.clone());
    }
    Some(
        json!({"id":wanted,"display_name":super::section_text(config,"selected_model_display_name",&wanted),
        "context_length":super::positive(config,"max_context_tokens",DEFAULT_CONTEXT),"reasoning_levels":["minimal","low","medium","high","xhigh"],"vision":true,"tool_calling":true}),
    )
}

pub(super) fn validate_custom_headers(value: &Value) -> Result<(), String> {
    let headers = value
        .as_object()
        .ok_or("Codex custom_headers must be an object.")?;
    let mut seen = std::collections::HashSet::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| "Invalid Codex custom header name.")?;
        reqwest::header::HeaderValue::from_str(
            value
                .as_str()
                .ok_or("Codex custom header values must be strings.")?,
        )
        .map_err(|_| "Invalid Codex custom header value.")?;
        if [
            "authorization",
            "chatgpt-account-id",
            "content-type",
            "accept",
            "host",
            "content-length",
            "transfer-encoding",
        ]
        .contains(&lower.as_str())
        {
            return Err("Codex custom headers cannot replace protocol authentication, account or transport headers.".into());
        }
        if !seen.insert(lower) {
            return Err("Codex custom header names conflict ignoring case.".into());
        }
    }
    Ok(())
}

fn user_agent(config: &Value) -> String {
    let candidate = config["model_catalog"]["client_version"]
        .as_str()
        .unwrap_or_default()
        .trim();
    let (core, suffix) = candidate
        .split_once(['-', '+'])
        .map_or((candidate, None), |(core, suffix)| (core, Some(suffix)));
    let parts: Vec<_> = core.split('.').collect();
    let valid = parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && suffix.is_none_or(|suffix| {
            !suffix.is_empty()
                && suffix
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        });
    let version = if valid { candidate } else { CLIENT_VERSION };
    format!(
        "codex_cli_rs/{version} ({} unknown; {}) Reverie/{}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        env!("CARGO_PKG_VERSION")
    )
}

fn header_plan(
    config: &Value,
    environment: &Environment,
    auth: Option<&Value>,
) -> Result<RequestPlan, String> {
    if let Some(headers) = config.get("custom_headers") {
        validate_custom_headers(headers)?;
    }
    let url = request_url(config)?;
    let (key, mode, account) = credentials(config, environment, auth, &url);
    if mode != "none" && key.is_empty() {
        return Err("Codex authentication is unavailable for the configured auth_mode.".into());
    }
    let is_official = official(&url);
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    headers.insert("accept".into(), "text/event-stream".into());
    headers.insert("content-type".into(), "application/json".into());
    headers.insert(
        "user-agent".into(),
        if is_official {
            user_agent(config)
        } else {
            format!("Reverie/{}", env!("CARGO_PKG_VERSION"))
        },
    );
    if !key.is_empty() {
        headers.insert("authorization".into(), format!("Bearer {key}"));
    }
    if is_official && mode != "api_key" && mode != "none" {
        headers.insert("originator".into(), "codex_cli_rs".into());
        if let Some(account) = account {
            headers.insert("chatgpt-account-id".into(), account);
        }
    }
    if let Some(extra) = config["custom_headers"].as_object() {
        for (name, value) in extra {
            if let Some(value) = value.as_str() {
                let lower = name.to_ascii_lowercase();
                let existing: Vec<String> = headers
                    .keys()
                    .filter(|k| k.eq_ignore_ascii_case(name))
                    .cloned()
                    .collect();
                for key in existing {
                    headers.remove(&key);
                }
                headers.insert(lower, value.to_owned());
            }
        }
    }
    Ok(super::request("POST", url.into(), headers))
}

pub(super) fn runtime(
    config: &Value,
    environment: &Environment,
    auth: Option<&Value>,
) -> Result<Option<Value>, String> {
    if let Some(headers) = config.get("custom_headers") {
        validate_custom_headers(headers)?;
    }
    if config["enabled"] == false {
        return Ok(None);
    }
    let Some(model) = selected(config) else {
        return Ok(None);
    };
    let request = request_url(config)?;
    let (key, mode, account) = credentials(config, environment, auth, &request);
    if mode != "none" && key.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        json!({"source":"codex","model":model["id"],"model_display_name":model["display_name"],
        "transport":"codex","auth_scheme":if mode=="none" {"none"} else {"bearer"},"api_key":key,"auth_mode":mode,
        "account_id":account,"official_backend":official(&request),"base_url":base(config)?.as_str(),"endpoint":config["endpoint"],"wire_url":request.as_str(),
        "max_context_tokens":model["context_length"].as_u64().unwrap_or(super::positive(config,"max_context_tokens",DEFAULT_CONTEXT)),
        "timeout":super::positive(config,"timeout",1200),"reasoning_effort":super::section_text(config,"reasoning_effort","medium"),
        "vision":model["vision"].as_bool().unwrap_or(true),"tool_calling":model["tool_calling"].as_bool().unwrap_or(true),
        "reasoning_levels":model["reasoning_levels"].clone()}),
    ))
}

pub(super) fn generation_request(
    config: &Value,
    environment: &Environment,
    auth: Option<&Value>,
) -> Result<RequestPlan, String> {
    header_plan(config, environment, auth)
}

pub(super) fn parse_catalog(payload: &Value) -> Result<CatalogPage, String> {
    let rows = payload
        .get("models")
        .and_then(Value::as_array)
        .or_else(|| payload.as_array())
        .ok_or("Codex local model catalog must contain a model array.")?;
    let fallback = fallback_catalog();
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for raw in rows {
        let Some(object) = raw.as_object() else {
            continue;
        };
        if object.get("supported_in_api").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let id = raw
            .get("slug")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if id.is_empty() || !seen.insert(id.to_ascii_lowercase()) {
            continue;
        }
        let known = fallback.iter().find(|model| {
            model["id"]
                .as_str()
                .is_some_and(|value| value.eq_ignore_ascii_case(id))
        });
        let context = int_field(raw, "context_window")
            .map(|value| {
                let percent = int_field(raw, "effective_context_window_percent").unwrap_or(0);
                if (1..=100).contains(&percent) {
                    ((value as u128 * percent as u128 / 100) as u64).max(1)
                } else {
                    value
                }
            })
            .filter(|value| *value > 0)
            .or_else(|| known.and_then(|model| model["context_length"].as_u64()))
            .unwrap_or(DEFAULT_CONTEXT);
        let mut reasoning_levels = Vec::new();
        if let Some(items) = raw
            .get("supported_reasoning_levels")
            .and_then(Value::as_array)
        {
            for item in items {
                let level = item
                    .get("effort")
                    .and_then(Value::as_str)
                    .or_else(|| item.as_str())
                    .unwrap_or_default()
                    .trim();
                if !level.is_empty()
                    && !reasoning_levels
                        .iter()
                        .any(|existing: &String| existing.eq_ignore_ascii_case(level))
                {
                    reasoning_levels.push(level.to_owned());
                }
            }
        }
        if reasoning_levels.is_empty() {
            reasoning_levels = known
                .and_then(|model| model["reasoning_levels"].as_array())
                .map(|values| {
                    values
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_else(|| {
                    vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()]
                });
        }
        let display = raw
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| known.and_then(|model| model["display_name"].as_str()))
            .unwrap_or(id);
        let description = raw
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| known.and_then(|model| model["description"].as_str()))
            .unwrap_or("");
        let visibility = raw
            .get("visibility")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| known.and_then(|model| model["visibility"].as_str()))
            .unwrap_or("list");
        let mut model = known
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (key, value) in object {
            model.insert(key.clone(), value.clone());
        }
        model.insert("id".into(), json!(id));
        model.insert("display_name".into(), json!(display));
        model.insert("description".into(), json!(description));
        model.insert("transport".into(), json!("codex"));
        model.insert("context_length".into(), json!(context));
        model.insert("reasoning_levels".into(), json!(reasoning_levels));
        model.insert("visibility".into(), json!(visibility));
        model.insert("catalog_source".into(), json!("codex_local"));
        models.push(Value::Object(model));
    }
    let mut models = super::canonicalize_models("codex", &models);
    for model in &mut models {
        model["catalog_source"] = json!("codex_local");
    }
    Ok(CatalogPage {
        models,
        next_page_token: None,
    })
}

fn int_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(|item| {
        item.as_u64()
            .or_else(|| item.as_str().and_then(|text| text.parse().ok()))
    })
}
