//! Rust integration of the existing OpenCode source. Inventory always comes from its API.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, sync::LazyLock, time::Duration};

mod catalog;
static CATALOG_INSTANCE: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().to_string());
const DEFAULT_URL: &str = "https://opencode.ai/zen/v1";

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("").trim()
}

pub(super) fn valid_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

pub(super) fn base_url(cfg: &Value) -> String {
    let raw = text(cfg, "api_url").trim_end_matches('/');
    let raw = if raw.is_empty() { DEFAULT_URL } else { raw };
    ["/chat/completions", "/responses", "/messages", "/models"]
        .iter()
        .find_map(|suffix| raw.strip_suffix(suffix))
        .unwrap_or(raw)
        .into()
}

fn catalog_url(cfg: &Value) -> String {
    let base = base_url(cfg);
    if reqwest::Url::parse(&base).is_ok_and(|url| {
        url.host_str() == Some("opencode.ai") && url.path().starts_with("/inference/")
    }) {
        format!("{DEFAULT_URL}/models")
    } else {
        format!("{base}/models")
    }
}

fn key(cfg: &Value) -> Option<String> {
    let (source, key) = crate::models::api_key(cfg);
    key.or_else(|| {
        (source == "none")
            .then(|| {
                ["OPENCODE_API_KEY", "OPENCODE_TOKEN"]
                    .into_iter()
                    .find_map(|name| std::env::var(name).ok().filter(|s| !s.trim().is_empty()))
            })
            .flatten()
    })
}

pub(super) fn connection_key(cfg: &Value) -> String {
    let headers = crate::request_identity::connection_identity(cfg);
    Sha256::digest(
        format!(
            "{}\0{}\0{}\0{headers}",
            catalog_url(cfg),
            base_url(cfg),
            key(cfg).unwrap_or_default()
        )
        .as_bytes(),
    )
    .iter()
    .map(|byte| format!("{byte:02x}"))
    .collect()
}

fn cache(cfg: &Value) -> Option<&Value> {
    let cache = &cfg["model_catalog"];
    (cache["connection_key"].as_str() == Some(connection_key(cfg).as_str())
        && cache["models"].is_array())
    .then_some(cache)
}

fn live(cfg: &Value) -> bool {
    cache(cfg).is_some_and(|cache| {
        cache["freshness_id"].as_str() == Some(&CATALOG_INSTANCE) && cache["stale"] != true
    })
}

fn selected(cfg: &Value) -> Option<&Value> {
    cache(cfg)?["models"]
        .as_array()?
        .iter()
        .find(|row| row["id"].as_str() == Some(text(cfg, "selected_model_id")))
}

pub(super) fn unavailable(cfg: &Value) -> &'static str {
    if cfg["enabled"] == false {
        "OpenCode is disabled."
    } else if cache(cfg).is_none() {
        "Refresh the OpenCode API catalog before using this source."
    } else if selected(cfg).is_none() {
        "The selected OpenCode model is absent from the API catalog; refresh and explicitly select an available model."
    } else {
        "The selected OpenCode model has unsupported or incomplete API metadata."
    }
}

fn positive(cfg: &Value, field: &str, default: u64) -> u64 {
    cfg[field].as_u64().filter(|n| *n > 0).unwrap_or(default)
}

pub(super) fn source(config: &Value) -> Value {
    let cfg = &config["opencode"];
    let catalog = cache(cfg);
    let mut models = catalog
        .map(|cache| cache["models"].clone())
        .unwrap_or_else(|| json!([]));
    for model in models.as_array_mut().into_iter().flatten() {
        if let Some(fields) = model.as_object_mut() {
            fields.remove("base_url");
            fields.remove("endpoint");
        }
    }
    let public_url = reqwest::Url::parse(&base_url(cfg))
        .ok()
        .map(|mut url| {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        })
        .unwrap_or_default();
    let row = selected(cfg);
    let preset = crate::request_identity::preset(cfg);
    json!({"id":"opencode","display_name":"OpenCode","active":config["active_model_source"]=="opencode",
        "enabled":cfg["enabled"]!=false,"selected_model_id":text(cfg,"selected_model_id"),
        "selected_reasoning":row.map(|row|reasoning(row,cfg)).unwrap_or_else(||json!({"control":"none","options":[],"value":""})),
        "models":models,"catalog_live":live(cfg),"catalog_stale":catalog.is_some()&&!live(cfg),
        "catalog_status":if live(cfg){"live"}else if catalog.is_some(){"stale"}else{"unavailable"},
        "catalog_fetched_at":catalog.and_then(|c|c["fetched_at"].as_str()),
        "catalog_error":catalog.and_then(|c|c["last_error"].as_str()),
        "api_key_source":if key(cfg).is_none(){"none"}else if text(cfg,"api_key").is_empty(){"env"}else{"config"},
        "config_fields":[
            {"key":"api_key","label":"API key","kind":"secret"},
            {"key":"api_key_env","label":"API key environment variable","kind":"text"},
            {"key":"api_url","label":"API URL","kind":"url"},
            {"key":"client_preset","label":"客户端请求头预设","kind":"choice",
                "choices":["reverie","opencode","codex","claude-code"],
                "labels":{"reverie":"Reverie CLI","opencode":"OpenCode","codex":"Codex","claude-code":"Claude Code"}},
            {"key":"client_name","label":"客户端名称覆盖","kind":"text","optional":true},
            {"key":"user_agent","label":"User-Agent 覆盖","kind":"text","optional":true},
            {"key":"timeout","label":"Timeout (seconds)","kind":"int","min":1,"max":3600},
            {"key":"max_tokens","label":"Maximum output tokens","kind":"int","min":1}],
        "config":{"values":{"api_key_env":text(cfg,"api_key_env"),"api_url":public_url,
            "client_preset":preset,"client_name":text(cfg,"client_name"),"user_agent":text(cfg,"user_agent"),
            "timeout":positive(cfg,"timeout",60),"max_tokens":positive(cfg,"max_tokens",16384)},
            "configured_secrets":{"api_key":!text(cfg,"api_key").is_empty()}}})
}

fn reasoning(row: &Value, cfg: &Value) -> Value {
    let mut value = row["reasoning"].clone();
    let choice = text(cfg, "reasoning_effort");
    value["value"] = json!(if value["options"]
        .as_array()
        .is_some_and(|options| options.iter().any(|o| o["id"] == choice))
    {
        choice
    } else {
        ""
    });
    value
}

pub(super) fn choose(cfg: &mut Value, id: &str, choice: Option<&str>) -> io::Result<()> {
    if !live(cfg) {
        return Err(io::Error::other(
            "Refresh the OpenCode API catalog before selecting a model; stale results cannot authorize a new selection.",
        ));
    }
    let row = cache(cfg).unwrap()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .ok_or_else(|| io::Error::other("OpenCode model is absent from the API catalog."))?;
    if row["selectable"] != true {
        return Err(io::Error::other(
            row["unavailable_reason"]
                .as_str()
                .unwrap_or("Unsupported OpenCode model."),
        ));
    }
    let display = row["display_name"].clone();
    if let Some(choice) = choice.filter(|s| !s.is_empty()) {
        if !row["reasoning"]["options"]
            .as_array()
            .is_some_and(|opts| opts.iter().any(|o| o["id"] == choice))
        {
            return Err(io::Error::other("Unsupported OpenCode reasoning choice."));
        }
        cfg["reasoning_effort"] = json!(choice);
    }
    cfg["selected_model_id"] = json!(id);
    cfg["selected_model_display_name"] = display;
    Ok(())
}

pub(super) fn reference(cfg: &Value) -> Value {
    json!({"source":"opencode","model":text(cfg,"selected_model_id"),"profile_id":""})
}

pub(super) fn session_settings(cfg: &Value) -> Value {
    let mut settings = json!({});
    for field in ["reasoning_effort", "max_tokens", "timeout"] {
        if let Some(value) = cfg.get(field) {
            settings[field] = value.clone();
        }
    }
    settings
}

pub(super) fn apply_session_settings(cfg: &mut Value, settings: &Value) {
    if cfg.is_null() {
        *cfg = json!({});
    }
    for field in ["reasoning_effort", "max_tokens", "timeout"] {
        if let Some(value) = settings.get(field) {
            cfg[field] = value.clone();
        }
    }
}

pub(super) fn runtime(cfg: &Value) -> Option<Value> {
    if cfg["enabled"] == false {
        return None;
    }
    let row = selected(cfg)?;
    if row["selectable"] != true {
        return None;
    }
    let mut model = json!({"model":row["id"],"model_display_name":row["display_name"],
        "model_source":"opencode","provider":row["transport"],"base_url":row["base_url"],
        "endpoint":if row["endpoint"].as_str().unwrap_or("").is_empty(){String::new()}else{
            format!("{}{}",row["base_url"].as_str()?,row["endpoint"].as_str()?)},"api_key":key(cfg).unwrap_or_default(),
        "max_context_tokens":row["context_length"],"max_tokens":positive(cfg,"max_tokens",16384).min(row["max_output_tokens"].as_u64()?),
        "request_timeout":positive(cfg,"timeout",60),"supports_vision":row["vision"],
        "vision_modalities":row["vision_modalities"],"tool_calling":row["tool_calling"],
        "client_preset":crate::request_identity::preset(cfg),"client_name":text(cfg,"client_name"),
        "user_agent":text(cfg,"user_agent"),"custom_headers":cfg.get("custom_headers").cloned().unwrap_or_else(||json!({}))});
    let effort = reasoning(row, cfg)["value"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    if !effort.is_empty() {
        if row["transport"] == "anthropic" {
            model["output_config"] = json!({"effort":effort});
        } else {
            model["reasoning_effort"] = json!(effort);
        }
    }
    Some(model)
}

pub(super) async fn fetch(cfg: &Value, proxy: &str) -> crate::Result<Option<Value>> {
    if cfg["enabled"] == false {
        return Ok(None);
    }
    let url = catalog_url(cfg);
    if !valid_url(&url) {
        return Err("Invalid OpenCode catalog URL.".into());
    }
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(positive(cfg, "timeout", 60).min(60)))
        .redirect(reqwest::redirect::Policy::none());
    if !proxy.is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let headers = crate::request_identity::headers(cfg, &cfg["request_context"])?;
    let mut request = builder
        .build()?
        .get(url)
        .headers(headers)
        .header("accept", "application/json");
    if let Some(key) = key(cfg) {
        request = request.bearer_auth(key);
    }
    let mut response = request.send().await.map_err(|e| e.without_url())?;
    if !response.status().is_success() {
        return Err(format!("OpenCode catalog returned HTTP {}.", response.status()).into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
        if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
            return Err("OpenCode catalog response is too large.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let models = catalog::parse(
        &serde_json::from_slice::<Value>(&bytes)
            .map_err(|_| "OpenCode catalog returned malformed JSON.")?,
        &base_url(cfg),
    )?;
    Ok(Some(
        json!({"connection_key":connection_key(cfg),"models":models,
        "freshness_id":*CATALOG_INSTANCE,"fetched_at":chrono::Utc::now().to_rfc3339(),"stale":false}),
    ))
}

pub(super) fn mark_stale(cfg: &mut Value, message: &str) {
    if cache(cfg).is_some() {
        cfg["model_catalog"]["stale"] = json!(true);
        cfg["model_catalog"]["last_error"] = json!(message);
    }
}

pub(super) fn patch(cfg: &mut Value, payload: &Value) -> io::Result<()> {
    let mut fields = payload["patch"]
        .as_object()
        .cloned()
        .ok_or_else(|| io::Error::other("Provider patch must be an object."))?;
    crate::models::normalize_key_edit(&mut fields)?;
    for (field, value) in &fields {
        let valid = match field.as_str() {
            "api_key" | "api_key_env" | "client_name" | "user_agent" => value
                .as_str()
                .is_some_and(|s| reqwest::header::HeaderValue::from_str(s).is_ok()),
            "api_url" => value.as_str().is_some_and(|s| s.is_empty() || valid_url(s)),
            "client_preset" => value
                .as_str()
                .is_some_and(|s| crate::request_identity::PRESETS.contains(&s)),
            "custom_headers" => crate::request_identity::validate_custom(value).is_ok(),
            "timeout" => value.as_u64().is_some_and(|n| (1..=3600).contains(&n)),
            "max_tokens" => value.as_u64().is_some_and(|n| n > 0),
            _ => false,
        };
        if !valid {
            return Err(io::Error::other(format!(
                "Invalid OpenCode setting: {field}"
            )));
        }
    }
    if cfg.is_null() {
        *cfg = json!({});
    }
    if !cfg.is_object() {
        return Err(io::Error::other("Invalid OpenCode configuration."));
    }
    if let Some(clear) = payload.get("clearFields") {
        let clear = clear
            .as_array()
            .ok_or_else(|| io::Error::other("Unknown secret field."))?;
        if clear
            .iter()
            .any(|f| f != "api_key" && f != "custom_headers")
        {
            return Err(io::Error::other("Unknown secret field."));
        }
        for field in clear {
            cfg[field.as_str().unwrap()] = if field == "custom_headers" {
                json!({})
            } else {
                json!("")
            };
        }
    }
    cfg.as_object_mut().unwrap().extend(fields);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn available() -> Value {
        let mut cfg = json!({"api_key":"synthetic","selected_model_id":"new"});
        let rows = catalog::parse(
            &json!({"data":[{"id":"new","recommended_api":"responses",
            "limit":{"context":12000,"output":1000},"tool_calling":true,
            "input_modalities":["text"]}]}),
            DEFAULT_URL,
        )
        .unwrap();
        cfg["model_catalog"] = json!({"connection_key":connection_key(&cfg),"models":rows,
            "freshness_id":*CATALOG_INSTANCE});
        cfg
    }

    #[test]
    fn public_catalog_and_legacy_urls_do_not_expose_embedded_credentials() {
        let mut cfg = available();
        cfg["api_url"] = json!("https://user:URL_SECRET@example.test/catalog?token=QUERY_SECRET");
        cfg["model_catalog"]["connection_key"] = json!(connection_key(&cfg));
        cfg["model_catalog"]["models"][0]["base_url"] =
            json!("https://user:ROUTE_SECRET@example.test/native");
        let public = source(&json!({"opencode":cfg}));
        let encoded = public.to_string();
        for secret in ["URL_SECRET", "QUERY_SECRET", "ROUTE_SECRET"] {
            assert!(
                !encoded.contains(secret),
                "{secret} leaked in ordinary source response"
            );
        }
        assert!(public["models"][0].get("base_url").is_none());
        assert!(public["models"][0].get("endpoint").is_none());
        assert_eq!(
            public["config"]["values"]["api_url"],
            "https://example.test/catalog"
        );
    }

    #[test]
    fn stale_results_never_authorize_selection_and_connections_never_share_inventory() {
        let mut cfg = available();
        assert_eq!(
            runtime(&cfg).unwrap()["endpoint"],
            format!("{DEFAULT_URL}/responses")
        );
        choose(&mut cfg, "new", None).unwrap();
        mark_stale(&mut cfg, "OpenCode catalog returned HTTP 503.");
        assert!(!live(&cfg));
        assert!(choose(&mut cfg, "new", None).is_err());
        assert_eq!(runtime(&cfg).unwrap()["model"], "new");
        for (field, value) in [
            ("api_url", "http://localhost:9999/api"),
            ("api_key", "changed"),
            ("client_preset", "codex"),
            ("client_name", "changed"),
            ("user_agent", "changed"),
        ] {
            let mut changed = cfg.clone();
            changed[field] = json!(value);
            assert!(cache(&changed).is_none(), "{field}");
            assert!(runtime(&changed).is_none(), "{field}");
        }
    }

    #[test]
    fn malformed_catalogs_fail_and_unknown_protocols_remain_explicit() {
        for modalities in [json!([]), json!([42]), json!(["audio/wav"])] {
            let rows = catalog::parse(&json!({"data":[{"id":"unsupported-input","recommended_api":"chat-completions",
                "limit":{"context":1000,"output":100},"tool_calling":false,"input_modalities":modalities}]}),DEFAULT_URL).unwrap();
            assert_eq!(rows[0]["selectable"], false, "{modalities}");
        }
        for bad in [
            json!({}),
            json!({"data":{}}),
            json!({"data":[{}]}),
            json!({"data":[{"id":"duplicate"},{"id":"duplicate"}]}),
        ] {
            assert!(catalog::parse(&bad, DEFAULT_URL).is_err());
        }
        let rows = catalog::parse(&json!({"data":[{"id":"unrecognized"}]}), DEFAULT_URL).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["selectable"], false);
        assert_eq!(rows[0]["transport"], "");
        assert!(rows[0]["context_length"].is_null());
        assert!(
            catalog::parse(&json!({"data":[]}), DEFAULT_URL)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn messages_reasoning_effort_uses_anthropic_output_config() {
        let mut cfg = json!({"selected_model_id":"messages-model","reasoning_effort":"high"});
        let rows = catalog::parse(
            &json!({"data":[{"id":"messages-model","recommended_api":"messages",
                "limit":{"context":12000,"output":1000},"tool_calling":true,
                "input_modalities":["text"],
                "capabilities":{"reasoning":{"effort":["low","high"]}}}]}),
            DEFAULT_URL,
        )
        .unwrap();
        cfg["model_catalog"] = json!({"connection_key":connection_key(&cfg),"models":rows,
            "freshness_id":*CATALOG_INSTANCE});
        let model = runtime(&cfg).expect("supported Messages model should resolve");
        assert_eq!(model["provider"], "anthropic");
        assert_eq!(model["output_config"], json!({"effort":"high"}));
        assert!(model.get("reasoning_effort").is_none());
    }

    #[test]
    fn profile_read_is_nonmutating_and_explicit_edit_preserves_unknown_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let profiles = dir.path().join("Providers");
        std::fs::create_dir(&profiles).unwrap();
        let profile = profiles.join("OpenCode.json");
        crate::config::atomic_json(
            &path,
            &json!({"provider_files":{"opencode":"OpenCode.json"},
            "untouched":{"keep":true}}),
        )
        .unwrap();
        crate::config::atomic_json(
            &profile,
            &json!({"provider_id":"opencode","extension":{"keep":42},
            "chat":{"api_url":DEFAULT_URL,"custom_extra":"keep"}}),
        )
        .unwrap();
        let store = crate::config::ConfigStore::at(path.clone());
        let original = std::fs::read(&profile).unwrap();
        let root = std::fs::read(&path).unwrap();
        assert_eq!(
            store.effective().unwrap()["opencode"]["custom_extra"],
            "keep"
        );
        assert_eq!(std::fs::read(&profile).unwrap(), original);
        store
            .update_provider("opencode", false, |cfg| {
                patch(cfg, &json!({"patch":{"client_preset":"codex"}}))
            })
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), root);
        let saved: Value = serde_json::from_slice(&std::fs::read(&profile).unwrap()).unwrap();
        assert_eq!(saved["extension"]["keep"], 42);
        assert_eq!(saved["chat"]["custom_extra"], "keep");
        assert_eq!(saved["chat"]["client_preset"], "codex");
        assert!(std::fs::read_dir(&profiles).unwrap().count() > 1);
    }
}
