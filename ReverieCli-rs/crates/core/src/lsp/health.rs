use super::*;

impl LspRuntime {
    /// Probe only explicitly approved candidates; active project registrations are untouched.
    pub async fn probe_approved(
        &self,
        project: &Path,
        configurations: &[ServerConfig],
        notify: Notify,
        cancel: &CancellationToken,
    ) -> Result<Value> {
        if self.closed.load(Ordering::Acquire) || cancel.is_cancelled() {
            return Err("Language-service health probe is closed or cancelled.".into());
        }
        if configurations.is_empty() {
            return Err("Language-service health probe requires a candidate.".into());
        }
        let project = crate::config::canonical_project(project)?;
        let mut prepared = Vec::new();
        let mut identities = BTreeSet::new();
        for config in configurations {
            if !config.enabled || !config.trusted || config.extension_to_language.is_empty() {
                return Err(
                    "Language-service health candidate must be approved and configured.".into(),
                );
            }
            if !identities.insert(config.id()) {
                return Err("Duplicate language-service health candidate.".into());
            }
            let executable = config
                .executable(&project)?
                .ok_or("Language-server executable was not found.")?;
            config.working_directory(&project)?;
            prepared.push((config, executable, config.fingerprint()?));
        }
        let mut servers = Vec::new();
        for (config, executable, fingerprint) in prepared {
            if self.closed.load(Ordering::Acquire) || cancel.is_cancelled() {
                return Err("Language-service health probe is closed or cancelled.".into());
            }
            let mut connection = tokio::select! {
                biased;
                _ = self.health_cancel.cancelled() => return Err("Language-service health probe stopped with its runtime.".into()),
                result = Connection::start(config, &executable, &project, notify.clone(), cancel) => result?,
            };
            let pid = connection.pid();
            let sync = connection.sync_kind;
            connection.close(config.shutdown_timeout_ms, config).await;
            if self.closed.load(Ordering::Acquire) || cancel.is_cancelled() {
                return Err(
                    "Language-service health probe was cancelled; candidate has been closed."
                        .into(),
                );
            }
            servers.push(
                json!({"server_id":config.id(),"source_version":config.source_version,
                "configuration_sha256":fingerprint,"healthy":true,"closed":true,"probe_pid":pid,
                "position_encoding":"utf-16","document_sync":sync}),
            );
        }
        Ok(
            json!({"source":"lsp","project_root":project,"healthy":true,"servers":servers,
            "active_registry_changed":false,"business_queries_executed":false}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn candidate(root: &Path, behavior: &str) -> Result<ServerConfig> {
        let node = std::env::var("REVERIE_LSP_HEALTH_NODE").unwrap_or_else(|_| "node".into());
        let script = root.join("health-fixture.mjs");
        fs::write(&script, include_str!("health-fixture.mjs"))?;
        let mut config = ServerConfig::parse(
            "health",
            "plugin/fixture",
            &json!({
                "command":node,"args":[script,behavior],"extensionToLanguage":{".rs":"rust"},
                "env":{"LSP_HEALTH_AUDIT":root.join("audit.jsonl")},"startup_timeout_ms":300,
                "shutdown_timeout_ms":100,"request_timeout_ms":300
            }),
        )?;
        config.enabled = true;
        config.trusted = true;
        config.source_version = "fixture-content-sha".into();
        Ok(config)
    }

    #[tokio::test]
    async fn probe_initializes_then_closes_without_queries_or_registry_changes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let runtime = LspRuntime::new();
        let config = candidate(root.path(), "healthy")?;
        let notify: Notify = Arc::new(|_| {});
        runtime
            .configure(root.path(), vec![config.clone()], notify.clone())
            .await?;
        let before = runtime.status(root.path())?;
        let result = runtime
            .probe_approved(root.path(), &[config], notify, &CancellationToken::new())
            .await?;
        assert_eq!(result["healthy"], true);
        assert_eq!(runtime.status(root.path())?, before);
        let audit = fs::read_to_string(root.path().join("audit.jsonl"))?;
        let methods = audit
            .lines()
            .map(|line| {
                serde_json::from_str::<Value>(line).unwrap()["method"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(methods, ["initialize", "initialized", "shutdown", "exit"]);
        runtime.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn full_preflight_and_initial_cancellation_prevent_any_probe_process() -> Result<()> {
        let root = tempfile::tempdir()?;
        let runtime = LspRuntime::new();
        let config = candidate(root.path(), "healthy")?;
        let mut invalid = config.clone();
        invalid.name = "invalid".into();
        invalid.trusted = false;
        assert!(
            runtime
                .probe_approved(
                    root.path(),
                    &[config.clone(), invalid],
                    Arc::new(|_| {}),
                    &CancellationToken::new()
                )
                .await
                .is_err()
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(
            runtime
                .probe_approved(root.path(), &[config], Arc::new(|_| {}), &cancel)
                .await
                .is_err()
        );
        assert!(!root.path().join("audit.jsonl").exists());
        Ok(())
    }

    #[tokio::test]
    async fn invalid_handshake_is_a_failure_and_the_fixture_process_exits() -> Result<()> {
        let root = tempfile::tempdir()?;
        let config = candidate(root.path(), "invalid")?;
        let result = LspRuntime::new()
            .probe_approved(
                root.path(),
                &[config],
                Arc::new(|_| {}),
                &CancellationToken::new(),
            )
            .await;
        assert!(result.is_err());
        assert!(fs::read_to_string(root.path().join("audit.jsonl"))?.contains("shutdown"));
        Ok(())
    }

    #[tokio::test]
    async fn runtime_shutdown_cancels_a_pending_probe_handshake() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut config = candidate(root.path(), "hang")?;
        config.startup_timeout_ms = 30_000;
        let runtime = Arc::new(LspRuntime::new());
        let pending_runtime = runtime.clone();
        let project = root.path().to_owned();
        let pending = tokio::spawn(async move {
            pending_runtime
                .probe_approved(
                    &project,
                    &[config],
                    Arc::new(|_| {}),
                    &CancellationToken::new(),
                )
                .await
        });
        let audit = root.path().join("audit.jsonl");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !audit.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await?;
        runtime.close().await;
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), pending).await??;
        let error = result.unwrap_err();
        assert!(error.to_string().contains("runtime"));
        Ok(())
    }
}
