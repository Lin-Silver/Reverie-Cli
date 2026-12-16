use super::{EventSink, KernelHost, Result, Run, RunControl, lock};
use crate::lsp::{self, Authorizations, ServerConfig};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct Project {
    root: PathBuf,
    execution_root: PathBuf,
    data: PathBuf,
    app: PathBuf,
}

fn configurations(root: &Path) -> Result<Vec<ServerConfig>> {
    let mut configurations = lsp::load_manual(root)?;
    configurations.extend(lsp::builtin_definitions());
    Ok(configurations)
}

impl KernelHost {
    async fn sync_language(
        &self,
        project: Project,
        sink: EventSink,
        cancel: CancellationToken,
    ) -> Result<Value> {
        let current = project.clone();
        let verification_cancel = cancel.clone();
        let prepared = tokio::task::spawn_blocking(move || -> Result<_> {
            if cancel.is_cancelled() {
                return Err("LSP operation cancelled before discovery.".into());
            }
            let authorization = Authorizations::open_for_execution_with_cancel(
                &current.data,
                &current.root,
                &current.execution_root,
                &|| cancel.is_cancelled(),
            )?;
            let mut reviews = Vec::new();
            let mut effective = Vec::new();
            for config in configurations(&current.root)? {
                reviews.push(authorization.inspect(&config)?);
                effective.push(authorization.apply(config)?);
            }
            let leases = crate::plugins::PluginStore::new(&current.app)?
                .leases(&current.root, &|| cancel.is_cancelled())?;
            effective.extend(super::extensions::plugin_lsp(&leases)?);
            Ok((reviews, effective))
        })
        .await??;
        let root = project.execution_root.clone();
        let original_root = project.root.clone();
        let owner = original_root.clone();
        let execution = root.clone();
        let notify: lsp::Notify = Arc::new(move |mut event| {
            event["type"] = json!("lsp.notification");
            event["project_root"] = json!(owner);
            event["execution_root"] = json!(execution);
            event["automatic"] = json!(true);
            sink(event);
        });
        let verify: lsp::Verify = Arc::new(move |effective| {
            if let Some(id) = effective.origin.strip_prefix("plugin/") {
                let owner = effective
                    .owner
                    .as_ref()
                    .cloned()
                    .and_then(|owner| owner.downcast::<crate::plugins::PluginLease>().ok())
                    .ok_or("Plugin language service has no trusted version lease.")?;
                let leases = crate::plugins::PluginStore::new(&project.app)?
                    .leases(&project.root, &|| false)?;
                if !leases
                    .iter()
                    .any(|lease| lease.id == id && lease.sha256() == owner.sha256())
                {
                    return Err("Plugin language service is no longer trusted or enabled at this fixed version.".into());
                }
                return Ok(());
            }
            let authorization = Authorizations::open_for_execution_with_cancel(
                &project.data,
                &project.root,
                &project.execution_root,
                &|| verification_cancel.is_cancelled(),
            )?;
            let current = configurations(&project.root)?
                .into_iter()
                .find(|config| config.id() == effective.id())
                .ok_or("Language-server configuration was removed; refresh before use.")?;
            let current = authorization.apply(current)?;
            if current.fingerprint()? != effective.fingerprint()? {
                return Err(
                    "Language-server configuration or authorization changed; refresh before use."
                        .into(),
                );
            }
            authorization.verify_effective(effective)
        });
        let runtime = self
            .lsp
            .configure_verified(&root, prepared.1, notify, verify)
            .await?;
        Ok(
            json!({"project_root":original_root,"execution_root":root,"servers":prepared.0,"runtime":runtime}),
        )
    }

    pub(super) async fn language_action(
        &self,
        action: &str,
        payload: &Value,
        sink: EventSink,
    ) -> Result<(&'static str, Value)> {
        if payload["assistantId"] == "aio" {
            return Err("Project LSP management requires an ordinary project owner.".into());
        }
        if payload.get("executionRoot").is_some() {
            return Err("LSP scope uses a saved session and task identity, not an executionRoot supplied by the request.".into());
        }
        let project = {
            let mut kernel = lock(&self.kernel)?;
            if let Some(root) = payload["projectRoot"].as_str() {
                kernel.configure_project(root)?;
            }
            if kernel.assistant_mode {
                return Err("Project LSP management is unavailable in assistant scope.".into());
            }
            let execution_root = if let Some(run) = payload.get("runId") {
                let run = run
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or("LSP runId must be a nonempty task identity.")?;
                let session = payload["sessionId"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or("LSP task scope requires its sessionId.")?;
                let root = kernel
                    .session_store()?
                    .recorded_session_execution_root(session, run)?
                    .ok_or("LSP task does not belong to this live project session.")?;
                let canonical = crate::config::canonical_project(&root)?;
                if canonical != root {
                    return Err(
                        "The task execution root changed; review its owner before using LSP."
                            .into(),
                    );
                }
                canonical
            } else {
                if let Some(session) = payload.get("sessionId") {
                    kernel.session_store()?.page(
                        session.as_str().ok_or("LSP sessionId must be a string.")?,
                        None,
                        1,
                    )?;
                }
                kernel.project_root.clone()
            };
            Project {
                root: kernel.project_root.clone(),
                execution_root,
                data: kernel.project_data_dir.clone(),
                app: kernel.app_root.clone(),
            }
        };
        let cancel = self.context_cancel.child_token();
        if action != "getLspStatus" {
            let request: reverie_protocol::LspControlRequest =
                serde_json::from_value(payload.clone())?;
            let identity = request.identity_sha256;
            let server = request.server_id;
            let revision = request.authorization_revision;
            if revision > 9_007_199_254_740_991 {
                return Err("LSP authorizationRevision exceeds the safe integer range.".into());
            }
            let value = match action {
                "setLspTrust" => request.trusted.ok_or("trusted boolean is required.")?,
                "setLspEnabled" => request.enabled.ok_or("enabled boolean is required.")?,
                _ => return Err("Unknown LSP management action.".into()),
            };
            let current = project.clone();
            let action = action.to_owned();
            let cancelled = cancel.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                let config = configurations(&current.root)?
                    .into_iter()
                    .find(|config| config.id() == server)
                    .ok_or("Language-server identity is missing or belongs to a plugin.")?;
                let authorization = Authorizations::open_for_execution_with_cancel(
                    &current.data,
                    &current.root,
                    &current.execution_root,
                    &|| cancelled.is_cancelled(),
                )?;
                if action == "setLspTrust" {
                    authorization.set_trust(&config, &identity, revision, value, &|| {
                        cancelled.is_cancelled()
                    })?;
                } else {
                    authorization.set_enabled(&config, &identity, revision, value, &|| {
                        cancelled.is_cancelled()
                    })?;
                }
                Ok(())
            })
            .await??;
        }
        Ok((
            "lsp.status",
            self.sync_language(project, sink, cancel).await?,
        ))
    }

    pub(super) async fn query_language(
        &self,
        run: &Run,
        control: &RunControl,
        args: &Value,
    ) -> Result<Value> {
        super::retrieval::lsp_request(args)?;
        if run.assistant {
            return Err("LSP queries require a project-bound task.".into());
        }
        let sink = lock(&run.language_sink)?
            .clone()
            .unwrap_or_else(|| Arc::new(|_| {}));
        self.sync_language(
            Project {
                root: run.root.clone(),
                execution_root: run.execution_root.clone(),
                data: run.data.clone(),
                app: run.app.clone(),
            },
            sink,
            control.cancel.clone(),
        )
        .await?;
        super::retrieval::query_lsp(&self.lsp, &run.execution_root, args, &control.cancel).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reverie_protocol::Request;

    #[tokio::test]
    async fn management_scope_uses_the_saved_task_root_and_rejects_forged_roots_or_owners()
    -> Result<()> {
        let project = tempfile::tempdir()?;
        let app = tempfile::tempdir()?;
        let execution = tempfile::tempdir()?;
        std::fs::create_dir(project.path().join(".reverie"))?;
        std::fs::write(
            project.path().join(".reverie/lsp.json"),
            serde_json::to_vec(&json!({
                "fixture":{"command":std::env::current_exe()?,"extensions":[".rs"],"language_id":"rust"}
            }))?,
        )?;
        let host = KernelHost::new(crate::Kernel::with_app_root(
            project.path().into(),
            app.path().into(),
        )?);
        let (session, other) = {
            let mut kernel = lock(&host.kernel)?;
            let session = kernel.create_session(None, None, None)?;
            let other = kernel.create_session(None, None, None)?;
            let root = crate::config::canonical_project(execution.path())?;
            kernel.session_store()?.register_run(
                &session.id,
                "trusted-lsp-task",
                &session.metadata["runtime_config"],
                session.revision,
                root.to_str().unwrap(),
                &json!({"source":"test-native-task"}),
            )?;
            (session.id, other.id)
        };
        let base = host
            .language_action("getLspStatus", &json!({}), Arc::new(|_| {}))
            .await?
            .1;
        let reviewed = base["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["server_id"] == "manual:fixture")
            .unwrap();
        host.language_action("setLspTrust",&json!({"serverId":"manual:fixture","identitySha256":reviewed["identity_sha256"],"authorizationRevision":reviewed["authorization_revision"],"trusted":true}),Arc::new(|_|{})).await?;
        let scoped = host
            .language_action(
                "getLspStatus",
                &json!({"sessionId":session,"runId":"trusted-lsp-task"}),
                Arc::new(|_| {}),
            )
            .await?
            .1;
        let scoped_review = scoped["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["server_id"] == "manual:fixture")
            .unwrap();
        assert_eq!(
            scoped["execution_root"],
            json!(crate::config::canonical_project(execution.path())?)
        );
        assert_ne!(
            reviewed["identity_sha256"],
            scoped_review["identity_sha256"]
        );
        assert_eq!(scoped_review["trusted"], false);
        assert!(
            host.language_action(
                "getLspStatus",
                &json!({"executionRoot":execution.path()}),
                Arc::new(|_| {})
            )
            .await
            .is_err()
        );
        assert!(
            host.language_action(
                "getLspStatus",
                &json!({"sessionId":other,"runId":"trusted-lsp-task"}),
                Arc::new(|_| {})
            )
            .await
            .is_err()
        );
        assert!(
            host.language_action(
                "getLspStatus",
                &json!({"sessionId":session,"runId":"missing-task"}),
                Arc::new(|_| {})
            )
            .await
            .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn public_lsp_grants_require_current_review_and_never_start_a_server() -> Result<()> {
        let project = tempfile::tempdir()?;
        let app = tempfile::tempdir()?;
        std::fs::create_dir(project.path().join(".reverie"))?;
        std::fs::write(
            project.path().join(".reverie/lsp.json"),
            serde_json::to_vec(&json!({
                "fixture":{"command":std::env::current_exe()?,"extensions":[".rs"],"language_id":"rust","trusted":true,"enabled":true}
            }))?,
        )?;
        let host = KernelHost::new(crate::Kernel::with_app_root(
            project.path().into(),
            app.path().into(),
        )?);
        let status = host
            .language_action("getLspStatus", &json!({}), Arc::new(|_| {}))
            .await?
            .1;
        let reviewed = status["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|server| server["server_id"] == "manual:fixture")
            .unwrap();
        assert_eq!(reviewed["trusted"], false);
        assert_eq!(reviewed["enabled"], false);
        let mut grant = json!({"serverId":"manual:fixture","identitySha256":reviewed["identity_sha256"],
            "authorizationRevision":reviewed["authorization_revision"],"trusted":true});
        let reply = host
            .dispatch(
                Request {
                    id: json!("lsp-string-id"),
                    action: "setLspTrust".into(),
                    payload: grant.clone(),
                },
                Arc::new(|_| {}),
            )
            .await;
        assert_eq!(reply.id, Some(json!("lsp-string-id")));
        assert_eq!(reply.kind, "lsp.status");
        assert!(
            host.language_action("setLspTrust", &grant, Arc::new(|_| {}))
                .await
                .is_err()
        );
        let status = host
            .language_action("getLspStatus", &json!({}), Arc::new(|_| {}))
            .await?
            .1;
        let reviewed = status["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|server| server["server_id"] == "manual:fixture")
            .unwrap();
        assert_eq!(reviewed["trusted"], true);
        assert_eq!(reviewed["enabled"], false);
        grant["authorizationRevision"] = reviewed["authorization_revision"].clone();
        grant["enabled"] = json!(true);
        host.language_action("setLspEnabled", &grant, Arc::new(|_| {}))
            .await?;
        assert!(
            host.lsp.status(project.path())?["servers"]
                .as_array()
                .unwrap()
                .iter()
                .all(|server| server["pid"].is_null())
        );
        std::fs::write(project.path().join(".reverie/lsp.json"), b"{}")?;
        let status = host
            .language_action("getLspStatus", &json!({}), Arc::new(|_| {}))
            .await?
            .1;
        assert!(
            !status["runtime"]["servers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|server| server["id"] == "manual:fixture")
        );
        assert!(
            host.language_action("setLspEnabled", &grant, Arc::new(|_| {}))
                .await
                .is_err()
        );
        assert!(
            host.language_action(
                "getLspStatus",
                &json!({"assistantId":"aio"}),
                Arc::new(|_| {})
            )
            .await
            .is_err()
        );
        host.close_extensions().await;
        Ok(())
    }
}
