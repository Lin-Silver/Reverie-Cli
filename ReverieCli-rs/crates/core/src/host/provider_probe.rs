use super::*;
use crate::{custom_providers as custom, modelscope, nvidia, opencode};
use std::time::{Duration, Instant};

impl KernelHost {
    pub(super) async fn probe_providers(&self, payload: &Value) -> Result<(&'static str, Value)> {
        let keys = match &payload["keys"] {
            Value::Null => Vec::new(),
            Value::Array(keys) => keys
                .iter()
                .map(|key| {
                    key.as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or("Invalid provider key.")
                })
                .collect::<std::result::Result<Vec<_>, _>>()?,
            _ => return Err("Provider keys must be an array.".into()),
        };
        let selected = |key: &str| keys.is_empty() || keys.contains(&key);
        let config = Arc::new(lock(&self.kernel)?.global_effective()?);
        let mut rows = Vec::new();
        for view in models::sources(&config)["sources"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(source) = view["id"].as_str() else {
                continue;
            };
            if matches!(source, "custom" | "standard") || !selected(source) {
                continue;
            }
            let cfg = &config[source];
            let (configured, url) = match source {
                "nvidia" => (nvidia::key(cfg).is_some(), nvidia::base_url(cfg)),
                "modelscope" => (modelscope::key(cfg).is_some(), modelscope::base_url(cfg)),
                "opencode" => (true, opencode::base_url(cfg)),
                "codex" => (false, String::new()),
                _ => (
                    cfg["api_key"]
                        .as_str()
                        .is_some_and(|v| !v.trim().is_empty())
                        || !models::named::environment(&config, source).is_empty(),
                    cfg["base_url"].as_str().unwrap_or_default().to_owned(),
                ),
            };
            rows.push((json!({"key":source,"name":view["display_name"],"kind":"builtin","source":source,
                "provider_id":"","format_label":view["display_name"],"base_url":public_origin(&url),
                "key_state":if source=="opencode"{"n/a"}else if configured{"set"}else{"missing"},
                "active":view["active"]==true,"enabled":view["enabled"]!=false,
                "probeable":source!="codex","probe_note":if source=="codex"{"No public catalog endpoint."}else{""}}),None));
        }
        for record in config["custom_providers"]["providers"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(id) = record["id"].as_str() else {
                continue;
            };
            let key = format!("custom:{id}");
            if !selected(&key) {
                continue;
            }
            let view = custom::views::provider(&config, record);
            rows.push((json!({"key":key,"name":view["name"],"kind":"custom","source":"custom","provider_id":id,
                "format_label":view["format_label"],"base_url":public_origin(view["base_url"].as_str().unwrap_or_default()),
                "key_state":if view["api_key_configured"]!=true{"missing"}else if view["api_key_source"]=="env"{"env"}else{"set"},
                "active":view["active"],"enabled":view["enabled"],"probeable":true,"probe_note":""}),Some(record.clone())));
        }
        let mut probes = Vec::new();
        for group in rows.chunks(8) {
            let mut jobs = tokio::task::JoinSet::new();
            for (index, (row, record)) in group.iter().enumerate() {
                let (config, row, record) = (config.clone(), row.clone(), record.clone());
                jobs.spawn(async move { (index, probe(&config, row, record.as_ref()).await) });
            }
            let offset = probes.len();
            probes.resize(offset + group.len(), Value::Null);
            loop {
                tokio::select! {
                    _=self.context_cancel.cancelled()=>return Err("Provider probes cancelled.".into()),
                    reply=jobs.join_next()=>{
                        let Some(reply)=reply else{break};
                        let (index,row)=reply?;
                        probes[offset+index]=row;
                    }
                }
            }
        }
        Ok(("providers.probed", json!({"probes":probes})))
    }
}

fn public_origin(url: &str) -> String {
    reqwest::Url::parse(url)
        .map(|u| u.origin().ascii_serialization())
        .unwrap_or_default()
}

async fn count(config: &Value, source: &str, record: Option<&Value>) -> Result<usize> {
    let proxy = config["api_proxy"].as_str().unwrap_or_default();
    if let Some(record) = record {
        return Ok(
            custom::catalog::fetch_uncached(record, proxy, &CancellationToken::new())
                .await?
                .len(),
        );
    }
    let cfg = &config[source];
    let catalog = match source {
        "nvidia" => nvidia::fetch(cfg, proxy).await?,
        "modelscope" => modelscope::fetch(cfg, proxy).await?,
        "opencode" => opencode::fetch(cfg, proxy).await?,
        _ => Some(models::named::fetch(config, source, true).await?),
    };
    Ok(catalog
        .and_then(|v| v["models"].as_array().map(Vec::len))
        .ok_or("No catalog available.")?)
}

async fn probe(config: &Value, mut row: Value, record: Option<&Value>) -> Value {
    row["key_hint"] = json!("");
    row["model_count"] = json!(0);
    row["latency_ms"] = Value::Null;
    row["probe"] = json!("models");
    let status = if row["probeable"] != true {
        "not-probed"
    } else if row["key_state"] == "missing" {
        "unconfigured"
    } else {
        let start = Instant::now();
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            count(config, row["source"].as_str().unwrap(), record),
        )
        .await;
        row["latency_ms"] = json!(start.elapsed().as_millis());
        match result {
            Ok(Ok(n)) => {
                row["model_count"] = json!(n);
                if n == 0 { "empty" } else { "online" }
            }
            Err(_) => "offline",
            Ok(Err(error)) => {
                let http = error.downcast_ref::<reqwest::Error>();
                let status = http
                    .and_then(|e| e.status())
                    .map(|s| s.as_u16())
                    .or_else(|| {
                        error
                            .to_string()
                            .strip_prefix("Custom provider catalog returned HTTP ")?
                            .get(..3)?
                            .parse()
                            .ok()
                    });
                match status {
                    Some(401 | 403) => "unauthorized",
                    Some(429) => "throttled",
                    Some(500..=599) => "offline",
                    _ if http.is_some_and(|e| e.is_connect() || e.is_timeout()) => "offline",
                    _ => "error",
                }
            }
        }
    };
    row["status"] = json!(status);
    row["detail"] = json!(status);
    row
}
