use super::*;
use crate::{config::ConfigStore, modelscope, nvidia, opencode};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod opencode_tests;

pub struct PendingModelRefresh {
    store: ConfigStore,
    config: Value,
    source: String,
    force: bool,
}

impl KernelHost {
    pub fn begin_model_refresh(&self, payload: &Value) -> Result<PendingModelRefresh> {
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            kernel.configure_project(root)?;
        }
        let mut config = kernel.session_config(
            payload["sessionId"].as_str(),
            crate::models::SelectionUse::Catalog,
        )?;
        let source = payload["source"].as_str().unwrap_or_else(|| {
            if config["active_model_source"] == "nvidia" {
                "nvidia"
            } else if config["active_model_source"] == "opencode" {
                "opencode"
            } else {
                "modelscope"
            }
        });
        if !matches!(source, "modelscope" | "nvidia" | "opencode")
            && !models::named::supported(source)
        {
            return Err("Unsupported provider catalog source.".into());
        }
        let source = source.to_owned();
        if source == "opencode" {
            if config["opencode"].is_null() {
                config["opencode"] = json!({});
            }
            config["opencode"]["request_context"] = crate::request_identity::context(
                payload["sessionId"].as_str(),
                &kernel.project_root,
                None,
            );
        }
        Ok(PendingModelRefresh {
            store: ConfigStore::at(kernel.config.path.clone()),
            source,
            config,
            force: payload["force"].as_bool().unwrap_or(false),
        })
    }
}

impl PendingModelRefresh {
    async fn fetch(mut self) -> Result<Value> {
        let source = self.source.as_str();
        let cfg = &self.config[source];
        if models::named::supported(source) {
            let mut error = None;
            match models::named::fetch(&self.config, source, self.force).await {
                Ok(cache) if !cache.is_null() => {
                    let current = self.store.update_provider(source, false, |section| {
                        let connection =
                            models::named::connection_key(&json!({source:section}), source)
                                .map_err(|error| std::io::Error::other(error.to_string()))?;
                        if cache["connection_key"] != connection {
                            return Err(std::io::Error::other(
                                "Provider connection changed during refresh.",
                            ));
                        }
                        if section["model_catalog"] == cfg["model_catalog"] {
                            section["model_catalog"] = cache;
                        }
                        Ok(())
                    })?;
                    self.config[source]["model_catalog"] = current["model_catalog"].clone();
                }
                Ok(_) => {}
                Err(failure) => error = Some(failure.to_string()),
            }
            let mut reply = json!({"models":models::sources(&self.config)});
            if let Some(error) = error {
                reply["catalog_error"] = json!(error);
            }
            return Ok(reply);
        }
        let mut error = None;
        let proxy = self.config["api_proxy"].as_str().unwrap_or("");
        let fetched = match source {
            "nvidia" => nvidia::fetch(cfg, proxy).await,
            "opencode" => opencode::fetch(cfg, proxy).await,
            _ => modelscope::fetch(cfg, proxy).await,
        };
        match fetched {
            Ok(Some(cache)) => {
                let current = self.store.update_provider(source, false, |section| {
                    let connection = if source == "nvidia" {
                        nvidia::connection_key(section)
                    } else if source == "opencode" {
                        opencode::connection_key(section)
                    } else {
                        modelscope::connection_key(section)
                    };
                    if cache["connection_key"] != connection {
                        return Err(std::io::Error::other(
                            "Provider connection changed during refresh.",
                        ));
                    }
                    if section["model_catalog"] == cfg["model_catalog"] {
                        section["model_catalog"] = cache;
                    }
                    Ok(())
                })?;
                self.config[source]["model_catalog"] = current["model_catalog"].clone();
            }
            Ok(None) => {}
            Err(e) => {
                let message = e.to_string();
                if source == "opencode" {
                    let current = self.store.update_provider(source, false, |section| {
                        if opencode::connection_key(section) != opencode::connection_key(cfg) {
                            return Err(std::io::Error::other(
                                "OpenCode connection changed during refresh.",
                            ));
                        }
                        if section["model_catalog"] == cfg["model_catalog"] {
                            opencode::mark_stale(section, &message);
                        }
                        Ok(())
                    })?;
                    self.config[source]["model_catalog"] = current["model_catalog"].clone();
                }
                error = Some(message);
            }
        }
        let mut reply = json!({"models":models::sources(&self.config)});
        if let Some(message) = error {
            reply["catalog_error"] = json!(message);
        }
        Ok(reply)
    }

    pub async fn complete(self, id: Value) -> Reply {
        match self.fetch().await {
            Ok(fields) => Reply::new(
                Some(id),
                "models",
                fields.as_object().cloned().unwrap_or_default(),
            ),
            Err(e) => Reply::error(id, e),
        }
    }
}
