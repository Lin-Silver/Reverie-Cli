use super::*;
use crate::{
    config::ConfigStore,
    memory::{MemoryCorrectionRequest, MemoryDeletionRequest, MemoryManagementActor},
};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Correction {
    project_root: String,
    operation_id: String,
    memory_id: String,
    expected_native_revision: u64,
    content: String,
    #[serde(default)]
    tags: Vec<String>,
    confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Deletion {
    project_root: String,
    operation_id: String,
    memory_id: String,
    expected_native_revision: u64,
    #[serde(default)]
    hard: bool,
    confirmed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Preview {
    project_root: String,
    operation_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Import {
    project_root: String,
    operation_id: String,
    source_digest: String,
    confirmed: bool,
}

enum Input {
    Correct(Correction),
    Delete(Deletion),
    Preview(Preview),
    Import(Import),
}

impl Input {
    fn parse(action: &str, payload: &Value) -> Result<Self> {
        Ok(match action {
            "correctMemory" => Self::Correct(serde_json::from_value(payload.clone())?),
            "deleteMemory" => Self::Delete(serde_json::from_value(payload.clone())?),
            "previewLegacyMemoryImport" => Self::Preview(serde_json::from_value(payload.clone())?),
            "importLegacyMemory" => Self::Import(serde_json::from_value(payload.clone())?),
            _ => return Err("Unknown Memory management operation.".into()),
        })
    }

    fn scope(&self) -> (&str, &str) {
        match self {
            Self::Correct(input) => (&input.project_root, &input.operation_id),
            Self::Delete(input) => (&input.project_root, &input.operation_id),
            Self::Preview(input) => (&input.project_root, &input.operation_id),
            Self::Import(input) => (&input.project_root, &input.operation_id),
        }
    }

    fn writes(&self) -> bool {
        !matches!(self, Self::Preview(_))
    }

    fn validate(&self) -> Result<()> {
        let (root, id) = self.scope();
        if root.is_empty() || id.is_empty() || id.len() > 200 {
            return Err(
                "Memory management requires a project and valid operation identity.".into(),
            );
        }
        let confirmed = match self {
            Self::Correct(input) => {
                if input.memory_id.is_empty() || input.content.trim().is_empty() {
                    return Err("Memory identity and correction content are required.".into());
                }
                input.confirmed
            }
            Self::Delete(input) => {
                if input.memory_id.is_empty() {
                    return Err("Memory identity is required.".into());
                }
                input.confirmed
            }
            Self::Import(input) => {
                if input.source_digest.len() != 64
                    || !input
                        .source_digest
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err("A reviewed legacy source digest is required.".into());
                }
                input.confirmed
            }
            Self::Preview(_) => true,
        };
        if !confirmed {
            return Err("Explicit user confirmation is required for Memory changes.".into());
        }
        Ok(())
    }
}

fn require_writable(app: &Path, configuration: &Path) -> Result<()> {
    for config in [
        ConfigStore::new(app),
        ConfigStore::at(configuration.to_path_buf()),
    ] {
        let value = config.effective_with_custom(&app.join(".reverie/profiles"))?;
        let security = value.get("security");
        if security.is_some_and(|security| !security.is_object()) {
            return Err("Invalid configured security settings.".into());
        }
        let level = match security.and_then(|security| security.get("permission_level")) {
            None => "full_control",
            Some(Value::String(level)) => level,
            Some(_) => return Err("Invalid configured permission level.".into()),
        };
        match level {
            "read_only" => return Err("Memory management is read-only in this scope.".into()),
            "workspace_write" | "developer" | "full_control" => {}
            _ => return Err("Invalid configured permission level.".into()),
        }
    }
    Ok(())
}

impl KernelHost {
    pub(in crate::host) async fn memory_management_change(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<Value> {
        let input = Input::parse(action, payload)?;
        input.validate()?;
        if self.context_cancel.is_cancelled() {
            return Err("Kernel is shutting down.".into());
        }
        let (requested_root, id) = input.scope();
        let id = id.to_owned();
        let (root, data, app, configuration) = {
            let mut kernel = lock(&self.kernel)?;
            kernel.configure_assistant(&json!({}))?;
            kernel.configure_project(requested_root)?;
            (
                kernel.project_root.clone(),
                kernel.project_data_dir.clone(),
                kernel.app_root.clone(),
                kernel.config.path.clone(),
            )
        };
        if input.writes() {
            require_writable(&app, &configuration)?;
        }
        let control = Arc::new(ContextControl::new(
            action,
            root.clone(),
            self.context_cancel.child_token(),
        ));
        {
            let mut jobs = lock(&self.context_jobs)?;
            if jobs.contains_key(&id) {
                return Err("An operation already uses this identity.".into());
            }
            jobs.insert(id.clone(), control.clone());
        }
        let registration = Registration {
            id,
            control,
            jobs: self.context_jobs.clone(),
        };
        tokio::task::spawn_blocking(move || {
            execute(input, registration, root, data, app, configuration)
        })
        .await?
    }
}

fn execute(
    input: Input,
    registration: Registration,
    root: PathBuf,
    data: PathBuf,
    app: PathBuf,
    configuration: PathBuf,
) -> Result<Value> {
    let cancelled = || registration.control.cancel.is_cancelled();
    let store = MemoryStore::open_existing_with_cancel(&data, &root, &cancelled)?;
    if input.writes() {
        require_writable(&app, &configuration)?;
    }
    let operation_id = &registration.id;
    match input {
        Input::Preview(_) => {
            let available = store.is_some();
            let plan = match store {
                Some(store) => store.legacy_import_dry_run(&cancelled)?,
                None => MemoryStore::legacy_import_dry_run_without_native_store(
                    &data, &root, &cancelled,
                )?,
            };
            // Compatibility describes the source; write permission is advisory and separate.
            // Mutations still re-check the live settings even after a positive preview.
            let write_allowed = require_writable(&app, &configuration).is_ok();
            if cancelled() {
                return Err("Memory import preview cancelled.".into());
            }
            let mut memory = json!({
                "project_root":root,
                "native_available":available,
                "plan":plan,
                "write_allowed":write_allowed,
            });
            if !write_allowed {
                memory["write_denial"] = json!("permission_or_settings");
            }
            Ok(json!({"operation_id":operation_id,"memory":memory}))
        }
        Input::Correct(input) => {
            let store = store.ok_or(
                "Import legacy memory explicitly or create native memory before correction.",
            )?;
            let actor = MemoryManagementActor::from_trusted_host("user", "sdk.memory-management")?;
            let result = store.correct_managed(
                &MemoryCorrectionRequest {
                    memory_id: input.memory_id,
                    content: input.content,
                    tags: input.tags,
                    expected_native_revision: input.expected_native_revision,
                },
                &actor,
                &cancelled,
            )?;
            Ok(
                json!({"operation_id":operation_id,"memory":{"project_root":root,"native_revision":result.native_revision,"changed":result.value.is_some(),"item":result.value}}),
            )
        }
        Input::Delete(input) => {
            let store = store.ok_or(
                "Import legacy memory explicitly or create native memory before deletion.",
            )?;
            let actor = MemoryManagementActor::from_trusted_host("user", "sdk.memory-management")?;
            let result = store.delete_managed(
                &MemoryDeletionRequest {
                    memory_id: input.memory_id,
                    hard: input.hard,
                    expected_native_revision: input.expected_native_revision,
                },
                &actor,
                &cancelled,
            )?;
            Ok(
                json!({"operation_id":operation_id,"memory":{"project_root":root,"native_revision":result.native_revision,"deleted":result.value,"hard":input.hard}}),
            )
        }
        Input::Import(input) => {
            let plan = match &store {
                Some(store) => store.legacy_import_dry_run(&cancelled)?,
                None => MemoryStore::legacy_import_dry_run_without_native_store(
                    &data, &root, &cancelled,
                )?,
            };
            if !plan.can_import || plan.diagnostic.source_digest != input.source_digest {
                return Err("Legacy import plan is blocked or changed; review a fresh ownership diagnostic and dry-run.".into());
            }
            let extension = if plan.diagnostic.schema_version == Some(2) {
                "sqlite3"
            } else {
                "json"
            };
            require_writable(&app, &configuration)?;
            let store = match store {
                Some(store) => store,
                None => MemoryStore::open_with_cancel(&data, &root, &cancelled)?,
            };
            require_writable(&app, &configuration)?;
            let backup =
                data.join("memory")
                    .join(format!("legacy-import-{}.{}", Uuid::new_v4(), extension));
            let receipt = store.import_legacy(&input.source_digest, &backup, &cancelled)?;
            Ok(
                json!({"operation_id":operation_id,"memory":{"project_root":root,"native_revision":receipt["revision"],"receipt":receipt}}),
            )
        }
    }
}
