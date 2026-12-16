use super::*;

pub(super) fn private_headers_command(text: &str) -> bool {
    let mut words = shlex::Shlex::new(text);
    matches!(
        words.next().as_deref(),
        Some("/opencode" | "/codex" | "/model")
    ) && words
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("headers"))
}

fn headers_patch(input: &str) -> Result<Value> {
    if input.trim() == "{}" {
        return Ok(json!({}));
    }
    let mut headers = serde_json::Map::new();
    let mut names = HashSet::new();
    for line in input.lines() {
        let (name, value) = line
            .split_once('=')
            .ok_or("Use one Header-Name=value per line, or {} to clear. Values are not shown.")?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
            || value.contains(['\r', '\0'])
        {
            return Err("Invalid header name or value. Values are not shown.".into());
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err("Header names must be unique, ignoring case. Values are not shown.".into());
        }
        headers.insert(name.into(), json!(value));
    }
    if headers.is_empty() {
        return Err("Enter at least one Header-Name=value, or {} to clear.".into());
    }
    Ok(Value::Object(headers))
}

fn provider_label(source: &str) -> &'static str {
    if source == "nvidia" {
        "NVIDIA"
    } else if source == "opencode" {
        "OpenCode"
    } else {
        "ModelScope"
    }
}

fn provider_source<'a>(reply: &'a Value, source: &str) -> Result<&'a Value> {
    reply["models"]["sources"]
        .as_array()
        .and_then(|sources| sources.iter().find(|s| s["id"] == source))
        .ok_or_else(|| format!("{} is unavailable.", provider_label(source)).into())
}

fn endpoint_patch(field: &str, input: &str) -> Value {
    let value = match input.trim().to_ascii_lowercase().as_str() {
        "clear" | "default" | "none" | "off" => "",
        _ => input.trim(),
    };
    json!({field:value})
}

fn key_patch(input: &str) -> Result<Value> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Enter an API key or env:VARIABLE_NAME.".into());
    }
    if let Some((prefix, variable)) = input.split_once(':')
        && prefix.eq_ignore_ascii_case("env")
    {
        if variable.trim().is_empty() {
            return Err("An environment variable name is required.".into());
        }
        return Ok(json!({"api_key_env":variable.trim()}));
    }
    Ok(json!({"api_key":input}))
}

impl Tui {
    fn headers_panel(&mut self, action: &str, payload: Value, label: &str) {
        self.panel(
            PanelKind::RequestHeaders,
            format!("Custom request headers · {label}\nHeader-Name=value · Ctrl+J adds a line · {{}} clears all custom headers.\nReplacement overwrites all existing custom headers. Values are masked."),
            vec!["Cancel".into(), "Review headers".into()],
            json!({"action":action,"payload":payload,"label":label}),
            false,
        );
    }

    pub(super) async fn provider_headers(&mut self, source: &str) -> Result<()> {
        let catalog = self
            .request("getModelSources", json!({"sessionId":self.session}))
            .await?;
        let record = catalog["models"]["sources"]
            .as_array()
            .and_then(|sources| sources.iter().find(|record| record["id"] == source))
            .ok_or("This provider is unavailable.")?;
        let label = record["display_name"].as_str().unwrap_or(source);
        self.headers_panel(
            "setProviderConfig",
            json!({"source":source,"sessionId":self.session}),
            label,
        );
        Ok(())
    }

    pub(super) async fn standard_headers(&mut self, args: &[String]) -> Result<()> {
        let [number] = args else {
            return Err("Use /model headers <number>.".into());
        };
        let index = number
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .ok_or("Enter a positive standard model number from /model.")?;
        let catalog = self.request("getModelSources", json!({})).await?;
        let record = catalog["models"]["sources"]
            .as_array()
            .and_then(|sources| sources.iter().find(|record| record["id"] == "standard"))
            .and_then(|source| source["models"].get(index))
            .ok_or("Standard model number is out of range.")?;
        let profile = record["profile_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Standard model profile has no identity.")?;
        self.headers_panel(
            "updateStandardModel",
            json!({"index":index,"profileId":profile}),
            &format!("standard #{number} · {profile}"),
        );
        Ok(())
    }

    pub(super) async fn confirm_model_removal(&mut self, args: &[String]) -> Result<()> {
        let [number] = args else {
            return Err("Use /model delete <number>.".into());
        };
        let index = number
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .ok_or("Enter a positive standard model number from /model.")?;
        let catalog = self.request("getModelSources", json!({})).await?;
        let model = catalog["models"]["sources"]
            .as_array()
            .and_then(|sources| sources.iter().find(|s| s["id"] == "standard"))
            .and_then(|source| source["models"].get(index))
            .ok_or("Standard model number is out of range.")?;
        let profile = model["profile_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Standard model profile has no identity.")?;
        let name = model["display_name"].as_str().unwrap_or_default();
        let transport = model["transport"].as_str().unwrap_or_default();
        self.panel(
            PanelKind::ModelRemoval,
            format!("Delete standard model #{number}?"),
            vec![
                "Cancel".into(),
                format!("Delete {name} ({transport}) · {profile}"),
            ],
            json!({"profileId":profile}),
            false,
        );
        Ok(())
    }

    pub(super) async fn show_model_catalog(&mut self, only: Option<&str>) -> Result<()> {
        if only.is_none() || only == Some("opencode") {
            let reply = self
                .request(
                    "refreshModelSources",
                    json!({"sessionId":self.session,"source":"opencode"}),
                )
                .await?;
            if let Some(error) = reply["catalog_error"].as_str() {
                self.screen.print(error)?;
            }
        }
        let catalog = self
            .request("getModelSources", json!({"sessionId":self.session}))
            .await?;
        let mut rows = Vec::new();
        let mut labels = Vec::new();
        for source in catalog["models"]["sources"]
            .as_array()
            .ok_or("Missing model sources.")?
        {
            let id = source["id"].as_str().ok_or("Invalid model source.")?;
            if only.is_some_and(|wanted| wanted != id) {
                continue;
            }
            for model in source["models"].as_array().into_iter().flatten() {
                if model["selectable"] == false || source["catalog_stale"] == true {
                    self.screen.print(&format!(
                        "{} · {} (unavailable: {})",
                        source["display_name"].as_str().unwrap_or(id),
                        model["id"].as_str().unwrap_or(""),
                        if source["catalog_stale"] == true {
                            "stale API catalog"
                        } else {
                            model["unavailable_reason"]
                                .as_str()
                                .unwrap_or("unsupported model")
                        }
                    ))?;
                    continue;
                }
                let detail = if id == "standard" {
                    model["transport"].as_str().unwrap_or("openai-chat")
                } else {
                    source["display_name"].as_str().unwrap_or(id)
                };
                labels.push(format!(
                    "{} ({detail})",
                    model["display_name"].as_str().unwrap_or_default()
                ));
                rows.push(json!({"source":id,"id":model["id"],"profile_id":model["profile_id"]}));
            }
        }
        if rows.is_empty() {
            return Err("No models available in this catalog.".into());
        }
        self.panel(
            PanelKind::Models,
            "Choose model".into(),
            labels,
            json!(rows),
            false,
        );
        Ok(())
    }

    fn provider_key_panel(&mut self, source: &'static str, activate: bool) {
        self.panel(
            PanelKind::ProviderKey { source, activate },
            format!("{} API key or env:VARIABLE_NAME", provider_label(source)),
            vec!["Cancel".into(), "Save credential".into()],
            Value::Null,
            false,
        );
    }

    async fn save_provider(&self, source: &str, patch: Value) -> Result<Value> {
        self.request(
            "setProviderConfig",
            json!({"source":source,"sessionId":self.session,"patch":patch}),
        )
        .await
    }

    pub(super) async fn submit_provider_input(&mut self, cancelled: bool) -> Result<()> {
        let panel = self.panel.take().ok_or("No provider form is open.")?;
        let input = std::mem::replace(&mut self.input, panel.draft);
        if cancelled || panel.selected == 0 {
            return Ok(());
        }
        match panel.kind {
            PanelKind::RequestHeaders => {
                let headers = headers_patch(&input.text)?;
                let names = headers
                    .as_object()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>();
                let action = panel.source["action"]
                    .as_str()
                    .ok_or("Missing header action.")?;
                let mut payload = panel.source["payload"].clone();
                if action == "updateStandardModel" {
                    payload["model"] = json!({"custom_headers":headers});
                } else {
                    payload["patch"] = json!({"custom_headers":headers});
                }
                self.panel(
                    PanelKind::RequestHeadersConfirmation,
                    format!("Review request headers · {}\n{}\nValues remain hidden. Saving replaces all custom headers for this target.", panel.source["label"].as_str().unwrap_or_default(), if names.is_empty() { "Clear all custom headers".into() } else { format!("Header names: {}",names.join(", ")) }),
                    vec!["Cancel".into(), "Save headers".into()],
                    json!({"action":action,"payload":payload}),
                    false,
                );
                return Ok(());
            }
            PanelKind::ProviderKey { source, activate } => {
                let updated = self.save_provider(source, key_patch(&input.text)?).await?;
                if activate {
                    self.activate_provider(provider_source(&updated, source)?)
                        .await?;
                } else {
                    self.screen
                        .print(&format!("{} credential saved.", provider_label(source)))?;
                }
            }
            PanelKind::ProviderUrl { source, field } => {
                self.save_provider(source, endpoint_patch(field, &input.text))
                    .await?;
            }
            _ => return Err("Unexpected provider form.".into()),
        }
        self.refresh().await
    }

    async fn activate_provider(&mut self, source: &Value) -> Result<()> {
        let id = source["id"].as_str().ok_or("Missing provider source.")?;
        let label = provider_label(id);
        if source["enabled"] == false {
            return Err(format!("{label} is disabled.").into());
        }
        if source["api_key_source"] == "none" && id != "opencode" {
            return Err(format!(
                "{label} API key is unavailable. Check the configured environment variable."
            )
            .into());
        }
        let model = source["selected_model_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{label} has no available models."))?;
        let selection = json!({"source":id,"modelId":model,
            "reasoning":source["selected_reasoning"]["value"]});
        let mut conversation = selection.clone();
        conversation["sessionId"] = json!(self.session);
        self.request("selectModel", conversation).await?;
        self.request("selectModel", selection).await.map_err(|e| {
            format!(
                "{label} is active in this conversation. Updating the workspace default failed: {e}"
            )
        })?;
        self.screen.print(&format!(
            "{label} activated for this conversation and new conversations."
        ))?;
        Ok(())
    }

    async fn provider_status(&mut self, id: &str) -> Result<()> {
        let reply = self
            .request("getModelSources", json!({"sessionId":self.session}))
            .await?;
        let source = provider_source(&reply, id)?;
        let label = provider_label(id);
        let values = &source["config"]["values"];
        let origin = match source["api_key_source"].as_str() {
            Some("config") => "saved key",
            Some("env") => "environment",
            _ => "not set",
        };
        let model = source["selected_model_id"].as_str().unwrap_or("");
        let row = source["models"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["id"] == model));
        let context = row
            .and_then(|r| r["context_length"].as_u64())
            .map(|n| n.to_string())
            .unwrap_or_else(|| "unknown".into());
        if id == "opencode" {
            self.screen.print(&format!("OpenCode\nModel: {model}\nTransport: {}\nContext: {context}\nCatalog: {}\nClient preset: {}\nAPI URL: {}",
                row.and_then(|r|r["transport"].as_str()).unwrap_or("unknown"),
                source["catalog_status"].as_str().unwrap_or("unavailable"),
                values["client_preset"].as_str().unwrap_or("opencode"),
                values["api_url"].as_str().unwrap_or("")))?;
            return Ok(());
        }
        self.screen.print(&format!(
            "{label}\nActive source: {}\nEnabled: {}\nModel: {model}\nTransport: OpenAI Chat Completions\nContext: {context}\nVision: {}\nReasoning: {}\nAPI key: {origin}\nOpenAI base URL: {}\nMax output tokens: {}",
            reply["models"]["active_source"].as_str().unwrap_or("standard"),source["enabled"]==true,
            row.is_some_and(|r|r["vision"]==true),source["selected_reasoning"]["value"].as_str().unwrap_or(""),
            values["api_url"].as_str().unwrap_or(""),values["max_tokens"]
        ))?;
        if id == "nvidia" {
            self.screen.print(&format!(
                "Request endpoint override (Step 5): {}",
                values["endpoint"].as_str().unwrap_or("")
            ))?;
        }
        Ok(())
    }

    pub(super) async fn show_provider_reasoning(&mut self, id: &'static str) -> Result<()> {
        let reply = self
            .request("getModelSources", json!({"sessionId":self.session}))
            .await?;
        let source = provider_source(&reply, id)?;
        let choices = &source["selected_reasoning"];
        let options = choices["options"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if options.is_empty() {
            self.screen.print(&format!(
                "{} model does not expose configurable thinking depth.",
                provider_label(id)
            ))?;
            return Ok(());
        }
        let labels = options
            .iter()
            .map(|option| option["label"].as_str().unwrap_or("").to_owned())
            .collect();
        let rows: Vec<_> = options.iter().map(|option| json!({"source":id,"id":source["selected_model_id"],"reasoning":option["id"]})).collect();
        self.panel(
            PanelKind::Models,
            format!("{} thinking", provider_label(id)),
            labels,
            json!(rows),
            false,
        );
        self.panel.as_mut().unwrap().selected = options
            .iter()
            .position(|option| option["id"] == choices["value"])
            .unwrap_or(0);
        Ok(())
    }

    pub(super) async fn provider_command(
        &mut self,
        id: &'static str,
        args: &[String],
    ) -> Result<()> {
        let label = provider_label(id);
        let action = args
            .first()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let rest = args.get(1..).unwrap_or_default();
        match (action.as_str(), rest) {
            ("headers", []) if id == "opencode" => return self.provider_headers(id).await,
            ("", []) => {
                self.provider_status(id).await?;
                return if id == "nvidia" { Ok(()) } else { self.show_model_catalog(Some(id)).await };
            }
            ("status" | "check", []) => return self.provider_status(id).await,
            ("key" | "apikey" | "api-key" | "login", []) => {
                self.provider_key_panel(id, false);
                return Ok(());
            }
            ("activate" | "use", []) => {
                let reply = self.request("getModelSources", json!({"sessionId":self.session})).await?;
                let source = provider_source(&reply, id)?;
                if id!="opencode" && source["enabled"] != false && source["api_key_source"] == "none" {
                    self.provider_key_panel(id, true);
                    return Ok(());
                }
                self.activate_provider(source).await?;
            }
            ("model", []) => return self.show_model_catalog(Some(id)).await,
            ("refresh", []) => {
                if id == "opencode" {
                    return self.show_model_catalog(Some(id)).await;
                }
                let reply = self.request("refreshModelSources", json!({"sessionId":self.session,"source":id})).await?;
                if let Some(error) = reply["catalog_error"].as_str() {
                    self.screen.print(error)?;
                }
                return self.show_model_catalog(Some(id)).await;
            }
            ("key-env", [name]) => {
                self.save_provider(id, json!({"api_key_env":name})).await?;
            }
            ("preset", [name]) if id=="opencode" => {
                self.save_provider(id,json!({"client_preset":name})).await?;
                self.screen.print(&format!("OpenCode client preset: {name}"))?;
            }
            ("url" | "endpoint" | "base-url" | "baseurl", []) => {
                let reply = self.request("getModelSources", json!({"sessionId":self.session})).await?;
                let field = if id == "nvidia" && action == "endpoint" { "endpoint" } else { "api_url" };
                let url = provider_source(&reply, id)?["config"]["values"][field].as_str().unwrap_or("");
                let hint = if field == "endpoint" { "endpoint override: absolute URL or /path" } else { "OpenAI base URL" };
                self.panel(
                    PanelKind::ProviderUrl { source: id, field },
                    format!("{label} {hint} (clear restores the default)"),
                    vec!["Cancel".into(), "Save endpoint".into()], Value::Null, false,
                );
                self.input.insert(url);
                self.panel.as_mut().unwrap().selected = 1;
                return Ok(());
            }
            ("url" | "endpoint" | "base-url" | "baseurl", [url]) => {
                let field = if id == "nvidia" && action == "endpoint" { "endpoint" } else { "api_url" };
                self.save_provider(id, endpoint_patch(field, url)).await?;
            }
            ("model", [model, reasoning @ ..]) if reasoning.len() <= 1 => {
                self.request("selectModel",json!({"sessionId":self.session,"source":id,"modelId":model,"reasoning":reasoning.first()})).await?;
                if reasoning.is_empty() {
                    self.refresh().await?;
                    return self.show_provider_reasoning(id).await;
                }
            }
            ("thinking" | "reasoning" | "effort", []) => return self.show_provider_reasoning(id).await,
            ("thinking" | "reasoning" | "effort", [choice]) => {
                let reply = self.request("getModelSources", json!({"sessionId":self.session})).await?;
                let source = provider_source(&reply, id)?;
                self.request("selectModel", json!({"sessionId":self.session,"source":id,"modelId":source["selected_model_id"],"reasoning":choice})).await?;
            }
            _ => return Err(format!("Use /{id} [status | key | activate | model [id [reasoning]] | thinking [choice] | key-env <variable> | endpoint [URL] | refresh]{}.", if id=="opencode" {" or /opencode headers or /opencode preset reverie|opencode|codex|claude-code"}else{""}).into()),
        }
        self.refresh().await
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    #[test]
    fn explicit_header_text_preserves_values_and_clear_is_deliberate() {
        assert_eq!(
            headers_patch("X-One=a=b:c\nX-Unicode=中文😀").unwrap(),
            json!({"X-One":"a=b:c","X-Unicode":"中文😀"})
        );
        assert_eq!(
            headers_patch("Authorization= standard value ").unwrap(),
            json!({"Authorization":" standard value "})
        );
        assert_eq!(headers_patch("{}").unwrap(), json!({}));
        assert!(headers_patch("").is_err());
    }

    #[test]
    fn duplicate_and_invalid_headers_never_echo_secret_values() {
        for input in [
            "X-One=secret\nX-One=other",
            "X-One=secret\nx-one=other",
            "bad name=secret",
            "=secret",
            "secret",
            "X-One=secret\0",
        ] {
            let error = headers_patch(input).unwrap_err().to_string();
            assert!(!error.contains("secret"));
        }
    }

    #[test]
    fn header_privacy_uses_the_same_quoted_and_case_insensitive_actions_as_commands() {
        for command in [
            "/opencode HEADERS X-Key=secret",
            "/opencode 'headers' X-Key=secret",
            "/opencode hea\\ders X-Key=secret",
            "/codex \"headers\" X-Key=secret",
            "/model headers 1 X-Key='unfinished secret",
        ] {
            assert!(private_headers_command(command), "{command}");
        }
    }

    #[test]
    fn inline_header_commands_are_private_even_when_rejected() {
        for command in [
            "/opencode headers",
            "/codex headers Authorization=secret",
            "/model headers 1 X-Key=secret",
        ] {
            assert!(private_headers_command(command));
        }
        assert!(!private_headers_command("/model headers-other"));
        assert!(!private_headers_command("/opencode preset codex"));
    }
}
