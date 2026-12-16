use super::*;
use crate::named_providers::{self as adapters, Environment};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub(crate) fn supported(source: &str) -> bool {
    adapters::SOURCE_IDS.contains(&source)
}

pub(crate) fn environment(config: &Value, source: &str) -> Environment {
    let cfg = &config[source];
    if cfg["api_key"]
        .as_str()
        .is_some_and(|key| !key.trim().is_empty())
    {
        return Environment::new();
    }
    let defaults: &[&str] = match source {
        "aihubmix" => &["AIHUBMIX_API_KEY", "AIHUBMIX_TOKEN"],
        "agnes" => &["AGNES_API_KEY", "AGNES_TOKEN"],
        "sensenova" => &["SENSENOVA_API_KEY", "SENSE_API_KEY"],
        "gemini" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        "codex" => &["CODEX_PROXY_API_KEY"],
        _ => &[],
    };
    let names = match cfg.get("api_key_env").and_then(Value::as_str) {
        Some(name) if !name.trim().is_empty() => vec![name.trim()],
        Some(_) if source == "codex" => vec![],
        _ => defaults.to_vec(),
    };
    names
        .into_iter()
        .filter_map(|name| env::var(name).ok().map(|value| (name.into(), value)))
        .collect()
}

fn codex_file(cache: bool) -> io::Result<PathBuf> {
    if let Some(path) = env::var_os("CODEX_HOME").filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path).join(if cache {
            "models_cache.json"
        } else {
            "auth.json"
        }));
    }
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(name)
        .map(|home| {
            if cache {
                adapters::codex::models_cache_path(&PathBuf::from(home))
            } else {
                adapters::codex::auth_file_path(&PathBuf::from(home))
            }
        })
        .ok_or_else(|| io::Error::other("Codex home directory is unavailable."))
}

pub(crate) fn runtime(config: &Value, source: &str) -> Result<Option<Value>> {
    let environment = environment(config, source);
    let auth = if source == "codex"
        && !matches!(
            config[source]["auth_mode"].as_str(),
            Some("api_key" | "key" | "bearer" | "none" | "off" | "anonymous")
        ) {
        adapters::codex::read_auth_file(&codex_file(false)?)?
    } else {
        None
    };
    runtime_with(config, source, &environment, auth.as_ref())
}

pub(super) fn runtime_with(
    config: &Value,
    source: &str,
    environment: &Environment,
    auth: Option<&Value>,
) -> Result<Option<Value>> {
    let (effective, _) =
        effective_with(config, source, environment, chrono::Utc::now().timestamp())?;
    let Some(mut model) = adapters::runtime_config(&effective, source, environment, auth)? else {
        return Ok(None);
    };
    model["provider"] = model["transport"].clone();
    model["request_timeout"] = model["timeout"].clone();
    model["model_source"] = json!(source);
    model["supports_vision"] = model["vision"].clone();
    if let (Some(model_limit), Some(user_limit)) = (
        model["max_context_tokens"].as_u64(),
        config[source]["max_context_tokens"]
            .as_u64()
            .filter(|n| *n > 0),
    ) {
        model["max_context_tokens"] = json!(model_limit.min(user_limit));
    }
    if let Some(limit) = model["max_tokens"].as_u64() {
        model["max_output_tokens"] = json!(limit);
    }
    if source == "codex" {
        let plan = adapters::generation_request(&effective, environment, auth)?;
        model["wire_url"] = json!(plan.url);
        model["native_headers"] = json!(plan.headers);
        model["reasoning"] = json!({"effort":model["reasoning_effort"],"summary":"detailed"});
        model["include"] = json!(["reasoning.encrypted_content"]);
    }
    Ok(Some(model))
}

pub(crate) fn summary(config: &Value, source: &str) -> Value {
    let view = view(config, source);
    let selected = view["selected_model_id"].as_str().unwrap_or_default();
    let row = view["models"].as_array().and_then(|rows| {
        rows.iter().find(|row| {
            row["id"]
                .as_str()
                .is_some_and(|id| id.eq_ignore_ascii_case(selected))
        })
    });
    row.map(|row| json!({"id":row["id"],"profile_id":"","display_name":row["display_name"],"provider":row["transport"]})).unwrap_or(Value::Null)
}

pub(crate) fn choose(
    source: &str,
    cfg: &mut Value,
    id: &str,
    choice: Option<&str>,
) -> io::Result<()> {
    let root = json!({source:cfg});
    let view = view(&root, source);
    let row = view["models"]
        .as_array()
        .and_then(|rows| {
            rows.iter().find(|row| {
                row["id"]
                    .as_str()
                    .is_some_and(|model| model.eq_ignore_ascii_case(id))
            })
        })
        .ok_or_else(|| io::Error::other("Selected provider model is unavailable."))?;
    if !cfg.is_object() {
        *cfg = json!({});
    }
    cfg["selected_model_id"] = row["id"].clone();
    cfg["selected_model_display_name"] = row["display_name"].clone();
    if let Some(choice) = choice {
        let key = if source == "gemini" {
            "thinking"
        } else {
            "reasoning_effort"
        };
        cfg[key] = json!(choice);
        if source == "agnes" {
            cfg["thinking_mode"] = json!(choice);
        }
    }
    Ok(())
}

pub(crate) fn apply_settings(source: &str, cfg: &mut Value, settings: &Value) {
    let allowed = adapters::session_settings(&json!({source:settings}), source);
    if let Some(settings) = allowed.as_object() {
        for (name, value) in settings {
            cfg[name] = value.clone();
        }
    }
}

pub(crate) fn patch(cfg: &mut Value, source: &str, payload: &Value) -> io::Result<()> {
    let mut fields = payload["patch"]
        .as_object()
        .cloned()
        .ok_or_else(|| io::Error::other("Provider patch must be an object."))?;
    normalize_key_edit(&mut fields)?;
    for (name, value) in &fields {
        let valid = match name.as_str() {
            "timeout" | "max_tokens" | "max_context_tokens" => value
                .as_u64()
                .is_some_and(|n| n > 0 && n <= i64::MAX as u64),
            "temperature" => value.as_f64().is_some_and(|n| (0.0..=2.0).contains(&n)),
            "top_p" | "min_p" => value.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n)),
            "top_k" => value.as_u64().is_some(),
            "presence_penalty" => value.as_f64().is_some_and(|n| (-2.0..=2.0).contains(&n)),
            "repetition_penalty" => value.as_f64().is_some_and(|n| n > 0.0),
            _ => true,
        };
        if !valid {
            return Err(io::Error::other(format!(
                "Invalid {source} setting: {name}"
            )));
        }
    }
    let mut root = json!({source:cfg});
    adapters::patch_config(&mut root, source, &Value::Object(fields)).map_err(io::Error::other)?;
    *cfg = root[source].take();
    Ok(())
}

fn connection_key_with(config: &Value, source: &str, environment: &Environment) -> Result<String> {
    let cfg = &config[source];
    let value = if let Some(plan) = adapters::catalog_request(config, source, environment)? {
        json!({"source":source,"url":plan.url,"endpoint":cfg["endpoint"],"credential":plan.headers.get("authorization").or_else(||plan.headers.get("x-goog-api-key"))})
    } else {
        json!({"source":source,"api_url":cfg["api_url"],"endpoint":cfg["endpoint"],"auth_mode":cfg["auth_mode"]})
    };
    Ok(Sha256::digest(value.to_string().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(crate) fn connection_key(config: &Value, source: &str) -> Result<String> {
    connection_key_with(config, source, &environment(config, source))
}

fn effective_with(
    config: &Value,
    source: &str,
    environment: &Environment,
    now: i64,
) -> Result<(Value, &'static str)> {
    let mut effective = config.clone();
    let cache = &config[source]["model_catalog"];
    let status = if !cache["models"].is_array() {
        "missing"
    } else if cache["connection_key"].as_str().is_none() {
        "unbound"
    } else if !connection_key_with(config, source, environment)
        .is_ok_and(|key| cache["connection_key"] == key)
    {
        "connection_changed"
    } else {
        let ttl = match adapters::catalog_policy(source)? {
            adapters::CatalogPolicy::ExplicitRefreshWithTtl { ttl_seconds }
            | adapters::CatalogPolicy::LiveOnMissingOrTtl { ttl_seconds } => Some(ttl_seconds),
            _ => None,
        };
        if ttl.is_some_and(|ttl| {
            cache["fetched_at"]
                .as_i64()
                .is_none_or(|at| at > now || now.saturating_sub(at) as u64 >= ttl)
        }) {
            "expired"
        } else {
            "fresh"
        }
    };
    if status != "fresh"
        && let Some(cfg) = effective[source].as_object_mut()
    {
        cfg.remove("model_catalog");
    }
    Ok((effective, status))
}

pub(crate) fn view(config: &Value, source: &str) -> Value {
    let env = if config[source]["model_catalog"]["connection_key"].is_string() {
        environment(config, source)
    } else {
        Environment::new()
    };
    let (effective, status) = effective_with(config, source, &env, chrono::Utc::now().timestamp())
        .unwrap_or_else(|_| (json!({}), "invalid"));
    let mut view = adapters::source_view(&effective, source);
    view["catalog_status"] = json!(status);
    view["catalog_live"] = json!(status == "fresh");
    view
}

pub(crate) async fn fetch(config: &Value, source: &str, force: bool) -> Result<Value> {
    let policy = adapters::catalog_policy(source)?;
    let environment = environment(config, source);
    if !force
        && effective_with(config, source, &environment, chrono::Utc::now().timestamp())?.1
            == "fresh"
    {
        return Ok(config[source]["model_catalog"].clone());
    }
    if matches!(policy, adapters::CatalogPolicy::LocalCodexFiles) {
        let path = codex_file(true)?;
        let payload = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(config[source]["model_catalog"].clone());
            }
            Err(_) => return Err("Codex local model cache could not be read.".into()),
        };
        let page = adapters::parse_catalog(source, &payload)?;
        return Ok(
            json!({"models":page.models,"client_version":payload["client_version"],"connection_key":connection_key_with(config,source,&environment)?,"fetched_at":chrono::Utc::now().timestamp()}),
        );
    }
    let mut builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30));
    if let Some(proxy) = config["api_proxy"]
        .as_str()
        .filter(|proxy| !proxy.trim().is_empty())
    {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let client = builder.build()?;
    let mut models = Vec::new();
    let mut token = None;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..100 {
        let plan = if token.is_none() {
            adapters::catalog_request(config, source, &environment)?
        } else {
            adapters::catalog_page_request(config, source, &environment, token.as_deref())?
        }
        .ok_or("Provider catalog request is unavailable.")?;
        let mut request = client.request(
            reqwest::Method::from_bytes(plan.method.as_bytes())?,
            plan.url,
        );
        for (name, value) in plan.headers {
            request = request.header(name, value);
        }
        let mut response = request
            .send()
            .await
            .map_err(|error| error.without_url())?
            .error_for_status()
            .map_err(|error| error.without_url())?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| error.without_url())?
        {
            if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
                return Err("Provider catalog response is too large.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let page = adapters::parse_catalog(source, &serde_json::from_slice::<Value>(&bytes)?)?;
        models.extend(page.models);
        token = page.next_page_token;
        let Some(next) = token.as_ref() else {
            return Ok(
                json!({"models":models,"connection_key":connection_key_with(config,source,&environment)?,"fetched_at":chrono::Utc::now().timestamp()}),
            );
        };
        if !seen.insert(next.clone()) {
            return Err("Provider catalog repeated a page token.".into());
        }
    }
    Err("Provider catalog exceeded its page limit.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_identity_tracks_resolved_key_route_ttl_and_authoritative_empty_inventory() {
        let env_a = Environment::from_iter([("FIXED_NAME".into(), "synthetic-A".into())]);
        let env_b = Environment::from_iter([("FIXED_NAME".into(), "synthetic-B".into())]);
        let mut config = json!({"sensenova":{"api_key_env":"FIXED_NAME","api_url":"http://127.0.0.1:1","selected_model_id":"tenant-only"}});
        config["sensenova"]["model_catalog"] = json!({"models":[{"id":"tenant-only","context_length":9999,"max_output_tokens":50}],"connection_key":connection_key_with(&config,"sensenova",&env_a).unwrap(),"fetched_at":100});
        let (effective, status) = effective_with(&config, "sensenova", &env_a, 120).unwrap();
        assert_eq!(status, "fresh");
        assert_eq!(
            adapters::source_view(&effective, "sensenova")["models"][0]["id"],
            "tenant-only"
        );
        let (changed, status) = effective_with(&config, "sensenova", &env_b, 120).unwrap();
        assert_eq!(status, "connection_changed");
        assert!(changed["sensenova"].get("model_catalog").is_none());
        let mut route = config.clone();
        route["sensenova"]["api_url"] = json!("http://127.0.0.1:2");
        assert_eq!(
            effective_with(&route, "sensenova", &env_a, 120).unwrap().1,
            "connection_changed"
        );
        assert_eq!(
            effective_with(&config, "sensenova", &env_a, 160).unwrap().1,
            "expired"
        );
        config["sensenova"]["model_catalog"]["models"] = json!([]);
        let (empty, status) = effective_with(&config, "sensenova", &env_a, 120).unwrap();
        assert_eq!(status, "fresh");
        assert_eq!(
            adapters::source_view(&empty, "sensenova")["models"],
            json!([])
        );
    }

    #[test]
    fn messages_runtime_preserves_native_options_caps_and_dynamic_credentials() {
        let config = json!({"sensenova":{"api_key_env":"EXPLICIT_FIXTURE","selected_model_id":"deepseek-v4-flash","max_tokens":321,"reasoning_effort":"high","top_p":0.2}});
        let env = Environment::from_iter([("EXPLICIT_FIXTURE".into(), "synthetic-key".into())]);
        let model = runtime_with(&config, "sensenova", &env, None)
            .unwrap()
            .unwrap();
        assert_eq!(model["provider"], "anthropic");
        assert_eq!(model["auth_scheme"], "bearer");
        assert_eq!(model["model_source"], "sensenova");
        assert_eq!(model["max_tokens"], 321);
        assert_eq!(model["max_output_tokens"], 321);
        assert_eq!(model["thinking"], json!({"type":"adaptive"}));
        assert_eq!(model["output_config"]["effort"], "high");
        assert!(model.get("top_p").is_none());
        assert!(
            runtime_with(&config, "sensenova", &Environment::new(), None)
                .unwrap()
                .is_none()
        );
        let saved = super::super::capture(
            &json!({"active_model_source":"sensenova","sensenova":config["sensenova"]}),
        );
        assert!(!saved.to_string().contains("synthetic-key"));
        assert!(saved["provider_settings"].get("api_key_env").is_none());
    }

    #[test]
    fn saved_selection_and_invalid_patch_cannot_change_the_provider() {
        let defaults = json!({"sensenova":{"selected_model_id":"sensenova-6.8-flash","api_key":"synthetic-key"}});
        let mut saved = super::super::capture(
            &json!({"active_model_source":"sensenova","sensenova":defaults["sensenova"]}),
        );
        saved["model_ref"]["model"] = json!("deleted-model");
        assert!(super::super::resolve(&defaults, &saved).is_err());
        for value in [json!(0), json!(-1), json!("321"), json!(1.5)] {
            let mut cfg = defaults["sensenova"].clone();
            assert!(
                patch(
                    &mut cfg,
                    "sensenova",
                    &json!({"patch":{"max_tokens":value}})
                )
                .is_err()
            );
            assert_eq!(cfg, defaults["sensenova"]);
        }
    }
}
