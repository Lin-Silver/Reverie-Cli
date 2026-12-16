use super::*;

pub(super) fn private_command(text: &str) -> bool {
    let mut words = shlex::Shlex::new(text);
    if !matches!(words.next().as_deref(), Some("/tti" | "/ttv")) {
        return false;
    }
    match words.next().as_deref() {
        Some("key") => true,
        Some("set") => words.next().as_deref() == Some("api_key"),
        _ => false,
    }
}

fn patch(field: &str, value: &str) -> Result<Value> {
    let value = match field {
        "enabled" => match value {
            "on" | "true" => json!(true),
            "off" | "false" => json!(false),
            _ => return Err("Use enabled on|off.".into()),
        },
        "api_format" | "base_url" | "api_key_env" | "default_model" => json!(value),
        "api_key" => return Err("Use /tti key or /ttv key without a value.".into()),
        _ => return Err("Unknown media field. Use /tti help or /ttv help.".into()),
    };
    Ok(json!({field:value}))
}

impl Tui {
    async fn media_defaults(&self) -> Result<Value> {
        let settings = self.request("listSettings", json!({})).await?;
        let media = &settings["settings"]["media"];
        if !media["migration"]["config_digest"].is_string() {
            return Err("This kernel does not expose media configuration management.".into());
        }
        Ok(media.clone())
    }

    pub(super) async fn submit_media_panel(&mut self, cancelled: bool) -> Result<()> {
        let panel = self.panel.as_ref().ok_or("No media form is open.")?;
        if cancelled || panel.selected == 0 {
            self.input = self.panel.take().unwrap().draft;
            return Ok(());
        }
        let action = panel.source["action"]
            .as_str()
            .ok_or("Missing media action.")?;
        let mut payload = panel.source["payload"].clone();
        if matches!(panel.kind, PanelKind::MediaKey) {
            if self.input.text.trim().is_empty() {
                return Err(
                    "Enter a key, or cancel. Use an explicit clear command to remove it.".into(),
                );
            }
            payload["patch"] = json!({"api_key":self.input.text});
        }
        let message = if action == "migrateMediaConfig" {
            "Media compatibility recheck completed; inspect status for remaining diagnostics."
        } else {
            "Media configuration saved."
        };
        self.request(action, payload).await?;
        self.input = self.panel.take().unwrap().draft;
        self.screen.print(message)?;
        Ok(())
    }

    pub(super) fn print_media_reply(&mut self, reply: &Reply) -> Result<()> {
        let message = if reply.fields.get("cancelled").and_then(Value::as_bool) == Some(true) {
            "Media catalogue cancelled"
        } else if reply.kind == "error" || reply.fields.get("catalog_error").is_some() {
            "Media catalogue failed"
        } else {
            "Media catalogue ready"
        };
        self.screen.print(&display_text(&format!(
            "{message}\n{}\nCatalogue entries are provider metadata, not verified generation capabilities.",
            serde_json::to_string_pretty(&reply.fields)?
        )))?;
        Ok(())
    }

    pub(super) async fn media_command(&mut self, command: &str, args: &[String]) -> Result<()> {
        let video = command == "/ttv";
        let section = if video {
            "text_to_video"
        } else {
            "text_to_image"
        };
        match args.first().map(String::as_str).unwrap_or("status") {
            "help" => self.screen.print(&format!(
                "Media commands · {command}\nstatus · models · refresh · stop · select <source> <model-id>\nset enabled on|off · set api_format <format> · set base_url <URL>\nset default_model <id> · set api_key_env <name> · key (masked input)\nclear api_key|api_key_env|base_url|default_model · retry (compatibility review)\nImage format: openai. Video format: openai|agnes. Defaults do not rewrite saved conversations.\nStop cancels only the matching directory; wait for the original refresh result. A completed commit is not rolled back."
            ))?,
            "status" => {
                let media = self.media_defaults().await?;
                self.screen.print(&display_text(&format!(
                    "Media {section} defaults\n{}\nDiagnostics\n{}\nMigration\n{}",
                    serde_json::to_string_pretty(&media[section])?,
                    serde_json::to_string_pretty(&media["diagnostics"])?,
                    serde_json::to_string_pretty(&media["migration"])?
                )))?;
            }
            "models" => {
                let action = if video { "getVideoModelSources" } else { "getImageModelSources" };
                let reply = self.request(action, json!({})).await?;
                self.screen.print(&display_text(&serde_json::to_string_pretty(&reply)?))?;
            }
            "refresh" => {
                if args.len() != 1 { return Err("Use refresh without additional arguments.".into()); }
                if self.background.is_some() || self.plugin_startup.is_some() {
                    return Err("A background operation is active; wait for it to settle.".into());
                }
                let action = if video { "refreshVideoModelSources" } else { "refreshImageModelSources" };
                let payload = json!({"projectRoot":self.host.project_root()?,
                    "operationId":context::operation_id("media")?});
                let pending = self.host.begin_media_refresh(action, &payload)?;
                self.background_id = format!("media:{section}:{}", payload["operationId"].as_str().unwrap());
                self.background_control = Some(payload);
                self.background = Some(tokio::spawn(async move {
                    pending.complete(json!("terminal-media")).await
                }));
                self.screen.print("Media catalogue refreshing; terminal input remains available.")?;
                self.status = format!("Media catalogue refreshing · {command} stop");
            }
            "stop" | "cancel" => {
                self.stop_media_refresh(Some(section)).await?;
            }
            "set" if args.len() == 3 => {
                let patch = patch(&args[1], &args[2])?;
                let media = self.media_defaults().await?;
                self.request("setMediaConfig", json!({"section":section,"patch":patch,
                    "expectedDigest":media["migration"]["config_digest"]})).await?;
                self.screen.print("Media configuration saved.")?;
            }
            "key" => {
                if args.len() != 1 { return Err(format!("Use {command} key without a value; credentials require the masked form.").into()); }
                let media = self.media_defaults().await?;
                self.panel(PanelKind::MediaKey,
                    format!("Media API key · {section}\nValues are masked; empty Enter cancels. Saving replaces only this connection's key."),
                    vec!["Cancel".into(),"Save key".into()],
                    json!({"action":"setMediaConfig","payload":{"section":section,
                        "expectedDigest":media["migration"]["config_digest"]}}),false);
            }
            "clear" if args.len() == 2 && matches!(args[1].as_str(), "api_key"|"api_key_env"|"base_url"|"default_model") => {
                let media = self.media_defaults().await?;
                self.panel(PanelKind::MediaConfirmation,
                    format!("Confirm media change · {section}\nExplicitly clear {}. Saved conversation snapshots are preserved.",args[1]),
                    vec!["Cancel".into(),"Clear field".into()],
                    json!({"action":"setMediaConfig","payload":{"section":section,"patch":{},
                        "clearFields":[args[1]],"expectedDigest":media["migration"]["config_digest"]}}),false);
            }
            "retry" if args.len() == 1 => {
                let media = self.media_defaults().await?;
                self.panel(PanelKind::MediaConfirmation,
                    display_text(&format!("Confirm media change · compatibility recheck\n{}\n{}\nCompatible legacy settings convert automatically. This explicit retry does not enable incompatible connections or request a service.",
                        serde_json::to_string_pretty(&media["diagnostics"])?,serde_json::to_string_pretty(&media["migration"])?)),
                    vec!["Cancel".into(),"Recheck compatibility".into()],
                    json!({"action":"migrateMediaConfig","payload":{"confirmed":true,
                        "expectedDigest":media["migration"]["config_digest"]}}),false);
            }
            "select" if args.len() == 3 => {
                let media = self.media_defaults().await?;
                let action = if video { "selectVideoModel" } else { "selectImageModel" };
                self.request(action,json!({"source":args[1],"modelId":args[2],
                    "expectedDigest":media["migration"]["config_digest"]})).await?;
                self.screen.print("Media model selected; saved conversation snapshots are preserved.")?;
            }
            _ => return Err("Unknown media command. Use /tti help or /ttv help; do not put credentials on the command line.".into()),
        }
        Ok(())
    }

    pub(super) async fn stop_media_refresh(&mut self, section: Option<&str>) -> Result<()> {
        if !self.background_id.starts_with("media:")
            || section
                .is_some_and(|value| !self.background_id.starts_with(&format!("media:{value}:")))
            || self
                .background
                .as_ref()
                .is_none_or(|task| task.is_finished())
        {
            let kind = if section == Some("text_to_video") {
                "video"
            } else {
                "image"
            };
            return self
                .screen
                .print(&format!("No matching {kind} catalogue refresh is active."))
                .map_err(Into::into);
        }
        self.request(
            "stopMediaModelRefresh",
            self.background_control
                .clone()
                .ok_or("Missing media operation owner.")?,
        )
        .await?;
        self.status = "Stopping media catalogue; waiting for the original refresh.".into();
        self.screen.print(&self.status)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_secrets_are_private_before_command_submission() {
        for value in [
            "/tti key",
            "/ttv key value",
            "/tti set api_key value",
            "/ttv set api_key 'unfinished",
        ] {
            assert!(private_command(value), "{value}");
        }
        assert!(!private_command("/tti set api_key_env MEDIA_KEY"));
        assert!(!private_command("/ttv set enabled on"));
    }

    #[test]
    fn media_cli_only_converts_boolean_syntax_and_defers_native_validation() {
        assert_eq!(patch("enabled", "on").unwrap(), json!({"enabled":true}));
        assert_eq!(patch("enabled", "off").unwrap(), json!({"enabled":false}));
        assert_eq!(
            patch("base_url", "bad URL").unwrap(),
            json!({"base_url":"bad URL"})
        );
        assert!(patch("api_key", "secret").is_err());
        assert!(patch("enabled", "maybe").is_err());
        assert!(patch("unexpected", "value").is_err());
    }
}
