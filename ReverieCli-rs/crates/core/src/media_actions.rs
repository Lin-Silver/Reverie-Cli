use crate::{Kernel, Result, media_generation as media, media_settings, models};
use serde_json::{Map, Value, json};

pub(crate) fn section(action: &str) -> &'static str {
    if action.contains("Video") {
        "text_to_video"
    } else {
        "text_to_image"
    }
}

pub(crate) fn configuration(config: &Value, section: &str) -> media::MediaConfig {
    let migrated = media::migrate_legacy_media(config);
    if section == "text_to_video" {
        migrated.text_to_video
    } else {
        migrated.text_to_image
    }
}

pub(crate) fn sources(config: &Value, section: &str) -> Value {
    let selected = configuration(config, section);
    let source = if selected.api_format == media::MediaApiFormat::Agnes {
        "agnes"
    } else {
        "openai"
    };
    let connection = media::MediaClient::catalog_connection(&selected).ok();
    let cache = &config[section]["model_catalog"];
    let current = connection
        .as_deref()
        .is_some_and(|key| cache["connection_key"] == key);
    let mut entries = if current {
        cache["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let id = row["id"].as_str().filter(|id| {
                    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
                })?;
                let display = row["display_name"].as_str().unwrap_or(id);
                let modalities = row["output_modalities"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|value| matches!(*value, "image" | "video" | "text" | "audio"))
                    .collect::<Vec<_>>();
                Some(
                    json!({"id":id,"display_name":display,"output_modalities":modalities,
                "metadata_source":"provider_catalog","capability_verified":false}),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    if !selected.default_model.is_empty()
        && !entries
            .iter()
            .any(|entry| entry["id"] == selected.default_model)
    {
        entries.insert(
            0,
            json!({"id":selected.default_model,"display_name":selected.default_model,
            "metadata_source":"configured_default","capability_verified":false}),
        );
    }
    for entry in &mut entries {
        let fields = entry
            .as_object_mut()
            .expect("Media catalogue contains only objects");
        for (key, value) in [
            ("description", json!("")),
            ("supports_edit", json!(false)),
            ("input_modalities", json!(["text"])),
            ("output_modalities", json!([])),
            ("supported_sizes", json!([])),
            ("default_size", json!("")),
            ("exists", json!(false)),
        ] {
            fields.entry(key).or_insert(value);
        }
    }
    let active = (!selected.default_model.is_empty()).then(|| {
        json!({"id":selected.default_model,
        "display_name":selected.default_model,"source":source,"supports_edit":false})
    });
    json!({"active_source":source,"active_model":active,
        "sources":[{"id":source,"display_name":if source=="agnes"{"Agnes video"}else{"OpenAI compatible"},
        "active":true,"enabled":selected.enabled,"selected_model_id":selected.default_model,
        "api_key_available":connection.is_some(),"requires_api_key":true,"configured_count":entries.len(),
        "models":entries,"catalog_current":current}],"diagnostics":media::migrate_legacy_media(config).needs_attention})
}

impl Kernel {
    pub(crate) fn media_settings_view(
        &self,
        config: &Value,
        session: Option<&str>,
    ) -> Result<Value> {
        let mut settings = models::settings(config, &self.config.path, self.workspace_mode);
        if session.is_none() {
            settings["media"] = media_settings::inspect(&self.config)?;
        }
        Ok(settings)
    }

    pub(crate) fn handle_media(
        &mut self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        if matches!(action, "getImageModelSources" | "getVideoModelSources") {
            let config =
                self.session_config(payload["sessionId"].as_str(), models::SelectionUse::State)?;
            let section = section(action);
            let field = if section == "text_to_video" {
                "videoModels"
            } else {
                "imageModels"
            };
            return Ok((
                if section == "text_to_video" {
                    "video-models"
                } else {
                    "image-models"
                },
                json!({field:sources(&config,section)}),
            ));
        }
        if payload.get("sessionId").is_some() {
            return Err("Media connection edits apply to the selected global/workspace configuration; conversation snapshots are preserved.".into());
        }
        match action {
            "migrateMediaConfig" => {
                let expected = payload["expectedDigest"]
                    .as_str()
                    .ok_or("An inspected media config digest is required.")?;
                media_settings::migrate(
                    &self.config,
                    expected,
                    payload["confirmed"].as_bool() == Some(true),
                )?;
            }
            "setMediaConfig" => {
                let section = payload["section"]
                    .as_str()
                    .ok_or("Media section is required.")?;
                let edits = payload["patch"]
                    .as_object()
                    .ok_or("Media patch must be an object.")?;
                let clear = match payload.get("clearFields") {
                    None => Vec::new(),
                    Some(Value::Array(fields)) => fields
                        .iter()
                        .map(|field| {
                            field
                                .as_str()
                                .map(str::to_owned)
                                .ok_or("Media clearFields must contain field names.")
                        })
                        .collect::<std::result::Result<Vec<_>, _>>()?,
                    Some(_) => return Err("Media clearFields must be an array.".into()),
                };
                let expected = payload["expectedDigest"]
                    .as_str()
                    .ok_or("An inspected media config digest is required.")?;
                media_settings::patch(&self.config, section, edits, &clear, expected)?;
            }
            "selectImageModel" | "selectVideoModel" => {
                let section = section(action);
                let config = self.scoped_effective()?;
                let catalogue = sources(&config, section);
                let source = payload["source"]
                    .as_str()
                    .ok_or("Media model source is required.")?;
                if catalogue["active_source"] != source {
                    return Err("Media connection changed; reload its model catalogue.".into());
                }
                let model = payload["modelId"]
                    .as_str()
                    .or_else(|| payload["model"].as_str())
                    .filter(|model| !model.is_empty())
                    .ok_or("Media model identity is required.")?;
                if !catalogue["sources"][0]["models"]
                    .as_array()
                    .is_some_and(|entries| entries.iter().any(|entry| entry["id"] == model))
                {
                    return Err("Selected media model is not in the current catalogue or configured default.".into());
                }
                let preview = media_settings::inspect(&self.config)?;
                let expected = payload["expectedDigest"]
                    .as_str()
                    .unwrap_or_else(|| preview["migration"]["config_digest"].as_str().unwrap());
                media_settings::patch(
                    &self.config,
                    section,
                    &Map::from_iter([("default_model".into(), json!(model))]),
                    &[],
                    expected,
                )?;
                let config = self.scoped_effective()?;
                let catalogue = sources(&config, section);
                let field = if section == "text_to_video" {
                    "videoModels"
                } else {
                    "imageModels"
                };
                return Ok((
                    if section == "text_to_video" {
                        "video-model.selected"
                    } else {
                        "image-model.selected"
                    },
                    json!({"selected":catalogue["active_model"],field:catalogue}),
                ));
            }
            _ => return Err("Unknown media configuration action.".into()),
        }
        let config = self.scoped_effective()?;
        Ok((
            "media.updated",
            json!({"settings":self.media_settings_view(&config,None)?,"workspace":self.workspace(&config)}),
        ))
    }
}
