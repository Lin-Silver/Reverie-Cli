use super::*;
use serde_json::Value;

#[derive(Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaApiFormat {
    #[default]
    Openai,
    Agnes,
}

#[derive(Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MediaConfig {
    pub enabled: bool,
    pub api_format: MediaApiFormat,
    pub base_url: String,
    pub api_key: String,
    pub api_key_env: String,
    pub default_model: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MediaDiagnostic {
    pub field: String,
    pub code: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MediaMigration {
    pub text_to_image: MediaConfig,
    pub text_to_video: MediaConfig,
    pub needs_attention: Vec<MediaDiagnostic>,
}

pub fn migrate_legacy_media(original: &Value) -> MediaMigration {
    let mut result = MediaMigration::default();
    result.text_to_image = migrate_section(original, "text_to_image", &mut result.needs_attention);
    result.text_to_video = migrate_section(original, "text_to_video", &mut result.needs_attention);
    result
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().trim().to_owned()
}

fn diagnostic(items: &mut Vec<MediaDiagnostic>, field: &str, code: &str) {
    items.push(MediaDiagnostic {
        field: field.to_owned(),
        code: code.to_owned(),
    });
}

fn legacy_enabled(value: &Value, field: &str, diagnostics: &mut Vec<MediaDiagnostic>) -> bool {
    match value.get("enabled") {
        None => true,
        Some(Value::Bool(enabled)) => *enabled,
        Some(_) => {
            diagnostic(diagnostics, field, "invalid_field_type");
            false
        }
    }
}

pub(super) fn valid_environment_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && name.len() <= 256
}

pub(super) fn parse_base_url(raw: &str) -> std::result::Result<reqwest::Url, &'static str> {
    let mut url = reqwest::Url::parse(raw).map_err(|_| "invalid_base_url")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("invalid_base_url");
    }
    let path = format!("{}/", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
}

fn validate_candidate(
    candidate: &MediaConfig,
    section: &str,
    diagnostics: &mut Vec<MediaDiagnostic>,
) {
    if !candidate.base_url.is_empty() && parse_base_url(&candidate.base_url).is_err() {
        diagnostic(
            diagnostics,
            &format!("{section}.base_url"),
            "invalid_base_url",
        );
    } else if candidate.enabled && candidate.base_url.is_empty() {
        diagnostic(
            diagnostics,
            &format!("{section}.base_url"),
            "base_url_required",
        );
    }
    if !candidate.api_key_env.is_empty() && !valid_environment_name(&candidate.api_key_env) {
        diagnostic(
            diagnostics,
            &format!("{section}.api_key_env"),
            "invalid_environment_name",
        );
    }
    if candidate.enabled && candidate.default_model.is_empty() {
        diagnostic(
            diagnostics,
            &format!("{section}.default_model"),
            "model_required",
        );
    }
    if candidate.enabled && candidate.api_key.is_empty() && candidate.api_key_env.is_empty() {
        diagnostic(diagnostics, &format!("{section}.api_key"), "key_required");
    }
}

fn migrate_section(
    original: &Value,
    section: &str,
    diagnostics: &mut Vec<MediaDiagnostic>,
) -> MediaConfig {
    let Some(value) = original.get(section) else {
        return MediaConfig::default();
    };
    let mut candidate = if value.get("active_source").is_some() {
        let source = text(value, "active_source");
        if section == "text_to_video" && source != "agnes" {
            diagnostic(diagnostics, section, "legacy_video_incompatible");
            return MediaConfig::default();
        }
        let default_url = match source.as_str() {
            "aihubmix" => "https://aihubmix.com/v1",
            "pollinations" => "https://gen.pollinations.ai/v1",
            "agnes" => "https://apihub.agnes-ai.com/v1",
            "sensenova" => "https://token.sensenova.cn/v1",
            "local" => {
                diagnostic(diagnostics, section, "legacy_local_unsupported");
                return MediaConfig::default();
            }
            _ => {
                diagnostic(diagnostics, section, "legacy_active_source_required");
                return MediaConfig::default();
            }
        };
        let media = &value[&source];
        let chat = &original[&source];
        let media_key = text(media, "api_key");
        let media_env = text(media, "api_key_env");
        let (api_key, api_key_env) = match source.as_str() {
            "pollinations" => (media_key, media_env),
            "aihubmix" if !media_key.is_empty() || !media_env.is_empty() => (media_key, media_env),
            _ => (text(chat, "api_key"), text(chat, "api_key_env")),
        };
        if api_key.is_empty() && api_key_env.is_empty() {
            diagnostic(
                diagnostics,
                &format!("{section}.api_key"),
                "legacy_key_reference_required",
            );
        }
        let media_base = if media.get("base_url").is_some() {
            text(media, "base_url")
        } else {
            default_url.to_owned()
        };
        let media_api = if matches!(source.as_str(), "aihubmix" | "agnes") {
            text(media, "api_url")
        } else {
            String::new()
        };
        let chat_api = if source == "pollinations" {
            String::new()
        } else {
            text(chat, "api_url")
        };
        let base_url = [media_base, media_api, chat_api]
            .into_iter()
            .find(|url| !url.is_empty())
            .unwrap_or_else(|| default_url.to_owned());
        let outer_enabled = legacy_enabled(value, &format!("{section}.enabled"), diagnostics);
        let media_enabled =
            legacy_enabled(media, &format!("{section}.{source}.enabled"), diagnostics);
        let default_model = match (section, source.as_str()) {
            ("text_to_video", "agnes") => "agnes-video-v2.0",
            (_, "aihubmix") => "gpt-image-2-free",
            (_, "pollinations") => "flux",
            (_, "agnes") => "agnes-image-2.1-flash",
            (_, "sensenova") => "sensenova-u1-fast",
            _ => unreachable!(),
        };
        let configured_model = text(media, "default_model");
        MediaConfig {
            enabled: outer_enabled
                && media_enabled
                && (!api_key.is_empty() || !api_key_env.is_empty()),
            api_format: if section == "text_to_video" {
                MediaApiFormat::Agnes
            } else {
                MediaApiFormat::Openai
            },
            base_url,
            api_key,
            api_key_env,
            default_model: if configured_model.is_empty() {
                default_model.to_owned()
            } else {
                configured_model
            },
        }
    } else if ["base_url", "api_key", "api_key_env", "default_model"]
        .iter()
        .any(|key| value.get(*key).is_some())
    {
        for key in ["base_url", "api_key", "api_key_env", "default_model"] {
            if value.get(key).is_some_and(|field| !field.is_string()) {
                diagnostic(
                    diagnostics,
                    &format!("{section}.{key}"),
                    "invalid_field_type",
                );
            }
        }
        if value
            .get("enabled")
            .is_some_and(|field| !field.is_boolean())
        {
            diagnostic(
                diagnostics,
                &format!("{section}.enabled"),
                "invalid_field_type",
            );
        }
        MediaConfig {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            api_format: MediaApiFormat::Openai,
            base_url: text(value, "base_url"),
            api_key: text(value, "api_key"),
            api_key_env: text(value, "api_key_env"),
            default_model: text(value, "default_model"),
        }
    } else {
        diagnostic(diagnostics, section, "legacy_active_source_required");
        return MediaConfig::default();
    };
    if value.get("active_source").is_none()
        && let Some(format) = value.get("api_format")
    {
        match serde_json::from_value(format.clone()) {
            Ok(format) => candidate.api_format = format,
            Err(_) => {
                candidate.enabled = false;
                diagnostic(
                    diagnostics,
                    &format!("{section}.api_format"),
                    "invalid_api_format",
                );
            }
        }
    }
    if section == "text_to_image" && candidate.api_format != MediaApiFormat::Openai {
        candidate.enabled = false;
        diagnostic(
            diagnostics,
            &format!("{section}.api_format"),
            "unsupported_image_api_format",
        );
    }
    validate_candidate(&candidate, section, diagnostics);
    candidate
}
