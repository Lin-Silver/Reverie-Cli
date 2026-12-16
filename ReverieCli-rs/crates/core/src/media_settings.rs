use crate::{Result, config::ConfigStore, media_generation as media, models};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io};

const SECTIONS: [&str; 2] = ["text_to_image", "text_to_video"];
const FIELDS: [&str; 6] = [
    "enabled",
    "api_format",
    "base_url",
    "api_key",
    "api_key_env",
    "default_model",
];

fn read(store: &ConfigStore) -> Result<(Value, String)> {
    let bytes = match fs::read(&store.path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let value = if bytes.is_empty() && !store.path.exists() {
        store.load()?
    } else {
        let value: Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
        if !value.is_object() {
            return Err("Configuration must be a JSON object.".into());
        }
        value
    };
    let effective = store.effective()?;
    let mut hash = Sha256::new();
    hash.update(b"reverie.media-config.v1\0");
    hash.update(store.path.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(&bytes);
    // The declared profile closure supplies legacy chat credentials. Bind its
    // effective bytes as well as the exact root bytes without exposing secrets.
    hash.update(serde_json::to_vec(&effective)?);
    if store.load()? != value {
        return Err("Configuration changed during media inspection.".into());
    }
    Ok((
        effective,
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    ))
}

fn assert_digest(store: &ConfigStore, expected: &str) -> io::Result<()> {
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(io::Error::other(
            "An inspected media config digest is required.",
        ));
    }
    let (_, current) = read(store).map_err(|error| io::Error::other(error.to_string()))?;
    if current != expected {
        return Err(io::Error::other(
            "Media configuration changed; inspect it again.",
        ));
    }
    Ok(())
}

pub(crate) fn inspect(store: &ConfigStore) -> Result<Value> {
    let (config, digest) = read(store)?;
    let migrated = media::migrate_legacy_media(&config);
    let mut image = models::public_view(&serde_json::to_value(&migrated.text_to_image)?);
    let mut video = models::public_view(&serde_json::to_value(&migrated.text_to_video)?);
    image["has_api_key"] = json!(!migrated.text_to_image.api_key.is_empty());
    video["has_api_key"] = json!(!migrated.text_to_video.api_key.is_empty());
    let mut diagnostics = serde_json::to_value(&migrated.needs_attention)?
        .as_array()
        .cloned()
        .unwrap_or_default();
    for section in SECTIONS {
        if let Some(saved) = config[section]["migration_diagnostics"].as_array() {
            diagnostics.extend(saved.iter().cloned());
        }
        if config[section].get("active_source").is_none()
            && let Some(fields) = config[section].as_object()
        {
            for field in fields.keys().filter(|key| {
                !FIELDS.contains(&key.as_str())
                    && ![
                        "model_catalog",
                        "legacy_configuration",
                        "migration_diagnostics",
                    ]
                    .contains(&key.as_str())
            }) {
                diagnostics.push(json!({"field":format!("{section}.{field}"),"code":"unknown_configuration_field"}));
            }
        }
    }
    Ok(
        json!({"text_to_image":image,"text_to_video":video,"diagnostics":diagnostics,
        "migration":{"required":SECTIONS.iter().any(|section|config[*section].get("active_source").is_some()),
        "config_digest":digest}}),
    )
}

pub(crate) fn migrate(store: &ConfigStore, expected: &str, confirmed: bool) -> Result<Value> {
    if !confirmed {
        return Err("Media migration requires an explicit confirmation of its preview.".into());
    }
    assert_digest(store, expected)?;
    let preview = inspect(store)?;
    if preview["migration"]["required"] == false {
        return Ok(preview);
    }
    commit_migration(store, expected)?;
    inspect(store)
}

pub(crate) fn auto_migrate(store: &ConfigStore) -> Result<bool> {
    let (config, digest) = read(store)?;
    if !SECTIONS
        .iter()
        .any(|section| config[*section].get("active_source").is_some())
    {
        return Ok(false);
    }
    commit_migration(store, &digest)?;
    Ok(true)
}

fn commit_migration(store: &ConfigStore, expected: &str) -> Result<()> {
    store.update(|root| {
        assert_digest(store, expected)?;
        let (effective, _) = read(store).map_err(|error| io::Error::other(error.to_string()))?;
        let migration = media::migrate_legacy_media(&effective);
        for section in SECTIONS {
            let Some(original) = root
                .get(section)
                .filter(|value| value.get("active_source").is_some())
                .cloned()
            else {
                continue;
            };
            let configuration = if section == "text_to_image" {
                &migration.text_to_image
            } else {
                &migration.text_to_video
            };
            let mut safe_configuration = configuration.clone();
            if migration
                .needs_attention
                .iter()
                .any(|item| item.field == section || item.field.starts_with(&format!("{section}.")))
            {
                safe_configuration.enabled = false;
            }
            let mut converted = serde_json::to_value(&safe_configuration)
                .map_err(io::Error::other)?
                .as_object()
                .cloned()
                .unwrap();
            converted.insert("legacy_configuration".into(), original);
            converted.insert(
                "migration_diagnostics".into(),
                json!(
                    migration
                        .needs_attention
                        .iter()
                        .filter(|item| item.field == section
                            || item.field.starts_with(&format!("{section}.")))
                        .collect::<Vec<_>>()
                ),
            );
            root.insert(section.into(), Value::Object(converted));
        }
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn patch(
    store: &ConfigStore,
    section: &str,
    edits: &Map<String, Value>,
    clear: &[String],
    expected: &str,
) -> Result<Value> {
    if !SECTIONS.contains(&section) {
        return Err("Unknown media configuration section.".into());
    }
    for field in edits.keys().chain(clear.iter()) {
        if !FIELDS.contains(&field.as_str()) {
            return Err(format!("Unsupported media configuration field: {field}").into());
        }
    }
    for (field, value) in edits {
        let valid = if field == "enabled" {
            value.is_boolean()
        } else if field == "api_key" && value.is_null() {
            true
        } else {
            value.is_string()
        };
        if !valid {
            return Err(format!("Invalid media configuration field type: {field}").into());
        }
    }
    if clear.iter().any(|field| {
        !["api_key", "api_key_env", "base_url", "default_model"].contains(&field.as_str())
    }) {
        return Err("Only media text fields may be explicitly cleared.".into());
    }
    assert_digest(store, expected)?;
    store.update(|root| {
        assert_digest(store, expected)?;
        if root
            .get(section)
            .is_some_and(|value| value.get("active_source").is_some())
        {
            return Err(io::Error::other(
                "Legacy media configuration requires an explicit migration first.",
            ));
        }
        let mut value = root.get(section).cloned().unwrap_or_else(|| json!({}));
        let fields = value
            .as_object_mut()
            .ok_or_else(|| io::Error::other("Media configuration must be an object."))?;
        for (key, value) in edits {
            if key == "api_key" && (value.is_null() || value.as_str() == Some("")) {
                continue;
            }
            fields.insert(key.clone(), value.clone());
        }
        for field in clear {
            fields.insert(field.clone(), json!(""));
        }
        let selected: Map<_, _> = fields
            .iter()
            .filter(|(key, _)| FIELDS.contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let candidate: media::MediaConfig =
            serde_json::from_value(Value::Object(selected)).map_err(io::Error::other)?;
        if !candidate.api_key.is_empty() {
            reqwest::header::HeaderValue::from_str(&format!("Bearer {}", candidate.api_key))
                .map_err(|_| io::Error::other("Media API key is not a valid HTTP credential."))?;
        }
        let checked = media::migrate_legacy_media(
            &json!({section:serde_json::to_value(&candidate).map_err(io::Error::other)?}),
        );
        if let Some(diagnostic) = checked.needs_attention.first() {
            return Err(io::Error::other(format!(
                "Invalid media configuration: {} ({})",
                diagnostic.field, diagnostic.code
            )));
        }
        fields.remove("migration_diagnostics");
        root.insert(section.into(), value);
        Ok(())
    })?;
    inspect(store)
}

#[cfg(test)]
#[path = "media_settings_tests.rs"]
mod tests;
