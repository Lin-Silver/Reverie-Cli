use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[path = "named_providers/agnes.rs"]
pub mod agnes;
#[path = "named_providers/aihubmix.rs"]
pub mod aihubmix;
#[path = "named_providers/codex.rs"]
pub mod codex;
#[path = "named_providers/gemini.rs"]
pub mod gemini;
#[path = "named_providers/sensenova.rs"]
pub mod sensenova;

pub const SOURCE_IDS: &[&str] = &["codex", "aihubmix", "agnes", "sensenova", "gemini"];
pub type Environment = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestPlan {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CatalogPage {
    pub models: Vec<Value>,
    pub next_page_token: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogPolicy {
    LocalCodexFiles,
    ExplicitRefresh,
    LiveOnMissingOrTtl { ttl_seconds: u64 },
    ExplicitRefreshWithTtl { ttl_seconds: u64 },
}

pub fn catalog_policy(source: &str) -> Result<CatalogPolicy, String> {
    match source {
        "codex" => Ok(CatalogPolicy::LocalCodexFiles),
        "aihubmix" => Ok(CatalogPolicy::ExplicitRefresh),
        "agnes" => Ok(CatalogPolicy::LiveOnMissingOrTtl { ttl_seconds: 300 }),
        "sensenova" => Ok(CatalogPolicy::ExplicitRefreshWithTtl { ttl_seconds: 60 }),
        "gemini" => Ok(CatalogPolicy::ExplicitRefreshWithTtl { ttl_seconds: 300 }),
        _ => Err(format!("Unsupported named provider source {source}.")),
    }
}

fn section<'a>(config: &'a Value, source: &str) -> &'a Value {
    config.get(source).unwrap_or(&Value::Null)
}

fn title(source: &str) -> &'static str {
    match source {
        "codex" => "Codex",
        "aihubmix" => "AIhubMix",
        "agnes" => "Agnes",
        "sensenova" => "SenseNova",
        "gemini" => "Gemini",
        _ => "",
    }
}

pub fn runtime_config(
    config: &Value,
    source: &str,
    environment: &Environment,
    codex_auth: Option<&Value>,
) -> Result<Option<Value>, String> {
    let provider = section(config, source);
    match source {
        "codex" => codex::runtime(provider, environment, codex_auth),
        "aihubmix" => aihubmix::runtime(provider, environment),
        "agnes" => agnes::runtime(provider, environment),
        "sensenova" => sensenova::runtime(provider, environment),
        "gemini" => gemini::runtime(provider, environment),
        _ => Err(format!("Unsupported named provider source {source}.")),
    }
}

pub fn catalog_request(
    config: &Value,
    source: &str,
    environment: &Environment,
) -> Result<Option<RequestPlan>, String> {
    catalog_page_request(config, source, environment, None)
}

pub fn catalog_page_request(
    config: &Value,
    source: &str,
    environment: &Environment,
    page_token: Option<&str>,
) -> Result<Option<RequestPlan>, String> {
    let provider = section(config, source);
    match source {
        "codex" if page_token.is_none() => Ok(None),
        "codex" => Err("Codex local model catalogs do not have remote pages.".into()),
        "aihubmix" if page_token.is_none() => {
            aihubmix::catalog_request(provider, environment).map(Some)
        }
        "agnes" if page_token.is_none() => agnes::catalog_request(provider, environment).map(Some),
        "sensenova" if page_token.is_none() => {
            sensenova::catalog_request(provider, environment).map(Some)
        }
        "gemini" => gemini::catalog_request_page(provider, environment, page_token).map(Some),
        "aihubmix" | "agnes" | "sensenova" => Err(format!(
            "Provider source {source} does not use remote catalog pagination."
        )),
        _ => Err(format!("Unsupported named provider source {source}.")),
    }
}

pub fn generation_request(
    config: &Value,
    environment: &Environment,
    codex_auth: Option<&Value>,
) -> Result<RequestPlan, String> {
    codex::generation_request(section(config, "codex"), environment, codex_auth)
}

pub fn parse_catalog(source: &str, payload: &Value) -> Result<CatalogPage, String> {
    match source {
        "codex" => codex::parse_catalog(payload),
        "aihubmix" => aihubmix::parse_catalog(payload),
        "agnes" => agnes::parse_catalog(payload),
        "sensenova" => sensenova::parse_catalog(payload),
        "gemini" => gemini::parse_catalog(payload),
        _ => Err(format!("Unsupported named provider source {source}.")),
    }
}

pub fn source_view(config: &Value, source: &str) -> Value {
    if !SOURCE_IDS.contains(&source) {
        return Value::Null;
    }
    let provider = section(config, source);
    let cached = provider["model_catalog"]["models"].as_array();
    let models = cached
        .map(|models| canonicalize_models(source, models))
        .unwrap_or_else(|| match source {
            "codex" => codex::fallback_catalog(),
            "aihubmix" => aihubmix::fallback_catalog(),
            "agnes" => agnes::visible_fallback(provider),
            "sensenova" => sensenova::fallback_catalog(),
            "gemini" => gemini::fallback_catalog(),
            _ => Vec::new(),
        });
    let key_configured = provider["api_key"]
        .as_str()
        .is_some_and(|v| !v.trim().is_empty())
        || provider["api_key_env"]
            .as_str()
            .is_some_and(|v| !v.trim().is_empty());
    json!({
        "id":source,
        "display_name":title(source),
        "active":config["active_model_source"] == source,
        "enabled":provider["enabled"].as_bool().unwrap_or(true),
        "selected_model_id":provider["selected_model_id"],
        "api_key_configured":key_configured,
        "catalog_live":cached.is_some(),
        "models":models,
    })
}

pub fn session_reference(config: &Value, source: &str) -> Value {
    let model = section(config, source)["selected_model_id"]
        .as_str()
        .unwrap_or_default();
    json!({"source":source,"model":model,"profile_id":""})
}

pub fn session_settings(config: &Value, source: &str) -> Value {
    let provider = section(config, source);
    let allowed: &[&str] = match source {
        "codex" => &["reasoning_effort", "max_context_tokens", "timeout"],
        "aihubmix" | "agnes" => &[
            "reasoning_effort",
            "thinking_mode",
            "max_context_tokens",
            "max_tokens",
            "timeout",
            "temperature",
            "top_p",
        ],
        "sensenova" => &[
            "reasoning_effort",
            "thinking_mode",
            "max_context_tokens",
            "max_tokens",
            "timeout",
            "temperature",
            "top_p",
            "top_k",
            "min_p",
            "presence_penalty",
            "repetition_penalty",
        ],
        "gemini" => &[
            "reasoning_effort",
            "thinking",
            "max_context_tokens",
            "max_tokens",
            "timeout",
            "temperature",
            "top_p",
        ],
        _ => &[],
    };
    Map::from_iter(allowed.iter().filter_map(|key| {
        provider
            .get(*key)
            .map(|value| ((*key).to_owned(), value.clone()))
    }))
    .into()
}

pub fn patch_config(config: &mut Value, source: &str, patch: &Value) -> Result<(), String> {
    let allowed: &[&str] = match source {
        "codex" => &[
            "enabled",
            "selected_model_id",
            "selected_model_display_name",
            "api_url",
            "endpoint",
            "auth_mode",
            "api_key",
            "api_key_env",
            "custom_headers",
            "reasoning_effort",
            "max_context_tokens",
            "timeout",
        ],
        "aihubmix" => &[
            "enabled",
            "selected_model_id",
            "selected_model_display_name",
            "api_url",
            "endpoint",
            "api_key",
            "api_key_env",
            "max_context_tokens",
            "timeout",
            "max_tokens",
            "temperature",
            "top_p",
        ],
        "agnes" => &[
            "enabled",
            "selected_model_id",
            "selected_model_display_name",
            "api_url",
            "endpoint",
            "api_key",
            "api_key_env",
            "max_context_tokens",
            "timeout",
            "max_tokens",
            "temperature",
            "top_p",
            "thinking_mode",
            "live_model_list",
        ],
        "sensenova" => &[
            "enabled",
            "selected_model_id",
            "selected_model_display_name",
            "api_url",
            "endpoint",
            "api_key",
            "api_key_env",
            "max_context_tokens",
            "timeout",
            "max_tokens",
            "temperature",
            "top_p",
            "top_k",
            "min_p",
            "presence_penalty",
            "repetition_penalty",
            "reasoning_effort",
        ],
        "gemini" => &[
            "enabled",
            "selected_model_id",
            "selected_model_display_name",
            "api_url",
            "api_key",
            "api_key_env",
            "timeout",
            "max_context_tokens",
            "max_tokens",
        ],
        _ => return Err(format!("Unsupported named provider source {source}.")),
    };
    let changes = patch
        .as_object()
        .ok_or("Provider patch must be an object.")?;
    for key in changes.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("Unsupported {source} configuration field {key}."));
        }
    }
    for (key, value) in changes {
        if matches!(
            key.as_str(),
            "api_key"
                | "api_key_env"
                | "api_url"
                | "endpoint"
                | "selected_model_id"
                | "selected_model_display_name"
                | "auth_mode"
                | "reasoning_effort"
                | "thinking_mode"
        ) && !value.is_string()
        {
            return Err(format!("{source}.{key} must be a string."));
        }
        if key == "enabled" && !value.is_boolean() {
            return Err(format!("{source}.enabled must be a boolean."));
        }
        if source == "codex" && key == "custom_headers" {
            codex::validate_custom_headers(value)?;
        }
    }
    let root = config
        .as_object_mut()
        .ok_or("Provider config root must be an object.")?;
    let target = root.entry(source).or_insert_with(|| json!({}));
    let section = target
        .as_object_mut()
        .ok_or("Provider configuration must be an object.")?;
    for (key, value) in changes {
        section.insert(key.clone(), value.clone());
    }
    Ok(())
}

pub(super) fn request(method: &str, url: String, headers: BTreeMap<String, String>) -> RequestPlan {
    RequestPlan {
        method: method.into(),
        url,
        headers,
    }
}

pub(super) fn parse_raw_models(payload: &Value) -> Result<(&Vec<Value>, Option<String>), String> {
    if let Some(models) = payload.as_array() {
        return Ok((models, None));
    }
    let models = ["data", "models", "results"]
        .iter()
        .find_map(|key| payload.get(*key).and_then(Value::as_array))
        .ok_or("Model catalog response must contain a model array.")?;
    let next = ["nextPageToken", "next_page_token"]
        .iter()
        .find_map(|key| payload.get(*key).and_then(Value::as_str))
        .map(str::to_owned);
    Ok((models, next))
}

pub(super) fn canonicalize_models(source: &str, raw_models: &[Value]) -> Vec<Value> {
    const PUBLIC_FIELDS: &[&str] = &[
        "description",
        "transport",
        "context_length",
        "context_window",
        "max_context_tokens",
        "max_output_tokens",
        "max_tokens",
        "vision",
        "input_modalities",
        "output_modalities",
        "reasoning",
        "reasoning_variant",
        "reasoning_levels",
        "reasoning_effort",
        "thinking",
        "thinking_control",
        "thinking_options",
        "default_thinking_choice",
        "supports_thinking_disable",
        "fixed_temperature",
        "supported_features",
        "supported_sampling_parameters",
        "tool_calling",
        "visibility",
        "free",
        "paid_only",
        "temperature",
        "top_p",
        "top_k",
        "min_p",
        "presence_penalty",
        "repetition_penalty",
    ];
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for raw in raw_models {
        let Some(object) = raw.as_object() else {
            continue;
        };
        let id = ["id", "model", "name"]
            .iter()
            .find_map(|key| raw.get(*key).and_then(Value::as_str))
            .unwrap_or_default()
            .trim();
        if id.is_empty() || !seen.insert(id.to_ascii_lowercase()) {
            continue;
        }
        let canonical_id = id.strip_prefix("models/").unwrap_or(id);
        let known = known_model(source, canonical_id);
        let mut model = known
            .as_ref()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for key in PUBLIC_FIELDS {
            let projected = object.get(*key).and_then(|value| {
                if *key == "thinking_options" {
                    public_thinking_options(value)
                } else {
                    public_metadata_value(value)
                }
            });
            if let Some(value) = projected {
                model.insert((*key).into(), value);
            }
        }
        let display = ["display_name", "displayName", "name"]
            .iter()
            .find_map(|key| raw.get(*key).and_then(Value::as_str))
            .unwrap_or(canonical_id);
        model.insert("id".into(), json!(canonical_id));
        model.insert("display_name".into(), json!(display));
        model.insert("catalog_source".into(), json!("api"));
        for (dst, keys) in [
            (
                "context_length",
                &[
                    "context_length",
                    "context_window",
                    "inputTokenLimit",
                    "max_context_tokens",
                ][..],
            ),
            (
                "max_output_tokens",
                &["max_output_tokens", "outputTokenLimit", "max_output_length"][..],
            ),
        ] {
            if let Some(value) = keys.iter().find_map(|key| {
                raw.get(*key)
                    .and_then(|value| {
                        value
                            .as_u64()
                            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                    })
                    .filter(|value| *value > 0)
            }) {
                model.insert(dst.into(), json!(value));
            }
        }
        if source == "gemini" && !model.contains_key("vision") {
            model.insert("vision".into(), json!(canonical_id.starts_with("gemini-")));
        }
        models.push(Value::Object(model));
    }
    models.sort_by(|a, b| {
        a["id"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .cmp(&b["id"].as_str().unwrap_or_default().to_ascii_lowercase())
    });
    models
}

fn known_model(source: &str, model_id: &str) -> Option<Value> {
    let fallback = match source {
        "codex" => codex::fallback_catalog(),
        "aihubmix" => aihubmix::fallback_catalog(),
        "agnes" => agnes::fallback_catalog(),
        "sensenova" => sensenova::fallback_catalog(),
        "gemini" => gemini::fallback_catalog(),
        _ => Vec::new(),
    };
    fallback.into_iter().find(|model| {
        model["id"]
            .as_str()
            .is_some_and(|id| id.eq_ignore_ascii_case(model_id))
    })
}

fn public_metadata_value(value: &Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::Bool(_) | Value::Number(_) | Value::String(_) => Some(value.clone()),
        Value::Array(items)
            if items.iter().all(|item| {
                matches!(item, Value::Bool(_) | Value::Number(_) | Value::String(_))
            }) =>
        {
            Some(value.clone())
        }
        _ => None,
    }
}

fn public_thinking_options(value: &Value) -> Option<Value> {
    Some(Value::Array(
        value
            .as_array()?
            .iter()
            .filter_map(|option| {
                option
                    .get("id")?
                    .as_str()
                    .filter(|id| !id.trim().is_empty())?;
                Some(Value::Object(
                    ["id", "label", "description"]
                        .into_iter()
                        .filter_map(|key| {
                            option
                                .get(key)
                                .and_then(Value::as_str)
                                .map(|value| (key.into(), json!(value)))
                        })
                        .collect(),
                ))
            })
            .collect(),
    ))
}

pub(super) fn section_text(section: &Value, key: &str, fallback: &str) -> String {
    section
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

pub(super) fn credential(
    section: &Value,
    environment: &Environment,
    names: &[&str],
) -> Option<(String, String)> {
    if let Some(value) = section
        .get("api_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some((value.to_owned(), "config".into()));
    }
    if let Some(name) = section
        .get("api_key_env")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return environment
            .get(name)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|value| (value.to_owned(), format!("env:{name}")));
    }
    for name in names {
        if let Some(value) = environment
            .get(*name)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some((value.to_owned(), format!("env:{name}")));
        }
    }
    None
}

pub(super) fn secure_url(raw: &str, fallback: &str) -> String {
    let mut url = raw.trim().trim_end_matches('/').to_owned();
    if url.is_empty() {
        url = fallback.to_owned();
    }
    if !url.contains("://") {
        url = format!("https://{url}");
    }
    url
}

pub(super) fn openai_base(raw: &str, fallback: &str) -> String {
    let mut base = secure_url(raw, fallback);
    for suffix in ["/v1/chat/completions", "/chat/completions"] {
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

pub(super) fn append_path(base: &str, path: &str) -> String {
    let (before_fragment, fragment) = base.split_once('#').unwrap_or((base, ""));
    let (base_path, query) = before_fragment
        .split_once('?')
        .unwrap_or((before_fragment, ""));
    let joined = if base_path
        .to_ascii_lowercase()
        .ends_with(&path.to_ascii_lowercase())
    {
        base_path.to_owned()
    } else {
        format!("{}{}", base_path.trim_end_matches('/'), path)
    };
    let mut result = joined;
    if !query.is_empty() {
        result.push('?');
        result.push_str(query);
    }
    if !fragment.is_empty() {
        result.push('#');
        result.push_str(fragment);
    }
    result
}

pub(super) fn append_query_parameter(base: &str, name: &str, value: &str) -> String {
    let (before_fragment, fragment) = base.split_once('#').unwrap_or((base, ""));
    let separator = if before_fragment.contains('?') {
        '&'
    } else {
        '?'
    };
    let mut result = format!(
        "{before_fragment}{separator}{}={}",
        query_component(name),
        query_component(value)
    );
    if !fragment.is_empty() {
        result.push('#');
        result.push_str(fragment);
    }
    result
}

fn query_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

pub(super) fn positive(value: &Value, key: &str, default: u64) -> u64 {
    value
        .get(key)
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .filter(|n| *n > 0)
        .unwrap_or(default)
}

pub(super) fn output_limit(config: &Value, model: &Value, default: u64) -> u64 {
    positive(config, "max_tokens", default).min(positive(model, "max_output_tokens", default))
}
