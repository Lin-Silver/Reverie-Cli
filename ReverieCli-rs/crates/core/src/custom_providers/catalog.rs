use super::*;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub(crate) fn connection_key(record: &Value) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let (_, key) = api_key_with(record, |name| std::env::var(name).ok());
    let value = format!(
        "{}\0{}\0{}",
        models_url(record)?,
        key.unwrap_or_default(),
        normalize_format(first_text(record, &["format", "provider"]))
    );
    Ok(Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(crate) fn headers(record: &Value) -> crate::Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert("accept", HeaderValue::from_static("application/json"));
    let (_, key) = api_key_with(record, |name| std::env::var(name).ok());
    if let Some(key) = key {
        let (name, value) = match field(record, "format") {
            "gemini" => ("x-goog-api-key", key),
            "anthropic" => ("x-api-key", key),
            _ => ("authorization", format!("Bearer {key}")),
        };
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_str(&value)
                .map_err(|_| invalid("Invalid custom provider credential header"))?,
        );
    }
    if record["format"] == "anthropic" {
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    }
    let mut seen = HashSet::new();
    if let Some(custom) = record["custom_headers"].as_object() {
        for (name, value) in custom {
            let parsed = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| invalid("Invalid custom provider header name"))?;
            if !seen.insert(parsed.clone()) {
                return Err(invalid("Duplicate custom provider header name").into());
            }
            let value = HeaderValue::from_str(
                value
                    .as_str()
                    .ok_or_else(|| invalid("Custom header value must be a string"))?,
            )
            .map_err(|_| invalid("Invalid custom provider header value"))?;
            headers.insert(parsed, value);
        }
    }
    Ok(headers)
}

struct CachedCatalog {
    fetched_at: Instant,
    models: Vec<Value>,
}

fn process_cache() -> &'static Mutex<HashMap<String, CachedCatalog>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedCatalog>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) async fn fetch(
    record: &Value,
    proxy: &str,
    cancel: &CancellationToken,
    force: bool,
) -> crate::Result<Vec<Value>> {
    if cancel.is_cancelled() {
        return Err(invalid("Custom provider operation cancelled").into());
    }
    let key = connection_key(record)?;
    if !force {
        let cache = process_cache()
            .lock()
            .map_err(|_| invalid("Custom provider catalog cache unavailable"))?;
        if let Some(catalog) = cache.get(&key)
            && catalog.fetched_at.elapsed() < Duration::from_secs(300)
        {
            return Ok(catalog.models.clone());
        }
    }
    let models = fetch_uncached(record, proxy, cancel).await?;
    let fetched_at = Instant::now();
    if cancel.is_cancelled() {
        return Err(invalid("Custom provider operation cancelled").into());
    }
    process_cache()
        .lock()
        .map_err(|_| invalid("Custom provider catalog cache unavailable"))?
        .insert(
            key,
            CachedCatalog {
                fetched_at,
                models: models.clone(),
            },
        );
    Ok(models)
}

pub(crate) async fn fetch_uncached(
    record: &Value,
    proxy: &str,
    cancel: &CancellationToken,
) -> crate::Result<Vec<Value>> {
    let address = models_url(record)?;
    let mut address =
        reqwest::Url::parse(&address).map_err(|_| invalid("Invalid custom model catalog URL"))?;
    if !matches!(address.scheme(), "http" | "https") {
        return Err(invalid("Custom model catalog URL must use HTTP or HTTPS").into());
    }
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(10));
    if !proxy.trim().is_empty() {
        builder = builder.proxy(reqwest::Proxy::all(proxy)?);
    }
    let client = builder.build()?;
    let headers = headers(record)?;
    let mut all = Vec::new();
    let mut pages = HashSet::new();
    loop {
        let mut response = tokio::select! {
            _=cancel.cancelled()=>return Err(invalid("Custom provider operation cancelled").into()),
            response=client.get(address.clone()).headers(headers.clone()).send()=>response.map_err(|error|error.without_url())?
        };
        if !response.status().is_success() {
            return Err(format!(
                "Custom provider catalog returned HTTP {}.",
                response.status()
            )
            .into());
        }
        let mut bytes = Vec::new();
        loop {
            let chunk = tokio::select! {_=cancel.cancelled()=>return Err(invalid("Custom provider operation cancelled").into()),chunk=response.chunk()=>chunk.map_err(|error|error.without_url())?};
            let Some(chunk) = chunk else { break };
            if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
                return Err(invalid("Custom provider model catalog exceeds supported size").into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let payload: Value = serde_json::from_slice(&bytes)
            .map_err(|_| invalid("Custom provider model catalog is invalid JSON"))?;
        if record["format"] != "gemini" {
            return Ok(parse_catalog(&payload)?);
        }
        let rows = payload["models"]
            .as_array()
            .ok_or_else(|| invalid("Gemini model catalog must contain models"))?;
        for row in rows {
            if row["supportedGenerationMethods"]
                .as_array()
                .is_some_and(|methods| {
                    !methods.is_empty() && !methods.iter().any(|method| method == "generateContent")
                })
            {
                continue;
            }
            let id = field(row, "name").trim_start_matches("models/");
            if id.is_empty() {
                continue;
            }
            all.push(json!({"id":id,"display_name":row["displayName"].as_str().unwrap_or(id),"description":row["description"],
                "context_length":row["inputTokenLimit"],"max_output_tokens":row["outputTokenLimit"],"vision":id.starts_with("gemini-"),"tool_calling":true,"transport":"gemini"}));
        }
        let next = field(&payload, "nextPageToken");
        if next.is_empty() {
            return Ok(parse_catalog(&json!(all))?);
        }
        if pages.len() >= 1000 || !pages.insert(next.to_owned()) {
            return Err(invalid("Gemini catalog pagination did not progress").into());
        }
        let options: Vec<_> = address
            .query_pairs()
            .filter(|(key, _)| key != "pageToken")
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        address
            .query_pairs_mut()
            .clear()
            .extend_pairs(options)
            .append_pair("pageToken", next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_catalog_normalizes_only_documented_pagination_parameters() {
        let record = json!({"format":"gemini","base_url":
            "https://fixture.invalid/team/v1alpha2/models/?pageSize=7&pageToken=a%2B%2Fb&pageToken=stale&key=not-a-key#fragment"
        });
        assert_eq!(
            models_url(&record).unwrap(),
            "https://fixture.invalid/team/v1alpha2/models?pageSize=7&pageToken=a%2B%2Fb"
        );
        let default_version =
            json!({"format":"gemini","base_url":"https://fixture.invalid/team?pageSize=1"});
        assert_eq!(
            models_url(&default_version).unwrap(),
            "https://fixture.invalid/team/v1beta/models?pageSize=1"
        );
    }
}
