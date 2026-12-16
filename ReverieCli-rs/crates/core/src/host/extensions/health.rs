use super::*;
use crate::plugins::updates::{HealthFuture, UpdateHealth};

pub(super) type ApprovedLspHealth = Arc<
    dyn Fn(PathBuf, Vec<crate::lsp::ServerConfig>, CancellationToken) -> HealthFuture + Send + Sync,
>;

/// The existing language-service manager supplies its controlled initialize/shutdown probe.
pub(super) fn update_health(
    app: PathBuf,
    project: PathBuf,
    mcp: Arc<mcp::McpRuntime>,
    language_health: ApprovedLspHealth,
    mode: String,
    notify: EventSink,
    compare_runtime: bool,
) -> UpdateHealth {
    Arc::new(move |owner, cancel| {
        let app = app.clone();
        let project = project.clone();
        let mcp = mcp.clone();
        let language_health = language_health.clone();
        let mode = mode.clone();
        let notify = notify.clone();
        Box::pin(async move {
            for component in &owner.metadata().components {
                if cancel.is_cancelled() {
                    return Err("Extension component health validation cancelled.".into());
                }
                if matches!(component.kind.as_str(), "skill" | "command" | "agent") {
                    let text = owner.text(&component.path)?;
                    let (_, body) = crate::skills::frontmatter(&text)?;
                    if body.trim().is_empty() {
                        return Err("Extension component has no usable body.".into());
                    }
                }
                if component.kind == "runtime" {
                    // RC is registration only. It never grants a business command, Hook,
                    // dynamic connection target, interpreter or dependency installation.
                    let previous = if compare_runtime {
                        let target = project.clone();
                        let stopped = cancel.clone();
                        let store = PluginStore::new(&app)?;
                        let active = tokio::task::spawn_blocking(move || {
                        store.leases(&target, &|| stopped.is_cancelled())
                    })
                    .await??
                    .into_iter()
                    .find(|active| active.id == owner.id)
                    .ok_or(
                        "The active extension approval changed before runtime health validation.",
                    )?;
                        Some(
                            crate::plugins::runtime::PluginRuntime::probe_approved(
                                active,
                                &component.name,
                                &cancel,
                            )
                            .await?,
                        )
                    } else {
                        None
                    };
                    let runtime = crate::plugins::runtime::PluginRuntime::probe_approved(
                        owner.clone(),
                        &component.name,
                        &cancel,
                    )
                    .await?;
                    if let Some(previous) = previous
                        && previous.registration_profile_sha256()?
                            != runtime.registration_profile_sha256()?
                    {
                        return Err(crate::plugins::updates::HealthReviewRequired.into());
                    }
                }
            }
            let leases = [owner];
            let language_servers = plugin_lsp(&leases)?;
            if !language_servers.is_empty() {
                language_health(project.clone(), language_servers, cancel.clone()).await?;
            }
            let plugin_config = plugin_mcp(&leases)?;
            let servers = mcp::effective_servers(&json!({}), &plugin_config, &mode)?;
            if !servers.is_empty() {
                let notify = KernelHost::mcp_notify(&project, notify);
                mcp.probe_approved(&servers, &project, notify, &cancel)
                    .await?;
            }
            Ok(())
        })
    })
}

impl KernelHost {
    pub(super) fn extension_update_health(
        &self,
        app: PathBuf,
        project: PathBuf,
        mode: String,
        sink: EventSink,
    ) -> UpdateHealth {
        self.extension_component_health(app, project, mode, sink, true)
    }

    pub(super) fn extension_component_health(
        &self,
        app: PathBuf,
        project: PathBuf,
        mode: String,
        sink: EventSink,
        compare_runtime: bool,
    ) -> UpdateHealth {
        let language = self.lsp.clone();
        let events = sink.clone();
        let language_health: ApprovedLspHealth = Arc::new(move |root, configurations, cancel| {
            let language = language.clone();
            let events = events.clone();
            Box::pin(async move {
                let notify: crate::lsp::Notify = Arc::new(move |event| events(event));
                language
                    .probe_approved(&root, &configurations, notify, &cancel)
                    .await?;
                Ok(())
            })
        });
        update_health(
            app,
            project,
            self.mcp.clone(),
            language_health,
            mode,
            sink,
            compare_runtime,
        )
    }
}
