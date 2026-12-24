use super::{KernelHost, lock, plugin_agents};
use crate::{Result, config, models, modes, project_storage, session::SessionStore, subagents};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

struct QueryScope {
    app: PathBuf,
    project: PathBuf,
    data: Option<PathBuf>,
    assistant: Option<&'static str>,
    configuration: Value,
}

fn optional_identity<'a>(payload: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) if !id.is_empty() => Ok(Some(id)),
        _ => Err(format!("Subagent {key} must be a nonempty string.").into()),
    }
}

impl KernelHost {
    fn subagent_scope(&self, payload: &Value) -> Result<QueryScope> {
        // Leave the special assistant workflow's existing scope behavior unchanged.
        if payload["assistantId"] == "aio" {
            let mut kernel = lock(&self.kernel)?;
            kernel.configure_assistant(payload)?;
            if let Some(root) = payload["projectRoot"].as_str() {
                kernel.configure_project(root)?;
            }
            return Ok(QueryScope {
                app: kernel.app_root.clone(),
                project: kernel.project_root.clone(),
                data: Some(modes::aio::data_directory(&kernel.app_root)),
                assistant: Some("aio"),
                configuration: kernel
                    .session_config(payload["sessionId"].as_str(), models::SelectionUse::State)?,
            });
        }
        if payload.get("assistantId").is_some_and(|id| !id.is_null()) {
            return Err("Unknown assistant scope.".into());
        }
        let root = optional_identity(payload, "projectRoot")?;
        let session = optional_identity(payload, "sessionId")?;
        let (active_project, active_data, app) = {
            let kernel = lock(&self.kernel)?;
            (
                kernel.project_root.clone(),
                kernel.project_data_dir.clone(),
                kernel.app_root.clone(),
            )
        };
        let project = match root {
            Some(root) => config::canonical_project(Path::new(root))?,
            None => active_project.clone(),
        };
        let data = if project == active_project {
            Some(active_data)
        } else {
            project_storage::find_owned_data(&app.join(".reverie/projects"), &project)?
        };
        let store = match data.as_deref().map(|data| data.join("config.json")) {
            Some(path)
                if path.is_file()
                    && config::ConfigStore::at(path.clone()).load()?["use_workspace_config"]
                        == true =>
            {
                config::ConfigStore::at(path)
            }
            _ => config::ConfigStore::new(&app),
        };
        let defaults = store.effective_with_custom(&app.join(".reverie/profiles"))?;
        let configuration = if let Some(session) = session {
            let data = data
                .as_deref()
                .ok_or("Subagent session does not belong to this project.")?;
            let sessions =
                SessionStore::open_read_only_scope(data, config::workspace_metadata(&project))?
                    .ok_or("Subagent session does not belong to this project.")?;
            match sessions.scoped_runtime_snapshot(session)? {
                Some(snapshot) => {
                    models::resolve_selection(&defaults, &snapshot, models::SelectionUse::State)?
                }
                None => defaults,
            }
        } else {
            defaults
        };
        Ok(QueryScope {
            app,
            project,
            data,
            assistant: None,
            configuration,
        })
    }

    pub(super) fn subagent_query(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        let QueryScope {
            app,
            project,
            data,
            assistant,
            configuration,
        } = self.subagent_scope(payload)?;
        let mode = configuration["mode"].as_str().unwrap_or("reverie");
        let store = data
            .as_deref()
            .map(|data| subagents::SubagentStore::for_scope(&project, data, assistant))
            .transpose()?;
        let project = project.canonicalize()?;
        let data = data.as_deref().map(Path::canonicalize).transpose()?;

        let managers = lock(&self.child_managers)?
            .values()
            .filter(|entry| {
                entry.owner.project_root == project
                    && Some(&entry.owner.data_root) == data.as_ref()
                    && entry.owner.assistant_id.as_deref() == assistant
            })
            .filter_map(|entry| {
                entry
                    .manager
                    .upgrade()
                    .map(|manager| (entry.owner.clone(), manager))
            })
            .collect::<Vec<_>>();
        match action {
            "getSubagents" => {
                let leases = crate::plugins::PluginStore::new(&app)?.leases(&project, &|| false)?;
                let roster = plugin_agents::CapturedAgents::inspection_roster(
                    &app,
                    &project,
                    &configuration,
                    &leases,
                )?;
                let logs = store
                    .as_ref()
                    .map(subagents::SubagentStore::recent_logs)
                    .transpose()?
                    .unwrap_or_default();
                let mut runs = logs
                    .into_iter()
                    .map(|log| {
                        (
                            log["run"]["run_id"].as_str().unwrap_or_default().to_owned(),
                            log["run"].clone(),
                        )
                    })
                    .collect::<BTreeMap<_, _>>();
                for (owner, manager) in &managers {
                    for log in manager.live_logs()? {
                        let id = log["run"]["run_id"]
                            .as_str()
                            .ok_or("Subagent run identity is missing.")?;
                        if log["owner"] == serde_json::to_value(owner)? {
                            runs.insert(id.to_owned(), log["run"].clone());
                        }
                    }
                }
                let mut runs = runs.into_values().collect::<Vec<_>>();
                runs.sort_by(|a, b| b["started_at"].as_str().cmp(&a["started_at"].as_str()));
                runs.truncate(100);
                Ok((
                    "subagents",
                    json!({"subagents":{"available":roster.enabled&&subagents::mode_available(mode),
                    "agents":roster.specs(),"runs":runs}}),
                ))
            }
            "getSubagentRunLog" => {
                let id = payload["runId"].as_str().unwrap_or_default().trim();
                if id.is_empty() {
                    return Err("runId is required.".into());
                }
                let mut log = None;
                for (owner, manager) in &managers {
                    if let Some(current) = manager
                        .live_logs()?
                        .into_iter()
                        .find(|log| log["run"]["run_id"] == id)
                        && current["owner"] == serde_json::to_value(owner)?
                    {
                        log = Some(current);
                        break;
                    }
                }
                let persisted = store
                    .as_ref()
                    .map(|store| store.run_log(id))
                    .transpose()?
                    .flatten();
                let log = log
                    .or(persisted)
                    .ok_or_else(|| format!("Subagent run not found: {id}"))?;
                Ok((
                    "subagent.log",
                    json!({"run_id":id,"log":plugin_agents::public_log(log)}),
                ))
            }
            _ => Err("Unknown Subagent inspection action.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_subagent_reads_do_not_claim_a_project_or_select_an_owner() -> Result<()> {
        let app = tempfile::tempdir()?;
        let project = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let mut kernel = crate::Kernel::with_app_root(project.path().into(), app.path().into())?;
        let active = kernel.project_root.clone();
        let data = kernel.project_data_dir.clone();
        kernel.view_session = Some("unchanged-selection".into());
        let host = KernelHost::new(kernel);
        let projects = app.path().join(".reverie/projects");
        let parent_entries = || -> Result<Vec<_>> {
            let mut entries = std::fs::read_dir(&projects)?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<std::io::Result<Vec<_>>>()?;
            entries.sort_unstable();
            Ok(entries)
        };
        let before = parent_entries()?;
        let (kind, payload) =
            host.subagent_query("getSubagents", &json!({"projectRoot":other.path()}))?;
        assert_eq!(kind, "subagents");
        assert_eq!(payload["subagents"]["runs"], json!([]));
        for (action, payload) in [
            (
                "getSubagentRunLog",
                json!({"projectRoot":other.path(),"runId":"unknown"}),
            ),
            (
                "getSubagents",
                json!({"projectRoot":other.path(),"sessionId":"missing"}),
            ),
            ("getSubagents", json!({"projectRoot":["invalid"]})),
            ("getSubagents", json!({"sessionId":false})),
        ] {
            assert!(
                host.subagent_query(action, &payload).is_err(),
                "{action}: {payload}"
            );
        }
        assert_eq!(parent_entries()?, before);
        let kernel = lock(&host.kernel)?;
        assert_eq!(kernel.project_root, active);
        assert_eq!(kernel.project_data_dir, data);
        assert_eq!(kernel.view_session.as_deref(), Some("unchanged-selection"));
        assert!(kernel.sessions.is_none());
        Ok(())
    }
}
