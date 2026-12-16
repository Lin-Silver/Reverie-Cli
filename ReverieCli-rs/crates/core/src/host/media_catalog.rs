use super::*;
use crate::{
    config::ConfigStore, context_jobs::ContextControl, media_actions, media_generation::MediaClient,
};
use serde::Deserialize;

const REFRESH_ACTIONS: &[&str] = &["refreshImageModelSources", "refreshVideoModelSources"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StopPayload {
    project_root: String,
    operation_id: String,
}

pub struct PendingMediaRefresh {
    store: ConfigStore,
    config: Value,
    section: &'static str,
    operation_id: String,
    project_root: PathBuf,
    control: Arc<ContextControl>,
    jobs: Arc<Mutex<HashMap<String, Arc<ContextControl>>>>,
}

impl Drop for PendingMediaRefresh {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock()
            && jobs
                .get(&self.operation_id)
                .is_some_and(|control| Arc::ptr_eq(control, &self.control))
        {
            jobs.remove(&self.operation_id);
        }
    }
}

impl KernelHost {
    pub fn begin_media_refresh(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<PendingMediaRefresh> {
        if !REFRESH_ACTIONS.contains(&action) {
            return Err("Unknown media catalogue refresh action.".into());
        }
        if self.context_cancel.is_cancelled() {
            return Err("Kernel is shutting down.".into());
        }
        let operation_id = match payload.get("operationId") {
            Some(value) => value
                .as_str()
                .filter(|value| !value.is_empty() && value.len() <= 200)
                .ok_or("Invalid media directory operation identity.")?
                .to_string(),
            None => Uuid::new_v4().to_string(),
        };
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            kernel.configure_project(root)?;
        }
        let config =
            kernel.session_config(payload["sessionId"].as_str(), models::SelectionUse::State)?;
        let project_root = kernel.project_root.clone();
        let control = Arc::new(ContextControl::new(
            action,
            project_root.clone(),
            self.context_cancel.child_token(),
        ));
        {
            let mut jobs = lock(&self.context_jobs)?;
            if jobs.contains_key(&operation_id) {
                return Err("An operation already uses this identity.".into());
            }
            jobs.insert(operation_id.clone(), control.clone());
        }
        Ok(PendingMediaRefresh {
            store: ConfigStore::at(kernel.config.path.clone()),
            config,
            section: media_actions::section(action),
            operation_id,
            project_root,
            control,
            jobs: self.context_jobs.clone(),
        })
    }

    pub(super) fn stop_media_refresh(&self, payload: &Value) -> Result<(&'static str, Value)> {
        let payload: StopPayload = serde_json::from_value(payload.clone())?;
        let root = crate::config::canonical_project(std::path::Path::new(&payload.project_root))?;
        let jobs = lock(&self.context_jobs)?;
        let control = jobs
            .get(&payload.operation_id)
            .ok_or("Media directory operation is no longer active.")?;
        if !control.is_owned_action(&root, REFRESH_ACTIONS) {
            return Err("Media directory operation belongs to another project or action.".into());
        }
        control.cancel.cancel();
        Ok((
            "media.control",
            json!({"operation_id":payload.operation_id,"state":"stopping"}),
        ))
    }
}

impl PendingMediaRefresh {
    async fn fetch(&mut self) -> Result<()> {
        let selected = media_actions::configuration(&self.config, self.section);
        let connection = MediaClient::catalog_connection(&selected)?;
        let client = MediaClient::new()?;
        let models = client.list_models(&selected, &self.control.cancel).await?;
        let catalogue = json!({"schema":"reverie.media-model-catalog.v1","connection_key":connection,
            "models":models,"fetched_at":chrono::Utc::now().to_rfc3339()});
        self.store
            .update_if_cancellable(&|| self.control.cancel.is_cancelled(), |root| {
                let current =
                    media_actions::configuration(&Value::Object(root.clone()), self.section);
                let key = MediaClient::catalog_connection(&current)
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
                if key != connection {
                    return Err(std::io::Error::other(
                        "Media connection changed during catalogue refresh.",
                    ));
                }
                let section = root
                    .entry(self.section)
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or_else(|| {
                        std::io::Error::other("Media configuration must be an object.")
                    })?;
                section.insert("model_catalog".into(), catalogue.clone());
                Ok(true)
            })?;
        if self.config[self.section].is_null() {
            self.config[self.section] = json!({});
        }
        self.config[self.section]["model_catalog"] = catalogue;
        Ok(())
    }

    pub async fn complete(mut self, id: Value) -> Reply {
        let error = self.fetch().await.err().map(|error| error.to_string());
        let field = if self.section == "text_to_video" {
            "videoModels"
        } else {
            "imageModels"
        };
        let mut fields = json!({field:media_actions::sources(&self.config,self.section),
            "operation_id":self.operation_id,"project_root":self.project_root,
            "cancelled":error.is_some() && self.control.cancel.is_cancelled()});
        if let Some(error) = error {
            fields["catalog_error"] = json!(error);
        }
        Reply::new(
            Some(id),
            if self.section == "text_to_video" {
                "video-models"
            } else {
                "image-models"
            },
            fields.as_object().cloned().unwrap(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, tempfile::TempDir, KernelHost) {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        crate::config::atomic_json(&kernel.config.path, &json!({"mode":"reverie","auto_index":false,"text_to_image":{"enabled":true,"api_format":"openai","base_url":"http://127.0.0.1:9","default_model":"image"}})).unwrap();
        (project, app, KernelHost::new(kernel))
    }

    #[test]
    fn media_refresh_uses_one_existing_registry_identity_and_releases_it_on_drop() {
        let (project, _app, host) = fixture();
        let payload = json!({"projectRoot":project.path(),"operationId":"directory"});
        let pending = host
            .begin_media_refresh("refreshImageModelSources", &payload)
            .unwrap();
        assert!(
            host.begin_media_refresh("refreshVideoModelSources", &payload)
                .is_err()
        );
        assert_eq!(lock(&host.context_jobs).unwrap().len(), 1);
        drop(pending);
        assert!(lock(&host.context_jobs).unwrap().is_empty());
        drop(
            host.begin_media_refresh("refreshVideoModelSources", &payload)
                .unwrap(),
        );
        assert!(lock(&host.context_jobs).unwrap().is_empty());
    }

    #[test]
    fn media_stop_rejects_foreign_project_non_media_action_and_untrusted_fields() {
        let (project, _app, host) = fixture();
        let foreign = tempfile::tempdir().unwrap();
        let pending = host
            .begin_media_refresh("refreshImageModelSources", &json!({"operationId":"image"}))
            .unwrap();
        for payload in [
            json!({"operationId":"image"}),
            json!({"operationId":"image","projectRoot":foreign.path()}),
            json!({"operationId":"image","projectRoot":project.path(),"force":true}),
        ] {
            assert!(host.stop_media_refresh(&payload).is_err());
            assert!(!pending.control.cancel.is_cancelled());
        }
        let root = crate::config::canonical_project(project.path()).unwrap();
        let other = Arc::new(ContextControl::new(
            "getMemoryManagement",
            root,
            host.context_cancel.child_token(),
        ));
        lock(&host.context_jobs)
            .unwrap()
            .insert("other".into(), other.clone());
        assert!(
            host.stop_media_refresh(&json!({"operationId":"other","projectRoot":project.path()}))
                .is_err()
        );
        assert!(!other.cancel.is_cancelled());
    }

    #[tokio::test]
    async fn cancelled_media_pending_settles_original_envelope_without_publishing_cache() {
        let (project, _app, host) = fixture();
        let config = lock(&host.kernel).unwrap().config.path.clone();
        let before = std::fs::read(&config).unwrap();
        let pending = host
            .begin_media_refresh(
                "refreshImageModelSources",
                &json!({"operationId":"cancelled"}),
            )
            .unwrap();
        let stopped = host
            .stop_media_refresh(&json!({"operationId":"cancelled","projectRoot":project.path()}))
            .unwrap();
        assert_eq!(stopped.0, "media.control");
        assert!(!host.context_cancel.is_cancelled());
        let reply = pending.complete(json!("original")).await;
        assert_eq!(reply.kind, "image-models");
        assert_eq!(reply.fields["operation_id"], "cancelled");
        assert_eq!(reply.fields["cancelled"], true);
        assert!(reply.fields["catalog_error"].as_str().is_some());
        assert!(lock(&host.context_jobs).unwrap().is_empty());
        assert_eq!(std::fs::read(config).unwrap(), before);
        assert!(
            host.stop_media_refresh(
                &json!({"operationId":"cancelled","projectRoot":project.path()})
            )
            .is_err()
        );
    }
}
