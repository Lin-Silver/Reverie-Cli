use super::*;
use crate::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{
    Client, Response, Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde_json::json;
use std::{net::IpAddr, time::Duration};
use tokio::time::Instant;

const JSON_LIMIT: usize = 32 * 1024 * 1024;

pub struct MediaClient {
    client: Client,
    loopback_client: Client,
}

enum Request<'a> {
    Image(&'a ImageRequest),
    Video(&'a VideoRequest),
}

struct Prepared {
    base: Url,
    creation_url: Url,
    api_format: MediaApiFormat,
    model: String,
    authorization: HeaderValue,
    payload: Value,
    output: String,
    timeout: Duration,
}

fn issue(code: &str, http_status: Option<u16>) -> MediaIssue {
    MediaIssue {
        code: code.to_owned(),
        http_status,
    }
}

fn fail(outcome: &mut MediaOutcome, code: &str, http_status: Option<u16>) {
    outcome.status = MediaStatus::Failed;
    outcome.issue = Some(issue(code, http_status));
}

fn build_client(no_proxy: bool) -> Result<Client> {
    let builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(30));
    Ok(if no_proxy {
        builder.no_proxy()
    } else {
        builder
    }
    .build()?)
}

fn validate_text(value: &str, maximum: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= maximum
        && !value
            .chars()
            .any(|ch| ch == '\0' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')))
}

fn validate_size(size: &str, auto: bool) -> bool {
    if auto && size == "auto" {
        return true;
    }
    size.split_once('x').is_some_and(|(width, height)| {
        let valid = |value: &str| {
            !value.is_empty()
                && value.bytes().all(|byte| byte.is_ascii_digit())
                && value
                    .parse::<u32>()
                    .is_ok_and(|number| (1..=16384).contains(&number))
        };
        valid(width) && valid(height)
    })
}

fn authorization(config: &MediaConfig) -> Result<HeaderValue> {
    if !config.api_key_env.is_empty() && !config::valid_environment_name(&config.api_key_env) {
        return Err("Media api_key_env must contain an environment variable name only.".into());
    }
    let key = if !config.api_key.trim().is_empty() {
        config.api_key.trim().to_owned()
    } else if !config.api_key_env.is_empty() {
        std::env::var(&config.api_key_env)
            .unwrap_or_default()
            .trim()
            .to_owned()
    } else {
        String::new()
    };
    if key.is_empty() {
        return Err("Media API key is not available from the configured key or reference.".into());
    }
    let mut authorization = HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_| "Media API key is not a valid HTTP credential.")?;
    authorization.set_sensitive(true);
    Ok(authorization)
}

fn prepare(
    identity: &MediaIdentity,
    config: &MediaConfig,
    request: &Request<'_>,
) -> Result<Prepared> {
    store::validate_identity(identity)?;
    if !config.enabled {
        return Err("Generic media generation is disabled.".into());
    }
    let base = config::parse_base_url(&config.base_url)
        .map_err(|_| "Media Base URL must be HTTP(S) without credentials, query or fragment.")?;
    let authorization = authorization(config)?;
    let (prompt, model, output, timeout) = match request {
        Request::Image(request) => (
            &request.prompt,
            &request.model,
            &request.output_path,
            request.timeout_seconds,
        ),
        Request::Video(request) => (
            &request.prompt,
            &request.model,
            &request.output_path,
            request.timeout_seconds,
        ),
    };
    let model = model.as_deref().unwrap_or(&config.default_model).trim();
    if !validate_text(prompt, 32000)
        || !validate_text(model, 256)
        || model.chars().any(char::is_control)
    {
        return Err(
            "Media prompt and model must be nonempty and within their length limits.".into(),
        );
    }
    if !(1..=3600).contains(&timeout) {
        return Err("Media timeout_seconds must be between 1 and 3600.".into());
    }
    store::preflight_output(identity, output)?;
    let mut payload = json!({"model":model,"prompt":prompt});
    let mut creation_url = base.join(match request {
        Request::Image(_) => "images/generations",
        Request::Video(_) => "videos",
    })?;
    match request {
        Request::Image(request) => {
            if config.api_format != MediaApiFormat::Openai {
                return Err("Image generation requires the OpenAI API format.".into());
            }
            if !(1..=10).contains(&request.n) {
                return Err("Image n must be between 1 and 10.".into());
            }
            payload["n"] = json!(request.n);
            if let Some(size) = &request.size {
                if !validate_size(size, true) {
                    return Err(
                        "Image size must be auto or widthxheight within 16384 pixels.".into(),
                    );
                }
                payload["size"] = json!(size);
            }
            if let Some(quality) = &request.quality {
                if !["auto", "standard", "hd", "high", "medium", "low"].contains(&quality.as_str())
                {
                    return Err("Unsupported generic image quality.".into());
                }
                payload["quality"] = json!(quality);
            }
            if let Some(format) = &request.response_format {
                if !["b64_json", "url"].contains(&format.as_str()) {
                    return Err("Image response_format must be b64_json or url.".into());
                }
                payload["response_format"] = json!(format);
            }
        }
        Request::Video(request) => {
            if !(1..=3600).contains(&request.max_poll_seconds)
                || !(1..=60).contains(&request.poll_interval_seconds)
            {
                return Err(
                    "Video polling window must be 1..3600 seconds and interval 1..60 seconds."
                        .into(),
                );
            }
            if config.api_format == MediaApiFormat::Agnes {
                let plan = agnes::creation_plan(
                    base.as_str(),
                    model,
                    prompt,
                    request.seconds,
                    request.size.as_deref(),
                )?;
                creation_url = plan.url;
                payload = plan.body;
            } else {
                if let Some(size) = &request.size {
                    if !validate_size(size, false) {
                        return Err("Video size must be widthxheight within 16384 pixels.".into());
                    }
                    payload["size"] = json!(size);
                }
                if let Some(seconds) = request.seconds {
                    if !(1..=600).contains(&seconds) {
                        return Err("Video seconds must be between 1 and 600.".into());
                    }
                    payload["seconds"] = json!(seconds.to_string());
                }
            }
        }
    }
    Ok(Prepared {
        base,
        creation_url,
        api_format: config.api_format,
        model: model.to_owned(),
        authorization,
        payload,
        output: output.to_owned(),
        timeout: Duration::from_secs(timeout),
    })
}

async fn body(mut response: Response, limit: usize) -> Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err("Media HTTP body exceeds its size limit.".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Media HTTP body could not be completely received.")?
    {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err("Media HTTP body exceeds its size limit.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn json_response(response: Response) -> Result<Value> {
    let bytes = body(response, JSON_LIMIT).await?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| "Media response is not valid JSON.")?;
    if !value.is_object() {
        return Err("Media response must be a JSON object.".into());
    }
    Ok(value)
}

impl MediaClient {
    pub(crate) fn catalog_connection(config: &MediaConfig) -> Result<String> {
        use sha2::{Digest, Sha256};
        let base = config::parse_base_url(&config.base_url).map_err(
            |_| "Media Base URL must be HTTP(S) without credentials, query or fragment.",
        )?;
        let authorization = authorization(config)?;
        let bytes = serde_json::to_vec(&serde_json::json!({
            "base_url":base.as_str(),"api_format":config.api_format,
            "authorization":authorization.as_bytes(),"api_key_env":config.api_key_env,
        }))?;
        Ok(Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }

    pub(crate) async fn list_models(
        &self,
        config: &MediaConfig,
        cancel: &CancellationToken,
    ) -> Result<Vec<Value>> {
        let base = config::parse_base_url(&config.base_url).map_err(
            |_| "Media Base URL must be HTTP(S) without credentials, query or fragment.",
        )?;
        let authorization = authorization(config)?;
        let address = base.join("models")?;
        let fetch = async {
            let response = self
                .http(&address)
                .get(address.clone())
                .header(AUTHORIZATION, authorization)
                .header("accept", "application/json")
                .send()
                .await
                .map_err(|_| "Media model catalogue transport failed.")?;
            if !response.status().is_success() {
                return Err(format!(
                    "Media model catalogue returned HTTP {}.",
                    response.status().as_u16()
                )
                .into());
            }
            let payload = json_response(response).await?;
            let rows = payload["data"]
                .as_array()
                .ok_or("Media model catalogue must contain a data array.")?;
            let mut models = std::collections::BTreeMap::new();
            for row in rows {
                let id = row["id"]
                    .as_str()
                    .filter(|id| validate_text(id, 256) && !id.chars().any(char::is_control))
                    .ok_or("Media model catalogue contains an invalid model identity.")?;
                let display = row["display_name"]
                    .as_str()
                    .filter(|name| validate_text(name, 256))
                    .unwrap_or(id);
                let modalities = row["output_modalities"]
                    .as_array()
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .filter(|value| matches!(*value, "image" | "video" | "text" | "audio"))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                models.insert(
                    id.to_owned(),
                    json!({"id":id,"display_name":display,"output_modalities":modalities,
                    "capability_verified":false,"metadata_source":"provider_catalog"}),
                );
            }
            Ok(models.into_values().collect())
        };
        tokio::select! {
            biased;
            _=cancel.cancelled()=>Err("Media model catalogue operation cancelled.".into()),
            result=tokio::time::timeout(Duration::from_secs(10),fetch)=>result.map_err(|_|"Media model catalogue timed out.")?,
        }
    }

    pub fn new() -> Result<Self> {
        Ok(Self {
            client: build_client(false)?,
            loopback_client: build_client(true)?,
        })
    }

    fn http(&self, url: &Url) -> &Client {
        if url.host_str().is_some_and(|host| {
            host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
        }) {
            &self.loopback_client
        } else {
            &self.client
        }
    }

    pub async fn generate_image(
        &self,
        identity: &MediaIdentity,
        config: &MediaConfig,
        request: &ImageRequest,
        cancel: CancellationToken,
    ) -> Result<MediaOutcome> {
        self.execute(identity, config, Request::Image(request), cancel)
            .await
    }

    pub async fn generate_video(
        &self,
        identity: &MediaIdentity,
        config: &MediaConfig,
        request: &VideoRequest,
        cancel: CancellationToken,
    ) -> Result<MediaOutcome> {
        self.execute(identity, config, Request::Video(request), cancel)
            .await
    }

    async fn execute(
        &self,
        identity: &MediaIdentity,
        config: &MediaConfig,
        request: Request<'_>,
        cancel: CancellationToken,
    ) -> Result<MediaOutcome> {
        let prepared = prepare(identity, config, &request)?;
        let kind = match request {
            Request::Image(_) => MediaKind::Image,
            Request::Video(_) => MediaKind::Video,
        };
        let mut outcome = MediaOutcome::new(identity.clone(), kind);
        if cancel.is_cancelled() {
            outcome.status = MediaStatus::Cancelled;
            outcome.issue = Some(issue("cancelled_before_send", None));
            return Ok(outcome);
        }
        let call = store::CallStore::reserve(&outcome)?;
        outcome.delivery = MediaDelivery::Unknown;
        let deadline = Instant::now() + prepared.timeout;
        let finished = tokio::select! {
            biased;
            _ = cancel.cancelled() => { outcome.status=MediaStatus::Cancelled;outcome.issue=Some(issue("local_cancel_remote_may_continue",None));Ok(()) }
            result = tokio::time::timeout_at(deadline,self.run(&prepared,&request,&call,&mut outcome)) => {
                match result {
                    Ok(result) => result,
                    Err(_) => { outcome.status=MediaStatus::TimedOut;outcome.issue=Some(issue("operation_timed_out_remote_may_continue",None));Ok(()) }
                }
            }
        };
        if finished.is_err() {
            fail(&mut outcome, "media_execution_failed", None);
        }
        if call.save(&outcome).is_err() {
            outcome.issue = Some(issue(
                "call_state_persistence_failed_reconcile_before_retry",
                None,
            ));
            if outcome.status == MediaStatus::Completed {
                outcome.status = MediaStatus::Failed;
            }
        }
        Ok(outcome)
    }

    async fn run(
        &self,
        prepared: &Prepared,
        request: &Request<'_>,
        call: &store::CallStore,
        outcome: &mut MediaOutcome,
    ) -> Result<()> {
        let url = prepared.creation_url.clone();
        let response = match self
            .http(&url)
            .post(url)
            .header(AUTHORIZATION, prepared.authorization.clone())
            .json(&prepared.payload)
            .send()
            .await
        {
            Ok(response) => response,
            Err(_) => {
                fail(outcome, "generation_transport_delivery_unknown", None);
                return Ok(());
            }
        };
        let status = response.status();
        if !status.is_success() {
            if status.is_client_error() && status.as_u16() != 408 {
                outcome.delivery = MediaDelivery::Rejected;
            }
            fail(outcome, "generation_http_error", Some(status.as_u16()));
            outcome.raw_response = json_response(response).await.ok();
            return Ok(());
        }
        let raw = match json_response(response).await {
            Ok(raw) => raw,
            Err(_) => {
                fail(
                    outcome,
                    "generation_response_invalid_delivery_unknown",
                    None,
                );
                return Ok(());
            }
        };
        outcome.create_response = Some(raw.clone());
        outcome.raw_response = Some(raw.clone());
        match request {
            Request::Image(request) => self.images(prepared, request, &raw, call, outcome).await,
            Request::Video(request) => self.video(prepared, request, raw, call, outcome).await,
        }
    }

    async fn images(
        &self,
        prepared: &Prepared,
        request: &ImageRequest,
        raw: &Value,
        call: &store::CallStore,
        outcome: &mut MediaOutcome,
    ) -> Result<()> {
        outcome.delivery = MediaDelivery::Accepted;
        call.save(outcome)?;
        let Some(data) = raw["data"]
            .as_array()
            .filter(|data| !data.is_empty() && data.len() <= request.n as usize)
        else {
            fail(outcome, "image_response_data_invalid", None);
            return Ok(());
        };
        for (index, item) in data.iter().enumerate() {
            let bytes = if let Some(encoded) = item["b64_json"]
                .as_str()
                .filter(|encoded| !encoded.is_empty())
            {
                if encoded.len() > store::IMAGE_LIMIT.div_ceil(3) * 4 {
                    fail(outcome, "image_body_too_large", None);
                    return Ok(());
                }
                match STANDARD.decode(encoded) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        fail(outcome, "image_base64_invalid", None);
                        return Ok(());
                    }
                }
            } else if let Some(url) = item["url"].as_str() {
                let url = match Url::parse(url) {
                    Ok(url)
                        if matches!(url.scheme(), "http" | "https")
                            && url.username().is_empty()
                            && url.password().is_none()
                            && url.fragment().is_none() =>
                    {
                        url
                    }
                    _ => {
                        fail(outcome, "image_url_invalid", None);
                        return Ok(());
                    }
                };
                let mut request = self.http(&url).get(url.clone());
                if url.origin() == prepared.base.origin() {
                    request = request.header(AUTHORIZATION, prepared.authorization.clone());
                }
                let response = match request.send().await {
                    Ok(response) => response,
                    Err(_) => {
                        fail(outcome, "image_download_transport_error", None);
                        return Ok(());
                    }
                };
                if !response.status().is_success() {
                    fail(
                        outcome,
                        "image_download_http_error",
                        Some(response.status().as_u16()),
                    );
                    return Ok(());
                }
                match body(response, store::IMAGE_LIMIT).await {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        fail(outcome, "image_download_body_invalid", None);
                        return Ok(());
                    }
                }
            } else {
                fail(outcome, "image_response_data_invalid", None);
                return Ok(());
            };
            match store::persist(
                &outcome.identity,
                MediaKind::Image,
                &prepared.output,
                index + 1,
                &bytes,
            ) {
                Ok(artifact) => outcome.artifacts.push(artifact),
                Err(_) => {
                    fail(outcome, "image_persistence_or_format_invalid", None);
                    return Ok(());
                }
            }
            call.save(outcome)?;
        }
        outcome.status = MediaStatus::Completed;
        Ok(())
    }

    async fn video(
        &self,
        prepared: &Prepared,
        request: &VideoRequest,
        mut raw: Value,
        call: &store::CallStore,
        outcome: &mut MediaOutcome,
    ) -> Result<()> {
        let id = if prepared.api_format == MediaApiFormat::Agnes {
            match agnes::parse_created(&raw, &prepared.model) {
                Ok(job) => {
                    if job.model != prepared.model {
                        fail(outcome, "video_status_identity_changed", None);
                        return Ok(());
                    }
                    job.video_id
                }
                Err(_) => {
                    fail(outcome, "video_id_missing_delivery_unknown", None);
                    return Ok(());
                }
            }
        } else {
            let Some(id) = raw["id"].as_str().filter(|id| {
                !id.is_empty()
                    && id.len() <= 256
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            }) else {
                fail(outcome, "video_id_missing_delivery_unknown", None);
                return Ok(());
            };
            id.to_owned()
        };
        outcome.remote_id = Some(id.clone());
        outcome.delivery = MediaDelivery::Accepted;
        let polling_deadline = Instant::now() + Duration::from_secs(request.max_poll_seconds);
        let download_url = loop {
            outcome.raw_response = Some(raw.clone());
            outcome.remote_status = raw["status"]
                .as_str()
                .filter(|status| ["queued", "in_progress", "completed", "failed"].contains(status))
                .map(str::to_owned);
            call.save(outcome)?;
            if prepared.api_format == MediaApiFormat::Agnes {
                if raw
                    .get("video_id")
                    .is_some_and(|value| value.as_str() != Some(&id))
                    || raw
                        .get("model")
                        .is_some_and(|value| value.as_str() != Some(&prepared.model))
                {
                    fail(outcome, "video_status_identity_changed", None);
                    return Ok(());
                }
                match agnes::parse_status(&raw) {
                    Ok(agnes::VideoState::Completed(url)) => break url,
                    Ok(agnes::VideoState::Failed) => {
                        fail(outcome, "video_generation_failed", None);
                        return Ok(());
                    }
                    Ok(agnes::VideoState::Queued | agnes::VideoState::Running) => {}
                    Err(_) => {
                        fail(outcome, "video_status_unsupported", None);
                        return Ok(());
                    }
                }
            } else {
                if raw["id"].as_str() != Some(&id) {
                    fail(outcome, "video_status_identity_changed", None);
                    return Ok(());
                }
                match raw["status"].as_str() {
                    Some("completed") => {
                        break prepared.base.join(&format!("videos/{id}/content"))?;
                    }
                    Some("failed") => {
                        fail(outcome, "video_generation_failed", None);
                        return Ok(());
                    }
                    Some("queued" | "in_progress") => {}
                    _ => {
                        fail(outcome, "video_status_unsupported", None);
                        return Ok(());
                    }
                }
            }
            let poll = async {
                tokio::time::sleep(Duration::from_secs(request.poll_interval_seconds)).await;
                let url = if prepared.api_format == MediaApiFormat::Agnes {
                    agnes::status_url(prepared.base.as_str(), &id, &prepared.model)?
                } else {
                    prepared.base.join(&format!("videos/{id}"))?
                };
                outcome.poll_attempts += 1;
                let response = self
                    .http(&url)
                    .get(url)
                    .header(AUTHORIZATION, prepared.authorization.clone())
                    .send()
                    .await
                    .map_err(|_| "Video status transport error.")?;
                if !response.status().is_success() {
                    fail(
                        outcome,
                        "video_status_http_error",
                        Some(response.status().as_u16()),
                    );
                    return Ok(None);
                }
                json_response(response).await.map(Some)
            };
            match tokio::time::timeout_at(polling_deadline, poll).await {
                Ok(Ok(Some(next))) => raw = next,
                Ok(Ok(None)) => return Ok(()),
                Ok(Err(_)) => {
                    fail(outcome, "video_status_response_invalid", None);
                    return Ok(());
                }
                Err(_) => {
                    outcome.status = MediaStatus::TimedOut;
                    outcome.issue =
                        Some(issue("video_poll_window_expired_remote_may_continue", None));
                    return Ok(());
                }
            }
        };
        let mut download = self.http(&download_url).get(download_url.clone());
        if download_url.origin() == prepared.base.origin() {
            download = download.header(AUTHORIZATION, prepared.authorization.clone());
        }
        let response = match download.send().await {
            Ok(response) => response,
            Err(_) => {
                fail(outcome, "video_download_transport_error", None);
                return Ok(());
            }
        };
        if !response.status().is_success() {
            fail(
                outcome,
                "video_download_http_error",
                Some(response.status().as_u16()),
            );
            return Ok(());
        }
        let bytes = match body(response, store::VIDEO_LIMIT).await {
            Ok(bytes) => bytes,
            Err(_) => {
                fail(outcome, "video_download_body_invalid", None);
                return Ok(());
            }
        };
        match store::persist(
            &outcome.identity,
            MediaKind::Video,
            &prepared.output,
            1,
            &bytes,
        ) {
            Ok(artifact) => outcome.artifacts.push(artifact),
            Err(_) => {
                fail(outcome, "video_persistence_or_format_invalid", None);
                return Ok(());
            }
        }
        outcome.status = MediaStatus::Completed;
        Ok(())
    }
}
