use super::{KernelHost, lock, plugin_agents};
use crate::{Result, models, modes, subagents};
use serde_json::{Value, json};
use std::collections::BTreeMap;

impl KernelHost {
    pub(super) fn subagent_query(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        let mut kernel = lock(&self.kernel)?;
        kernel.configure_assistant(payload)?;
        if let Some(root) = payload["projectRoot"].as_str() {
            kernel.configure_project(root)?;
        }
        let defaults = kernel.scoped_effective()?;
        let configuration = if let Some(session) = payload["sessionId"].as_str() {
            let page = kernel.session_store()?.page(session, None, 1)?;
            match page.metadata.get("runtime_config") {
                Some(snapshot) => {
                    models::resolve_selection(&defaults, snapshot, models::SelectionUse::State)?
                }
                None => defaults,
            }
        } else {
            defaults
        };
        let mode = configuration["mode"].as_str().unwrap_or("reverie");
        let assistant = kernel.assistant_mode.then_some("aio");
        let data = if assistant.is_some() {
            modes::aio::data_directory(&kernel.app_root)
        } else {
            kernel.project_data_dir.clone()
        };
        let store = subagents::SubagentStore::for_scope(&kernel.project_root, &data, assistant)?;
        let project = kernel.project_root.canonicalize()?;
        let data = data.canonicalize()?;
        let managers = lock(&self.child_managers)?
            .values()
            .filter(|entry| {
                entry.owner.project_root == project
                    && entry.owner.data_root == data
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
                let leases = crate::plugins::PluginStore::new(&kernel.app_root)?
                    .leases(&kernel.project_root, &|| false)?;
                let definitions = plugin_agents::CapturedAgents::capture(
                    &kernel.app_root,
                    &project,
                    &data,
                    assistant.is_some(),
                    &configuration,
                    &leases,
                )?;
                let roster = definitions.roster(&configuration)?;
                let mut runs = store
                    .recent_logs()?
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
                let log = log
                    .or(store.run_log(id)?)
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
