use super::{Run, component_policy, plugin_commands};
use crate::{
    Result, models,
    plugins::{
        PluginLease, PluginStore,
        components::{self, AgentPlan},
    },
    subagents::{self, AgentDefinitions, SubagentDefinition, SubagentOwner},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct CapturedAgent {
    pub plan: AgentPlan,
    pub definition: SubagentDefinition,
    app: PathBuf,
    project: PathBuf,
}

impl CapturedAgent {
    pub fn verify(&self, cancelled: &impl Fn() -> bool) -> Result<()> {
        PluginStore::new(&self.app)?.verify_component_lease(
            &self.project,
            &self.plan.definition.owner,
            cancelled,
        )
    }

    pub fn authorize(
        &self,
        run: &Run,
        name: &str,
        args: &Value,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        self.verify(cancelled)?;
        component_policy::authorize(&self.plan.tools, name, args, &run.execution_root)
    }

    pub fn verify_child(
        &self,
        request: &subagents::ChildRequest,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        if request.owner.project_root != self.project
            || serde_json::to_value(&request.spec)? != serde_json::to_value(&self.definition.spec)?
            || request.definition_source != self.definition.source
        {
            return Err(
                "The plugin child differs from its captured native agent definition.".into(),
            );
        }
        self.verify(cancelled)
    }
}

pub(super) struct CapturedAgents {
    project: PathBuf,
    data: PathBuf,
    assistant: bool,
    agents: BTreeMap<String, Arc<CapturedAgent>>,
}

impl CapturedAgents {
    pub fn capture(
        app: &Path,
        project: &Path,
        data: &Path,
        assistant: bool,
        config: &Value,
        leases: &[Arc<PluginLease>],
    ) -> Result<Self> {
        let project = project.canonicalize()?;
        let data = data.canonicalize()?;
        let agents = Self::capture_definitions(app, &project, config, leases)?;
        Ok(Self {
            project,
            data,
            assistant,
            agents,
        })
    }

    fn capture_definitions(
        app: &Path,
        project: &Path,
        config: &Value,
        leases: &[Arc<PluginLease>],
    ) -> Result<BTreeMap<String, Arc<CapturedAgent>>> {
        let mode = config["mode"].as_str().unwrap_or("reverie");
        let mut agents = BTreeMap::new();
        if !subagents::mode_available(mode) {
            return Ok(agents);
        }
        let scope = plugin_commands::scope(mode, config, false);
        for definition in components::agent_definitions(leases, mode)? {
            let plan = components::resolve_agent(
                std::slice::from_ref(&definition.owner),
                &definition.qualified_name,
                &scope,
            )?
            .ok_or("The captured plugin agent is unavailable in its original scope.")?;
            if let Some(diagnostic) = plan
                .definition
                .diagnostics
                .iter()
                .find(|diagnostic| diagnostic.code.starts_with("requires_host_"))
            {
                return Err(format!(
                    "This plugin agent requires an unconnected Host capability: {}",
                    diagnostic.message
                )
                .into());
            }
            if plan.requested_model.is_some() {
                return Err("This plugin agent model hint has no authorized canonical source/provider/profile resolver; select inherit or a supported Host reference. No fallback was selected.".into());
            }
            let reference = models::capture(config)["model_ref"].clone();
            let snapshot = super::child_runtime::child_snapshot(config, &reference)?;
            let selected = models::resolve(config, &snapshot)?;
            if models::active_for_execution(&selected)?.is_none() {
                return Err("The plugin agent model reference is not executable.".into());
            }
            let definition =
                components::subagent_definition(&plan, &snapshot["model_ref"], "reverie")?;
            let id = definition.spec.id.clone();
            let captured = Arc::new(CapturedAgent {
                plan,
                definition,
                app: app.canonicalize()?,
                project: project.to_path_buf(),
            });
            captured.verify(&|| false)?;
            if agents.insert(id, captured).is_some() {
                return Err(
                    "Plugin agent portable identity conflicts with another definition.".into(),
                );
            }
        }
        Ok(agents)
    }

    pub(super) fn inspection_roster(
        app: &Path,
        project: &Path,
        config: &Value,
        leases: &[Arc<PluginLease>],
    ) -> Result<subagents::Roster> {
        let agents = Self::capture_definitions(app, project, config, leases)?;
        Self::merge_roster(config, &agents)
    }

    pub fn get(&self, id: &str) -> Option<Arc<CapturedAgent>> {
        self.agents.get(id).cloned()
    }

    pub fn roster(&self, config: &Value) -> Result<subagents::Roster> {
        Self::merge_roster(config, &self.agents)
    }

    fn merge_roster(
        config: &Value,
        agents: &BTreeMap<String, Arc<CapturedAgent>>,
    ) -> Result<subagents::Roster> {
        let mut roster = subagents::Roster::from_config(config)?;
        roster.add_captured_definitions(
            agents
                .values()
                .map(|agent| agent.definition.clone())
                .collect(),
        )?;
        Ok(roster)
    }
}

impl AgentDefinitions for CapturedAgents {
    fn definitions(&self, owner: &SubagentOwner) -> Result<Vec<SubagentDefinition>> {
        if owner.project_root != self.project
            || owner.data_root != self.data
            || owner.assistant_id.as_deref() != self.assistant.then_some("aio")
        {
            return Err("Plugin agent definitions belong to another native owner scope.".into());
        }
        self.agents
            .values()
            .map(|agent| {
                agent.verify(&|| false)?;
                Ok(agent.definition.clone())
            })
            .collect()
    }
}

pub(super) fn public_log(mut log: Value) -> Value {
    if log["definition_source"]["kind"] == "plugin" {
        let source = &log["definition_source"];
        log["definition_source"] = json!({"kind":"plugin","identity":source["identity"],
            "qualified_name":source["qualified_name"],"body":source["body"]});
    }
    log
}
