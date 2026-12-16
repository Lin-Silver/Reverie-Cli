use super::*;

impl PluginStore {
    /// Controlled registration only. Re-submit the returned revision at atomic commit.
    pub(crate) fn transition_health_lease(
        &self,
        action: &str,
        payload: &Value,
        project: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<(u64, Arc<PluginLease>)>> {
        let activation = if action == "activatePlugin" {
            Some(serde_json::from_value::<ActivatePluginRequest>(
                payload.clone(),
            )?)
        } else {
            None
        };
        let control = if matches!(action, "setPluginEnabled" | "rollbackPlugin") {
            Some(serde_json::from_value::<PluginControlRequest>(
                payload.clone(),
            )?)
        } else {
            None
        };
        if activation.is_none()
            && !control
                .as_ref()
                .is_some_and(|request| action == "rollbackPlugin" || request.enabled == Some(true))
        {
            return Ok(None);
        }
        let registry = self.read()?;
        let (id, expected) = if let Some(request) = &activation {
            (&request.plugin_id, request.expected_revision)
        } else {
            let request = control.as_ref().unwrap();
            (&request.plugin_id, request.expected_revision)
        };
        if expected.is_some_and(|expected| expected != registry.revision) {
            return Err(
                "Extension state changed; reload before component health validation.".into(),
            );
        }
        let installed = registry.plugins.get(id).ok_or("Extension was not found.")?;
        if installed.trusted_profile.is_none() {
            return Ok(None);
        }
        let enabling = action == "setPluginEnabled";
        let enabled = registry
            .projects
            .get(&project_key(project)?)
            .and_then(|entries| entries.get(id))
            .copied()
            .unwrap_or(installed.enabled);
        if !enabling && !enabled {
            return Ok(None);
        }
        let hash = if let Some(request) = &activation {
            &request.candidate_sha256
        } else if action == "rollbackPlugin" {
            installed
                .previous
                .as_ref()
                .ok_or("No previous extension version is available.")?
        } else {
            installed
                .current
                .as_ref()
                .ok_or("Activate a verified version before enabling it.")?
        };
        let directory = package::managed_directory(&self.root, "leases")?;
        let lease = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(format!("{id}-{hash}.lock")))?;
        lease
            .try_lock_shared()
            .map_err(|_| "Extension version is being removed.")?;
        let version = self.verify(id, hash, installed, cancelled)?;
        let profile = activation
            .as_ref()
            .and_then(|request| request.approved_profile_sha256.as_deref())
            .or_else(|| {
                control
                    .as_ref()
                    .and_then(|request| request.approval_profile_sha256.as_deref())
            });
        if installed.trusted_profile.as_deref() != Some(&version.profile)
            && (enabling || profile != Some(&version.profile))
        {
            if action == "rollbackPlugin" {
                return Err("Approve the previous execution profile before rollback.".into());
            }
            return Err(
                "Approve this exact extension execution profile before health validation.".into(),
            );
        }
        if let Some(request) = &activation
            && version.verification == "candidate_approval_required"
            && request.approved_sha256.as_deref() != Some(version.snapshot.sha256.as_str())
        {
            return Err(
                "Approve this exact candidate SHA-256 before component health validation.".into(),
            );
        }
        Ok(Some((
            registry.revision,
            Arc::new(PluginLease {
                id: id.clone(),
                root: self.version_root(id, hash)?.join("package"),
                application_root: self.app.clone(),
                version,
                hooks_enabled: false,
                _lease: lease,
            }),
        )))
    }
}
