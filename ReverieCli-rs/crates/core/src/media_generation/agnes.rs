//! Pure Agnes video wire adaptation; the existing media client owns HTTP and lifecycle.
//! Contracts: official /zh-Hans/docs/agnes-video-25 and agnes-video-25-flash.

use reqwest::Url;
use serde_json::{Value, json};
use std::io;

#[derive(Clone)]
pub struct CreationPlan {
    pub url: Url,
    pub body: Value,
}

#[derive(Clone)]
pub struct VideoJob {
    pub video_id: String,
    pub model: String,
}

#[derive(Clone)]
pub enum VideoState {
    Queued,
    Running,
    Completed(Url),
    Failed,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn media_url(raw: &str, base: bool) -> io::Result<Url> {
    let mut url = Url::parse(raw).map_err(|_| invalid("Invalid Agnes media URL."))?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || (base && url.query().is_some())
    {
        return Err(invalid("Invalid Agnes media URL."));
    }
    if base {
        url.set_path(&format!("{}/", url.path().trim_end_matches('/')));
    }
    Ok(url)
}

fn valid_text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.chars().any(|ch| ch == '\0')
}

fn valid_identifier(value: &str, limit: usize) -> bool {
    valid_text(value, limit) && !value.chars().any(char::is_control)
}

/// Text-to-video fields shared by the existing VideoRequest. No model tools or credentials.
pub fn creation_plan(
    base_url: &str,
    model: &str,
    prompt: &str,
    seconds: Option<u32>,
    size: Option<&str>,
) -> io::Result<CreationPlan> {
    let model = model.trim();
    if !valid_identifier(model, 256) || !valid_text(prompt, 32000) {
        return Err(invalid("Agnes video prompt or model is invalid."));
    }
    let seconds = seconds.unwrap_or(5);
    if !(4..=12).contains(&seconds) {
        return Err(invalid("Agnes video seconds must be between 4 and 12."));
    }
    let size = size.unwrap_or("720P");
    let allowed = if model == "agnes-video-2.5" {
        ["720P", "1080P", "1K", "2K"].contains(&size)
    } else {
        size == "720P"
    };
    if !allowed {
        return Err(invalid(
            "Unsupported Agnes video resolution for this model.",
        ));
    }
    let url = media_url(base_url, true)?
        .join("videos")
        .map_err(|_| invalid("Invalid Agnes video create endpoint."))?;
    Ok(CreationPlan {
        url,
        body: json!({"model":model,"prompt":prompt,"mode":"text","seconds":seconds.to_string(),"size":size}),
    })
}

/// The documented video_id is distinct from id/task_id and must not be replaced by them.
pub fn parse_created(value: &Value, model: &str) -> io::Result<VideoJob> {
    let id = value["video_id"]
        .as_str()
        .filter(|value| valid_identifier(value, 4096))
        .ok_or_else(|| invalid("Agnes create response has no valid video_id."))?;
    if !valid_identifier(model, 256)
        || value
            .get("model")
            .is_some_and(|value| value.as_str() != Some(model))
    {
        return Err(invalid(
            "Agnes create response model does not match the request.",
        ));
    }
    Ok(VideoJob {
        video_id: id.to_owned(),
        model: model.to_owned(),
    })
}

/// Poll the documented sibling API root, retaining a configured reverse proxy prefix.
pub fn status_url(base_url: &str, video_id: &str, model: &str) -> io::Result<Url> {
    if !valid_identifier(video_id, 4096) || !valid_identifier(model, 256) {
        return Err(invalid("Agnes video poll identity is invalid."));
    }
    let mut url = media_url(base_url, true)?
        .join("../agnesapi")
        .map_err(|_| invalid("Invalid Agnes video poll endpoint."))?;
    url.query_pairs_mut()
        .append_pair("video_id", video_id)
        .append_pair("model_name", model);
    Ok(url)
}

/// Only top-level status is authoritative; internal_status can lag behind completion.
pub fn parse_status(value: &Value) -> io::Result<VideoState> {
    match value["status"].as_str() {
        Some("queued") => Ok(VideoState::Queued),
        Some("in_progress") => Ok(VideoState::Running),
        Some("failed") => Ok(VideoState::Failed),
        Some("completed") => value["url"]
            .as_str()
            .filter(|url| !url.is_empty())
            .ok_or_else(|| invalid("Agnes completed response has no download URL."))
            .and_then(|url| media_url(url, false))
            .map(VideoState::Completed),
        _ => Err(invalid(
            "Agnes video response status is missing or unsupported.",
        )),
    }
}
