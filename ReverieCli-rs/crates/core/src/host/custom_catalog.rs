use super::*;
use crate::{config::ConfigStore, custom_providers as custom};

pub struct PendingCustomOperation {
    kernel: Kernel,
    action: String,
    payload: Value,
    cancel: CancellationToken,
}

impl KernelHost {
    pub fn is_custom_action(action: &str) -> bool {
        matches!(
            action,
            "addCustomProvider"
                | "updateCustomProvider"
                | "deleteCustomProvider"
                | "refreshCustomProviderModels"
                | "selectCustomProviderModel"
        )
    }

    pub fn begin_custom_operation(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<PendingCustomOperation> {
        if !Self::is_custom_action(action) {
            return Err("Unknown custom provider operation.".into());
        }
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            kernel.configure_project(root)?;
        }
        // The operation owns its original scope even while another request navigates elsewhere.
        let mut bound =
            Kernel::with_app_root(kernel.project_root.clone(), kernel.app_root.clone())?;
        bound.project_data_dir = kernel.project_data_dir.clone();
        bound.assistant_mode = kernel.assistant_mode;
        bound.workspace_mode = kernel.workspace_mode;
        bound.config = ConfigStore::at(kernel.config.path.clone());
        Ok(PendingCustomOperation {
            kernel: bound,
            action: action.to_owned(),
            payload: payload.clone(),
            cancel: self.context_cancel.child_token(),
        })
    }
}

impl PendingCustomOperation {
    async fn perform(mut self) -> Result<Value> {
        if self.cancel.is_cancelled() {
            return Err("Custom provider operation cancelled.".into());
        }
        if self.action == "selectCustomProviderModel" {
            let cancel = self.cancel.clone();
            return tokio::task::spawn_blocking(move || {
                if cancel.is_cancelled(){return Err("Custom provider operation cancelled.".into());}
                let provider=self.payload["providerId"].as_str().or(self.payload["provider"].as_str()).ok_or("providerId is required.")?;
                let model=self.payload["modelId"].as_str().or(self.payload["model"].as_str()).ok_or("modelId is required.")?;
                let context=self.payload.get("contextLimit").map(|value|value.as_u64().ok_or("contextLimit must be a positive integer.")).transpose()?;
                let selected=self.kernel.select_custom_model(provider,model,context,self.payload["reasoning"].as_str(),self.payload["sessionId"].as_str())?;
                let record=custom::find(&selected["custom_providers"],provider)?;
                let mut fields=json!({"workspace":self.kernel.workspace(&selected)});
                if self.payload["compact"]==true {
                    let picked = record["models"]
                        .as_array()
                        .and_then(|items| items.iter().find(|item| item["id"] == record["selected_model_id"]))
                        .ok_or("Selected custom model is missing from its catalog.")?;
                    // Compact replies still need the selected record, not just the workspace summary.
                    // Keep provider credentials, headers and the rest of the catalog out of this reply.
                    let provider = serde_json::Map::from_iter([
                        "id", "enabled", "selected_model_id", "selected_model_display_name",
                        "max_context_tokens", "max_tokens", "supports_vision", "thinking",
                        "reasoning_effort",
                    ].into_iter().filter_map(|key| record.get(key).map(|value| (key.to_owned(), value.clone()))));
                    fields["selection"] = json!({"active_source":"custom","provider_id":record["id"],
                        "provider":provider,"model":custom::views::model(&record, picked)});
                } else {
                    fields["models"]=models::sources(&selected);
                    fields["provider"]=custom::views::provider(&selected,&record);
                }
                Ok(fields)
            }).await?;
        }
        let legacy = self.kernel.app_root.join(".reverie/profiles");
        if let Some(recovery) = self.payload.get("recovery") {
            if self.action != "updateCustomProvider" {
                return Err("Custom transaction recovery is an explicit update operation.".into());
            }
            let receipt = recovery["receipt"]
                .as_str()
                .ok_or("Custom recovery receipt is required.")?;
            let receipt = PathBuf::from(receipt);
            let mode = recovery["action"]
                .as_str()
                .ok_or("Custom recovery action is required.")?
                .to_owned();
            let cancel = self.cancel.clone();
            return tokio::task::spawn_blocking(move || {
                if cancel.is_cancelled(){return Err("Custom provider operation cancelled.".into());}
                match mode.as_str() {
                    "retry"=>{self.kernel.config.custom_retry(&legacy,&receipt)?;}
                    "restore"=>self.kernel.config.custom_restore(&legacy,&receipt)?,
                    _=>return Err("Custom recovery action must be retry or restore.".into()),
                }
                let config=self.kernel.scoped_effective()?;
                Ok(json!({"models":models::sources(&config),"workspace":self.kernel.workspace(&config),"recovery":{"status":"completed","action":mode}}))
            }).await?;
        }
        let snapshot = self.kernel.config.custom_snapshot(&legacy)?;
        let section = snapshot
            .effective
            .get("custom_providers")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let mut records = section["providers"].as_array().cloned().unwrap_or_default();
        let (mut record, refresh) = if self.action == "addCustomProvider" {
            (
                custom::create(
                    &section,
                    self.payload
                        .get("provider")
                        .filter(|value| value.is_object())
                        .unwrap_or(&self.payload),
                )?,
                true,
            )
        } else {
            let reference = self.payload["providerId"]
                .as_str()
                .or(self.payload["provider"].as_str())
                .ok_or("providerId is required.")?;
            let mut record = custom::find(&section, reference)?;
            let refresh = if self.action == "updateCustomProvider" {
                custom::patch(&mut record, &self.payload)?
            } else {
                self.action == "refreshCustomProviderModels"
            };
            (record, refresh)
        };
        let id = record["id"].as_str().unwrap().to_owned();
        let forget_reasoning = self.action == "deleteCustomProvider"
            || self.action == "updateCustomProvider"
                && (refresh
                    || self.payload["clearFields"]
                        .as_array()
                        .is_some_and(|fields| fields.iter().any(|field| field == "api_key")));
        let mut sync_error = None;
        if refresh {
            let proxy = self.kernel.scoped_effective()?["api_proxy"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let connection_key = custom::catalog::connection_key(&record)?;
            match custom::catalog::fetch(
                &record,
                &proxy,
                &self.cancel,
                self.action == "refreshCustomProviderModels",
            )
            .await
            {
                Ok(rows) => {
                    record["models"] = json!(rows);
                    record["models_synced_at"] =
                        json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
                    if !record["model_catalog"].is_object() {
                        record["model_catalog"] = json!({});
                    }
                    record["model_catalog"]["connection_key"] = json!(connection_key);
                    record["model_catalog"]["models"] = record["models"].clone();
                }
                Err(error)
                    if !self.cancel.is_cancelled()
                        && self.action != "refreshCustomProviderModels" =>
                {
                    sync_error = Some(error.to_string())
                }
                Err(error) => return Err(error),
            }
        }
        if self.action == "deleteCustomProvider" {
            records.retain(|row| row["id"] != id);
        } else if let Some(existing) = records.iter_mut().find(|row| row["id"] == id) {
            *existing = record;
        } else {
            records.push(record);
        }
        let cancel = self.cancel.clone();
        tokio::task::spawn_blocking(move || {
            let defaults=self.kernel.scoped_effective()?;
            crate::session::defaults::freeze_inheriting(&self.kernel.app_root,&self.kernel.project_data_dir,&self.kernel.project_root,self.kernel.workspace_mode,&defaults)?;
            let written=self.kernel.config.custom_save_cancellable(&snapshot,&records,&||cancel.is_cancelled())?;
            if forget_reasoning && !written.manifest.as_os_str().is_empty() {
                crate::provider::custom_reasoning::process_memory().forget_provider(&id)?;
            }
            let selected=self.kernel.scoped_effective()?;
            let mut fields=json!({"models":models::sources(&selected),"workspace":self.kernel.workspace(&selected)});
            fields["transaction"] = if written.manifest.as_os_str().is_empty() {
                json!({"status":"no_changes"})
            } else {
                json!({"status":"completed","receipt":written.manifest})
            };
            if self.action!="deleteCustomProvider" {
                let record=custom::find(&written.effective["custom_providers"],&id)?;
                let mut provider=custom::views::provider(&selected,&record);
                if let Some(message)=sync_error {provider["sync_error"]=json!(message);}
                fields["provider"]=provider;
            }
            Ok(fields)
        }).await?
    }

    pub async fn complete(self, id: Value) -> Reply {
        match self.perform().await {
            Ok(fields) => Reply::new(
                Some(id),
                "custom-provider.updated",
                fields.as_object().cloned().unwrap_or_default(),
            ),
            Err(error) => Reply::error(id, error),
        }
    }
}
