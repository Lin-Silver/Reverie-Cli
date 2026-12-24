//! Standalone legacy RC calls use only the selected ordinary session. Neither method
//! names nor caller-provided flags may select an interpreter, project, or grant.
use super::{EventSink, KernelHost, PendingRun, Run, RunControl, lock};
use crate::{
    Result, config,
    plugins::{
        PluginLease, PluginStore,
        runtime::{PluginRuntime, RuntimeCallResult},
    },
    provider::ToolCall,
};
use reverie_protocol::Reply;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    #[serde(alias = "name")]
    tool_name: String,
    #[serde(default)]
    arguments: Map<String, Value>,
    project_root: Option<PathBuf>,
    session_id: Option<String>,
}

pub struct PendingPluginCall {
    pending: PendingRun,
    name: String,
    arguments: Value,
}

fn owner_for(leases: &[Arc<PluginLease>], tool: &str) -> Result<(Arc<PluginLease>, String)> {
    // A non-injective normalized id, a prefix collision, or multiple runtimes in
    // one package must never cause us to probe several programs to find a tool.
    let mut found = None;
    for lease in leases
        .iter()
        .filter(|lease| PluginRuntime::names_tool(lease, tool))
    {
        for component in lease
            .metadata()
            .components
            .iter()
            .filter(|c| c.kind == "runtime")
        {
            if found.is_some() {
                return Err("Runtime plugin tool identity is ambiguous.".into());
            }
            found = Some((lease.clone(), component.name.clone()));
        }
    }
    found.ok_or_else(|| "Not an enabled, trusted runtime plugin tool.".into())
}

impl KernelHost {
    pub fn begin_plugin_call(&self, payload: &Value) -> Result<PendingPluginCall> {
        let request: Request = serde_json::from_value(payload.clone())?;
        let name = request.tool_name.trim();
        if !name.starts_with("rc_")
            || name.len() > 256
            || name.len() <= 3
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err("Expected an exposed runtime plugin tool name.".into());
        }
        let arguments = Value::Object(request.arguments);
        if serde_json::to_vec(&arguments)?.len() > 65_536 {
            return Err("Runtime command arguments exceed the bounded JSON limit.".into());
        }
        let mut active = lock(&self.active)?;
        let (project, session) = {
            let mut kernel = lock(&self.kernel)?;
            if kernel.assistant_mode {
                return Err("Runtime plugins require an ordinary project session.".into());
            }
            let project = kernel.project_root.clone();
            if let Some(ref requested) = request.project_root
                && config::canonical_project(requested)? != project
            {
                return Err("Runtime plugin project selection does not match.".into());
            }
            let session = kernel
                .session_store()?
                .selected()?
                .ok_or("Select a project session first.")?;
            if request.session_id.as_ref().is_some_and(|id| id != &session) {
                return Err("Runtime plugin session selection does not match.".into());
            }
            let configuration = kernel.effective_config(Some(&session))?;
            if configuration["security"]["permission_level"] != "full_control" {
                return Err(
                    "A standalone runtime process requires full_control permission.".into(),
                );
            }
            (project, session)
        };
        if active.values().any(|control| {
            !control.assistant && control.project_root == project && control.session_id == session
        }) {
            return Err("A run is already active for this conversation.".into());
        }
        // Only the host may construct this request. Do not store the arguments, start
        // a model turn, accept a foreign execution root, or apply caller configuration.
        let run = self.prepare_kind(
            &json!({"projectRoot":project,"sessionId":session,"source":"runtime-plugin","noIndex":true,"toolName":name}),
            Uuid::new_v4().simple().to_string(), None, true, None,
        )?;
        let control = RunControl::for_run(&run);
        active.insert(run.id.clone(), control.clone());
        Ok(PendingPluginCall {
            pending: PendingRun { run, control },
            name: name.into(),
            arguments,
        })
    }

    fn verify_plugin_session(&self, run: &Run) -> Result<()> {
        let mut kernel = lock(&self.kernel)?;
        if kernel.assistant_mode
            || kernel.project_root != run.root
            || run.execution_root != run.root
            || kernel.session_store()?.selected()?.as_deref() != Some(run.session.as_str())
        {
            return Err("Runtime plugin owner changed before execution.".into());
        }
        let config = kernel.effective_config(Some(&run.session))?;
        if config["mode"] != run.config["mode"]
            || config["security"] != run.config["security"]
            || config["security"]["permission_level"] != "full_control"
        {
            return Err("Runtime plugin session policy changed before execution.".into());
        }
        Ok(())
    }

    async fn verify_plugin_owner(
        &self,
        run: &Run,
        control: &RunControl,
        name: &str,
        owner: &Arc<PluginLease>,
    ) -> Result<()> {
        let (app, project, cancelled, tool, expected) = (
            run.app.clone(),
            run.root.clone(),
            control.cancel.clone(),
            name.to_owned(),
            owner.clone(),
        );
        tokio::task::spawn_blocking(move || -> Result<()> {
            let store = PluginStore::new(&app)?;
            let leases = store.leases(&project, &|| cancelled.is_cancelled())?;
            let (current, _) = owner_for(&leases, &tool)?;
            if current.id != expected.id
                || current.root != expected.root
                || current.sha256() != expected.sha256()
                || current.approval_profile_sha256() != expected.approval_profile_sha256()
            {
                return Err("The enabled runtime plugin changed while awaiting approval.".into());
            }
            store.verify_component_lease(&project, &expected, &|| cancelled.is_cancelled())
        })
        .await??;
        self.verify_plugin_session(run)?;
        if control.cancel.is_cancelled() {
            return Err("Runtime plugin call cancelled before execution.".into());
        }
        Ok(())
    }

    pub async fn complete_plugin_call(
        &self,
        id: Value,
        pending: PendingPluginCall,
        sink: EventSink,
    ) -> Reply {
        let PendingPluginCall {
            pending: PendingRun { run, control },
            name,
            arguments,
        } = pending;
        let emit = |mut event: Value| {
            event["project_root"] = json!(run.root);
            event["session_id"] = json!(run.session);
            event["run_id"] = json!(run.id);
            sink(event);
        };
        emit(json!({"type":"run.started","source":"runtime-plugin","tool_name":name}));
        let mut invoked = false;
        let result: Result<RuntimeCallResult> = async {
            self.verify_plugin_session(&run)?;
            let (owner, component) = owner_for(&run.plugins, &name)?;
            let mode = run.config["mode"]
                .as_str()
                .ok_or("Missing runtime plugin mode.")?;
            run.pause_at_tool_boundary(&control, &emit).await?;
            let probe = ToolCall {
                id: Uuid::new_v4().simple().to_string(),
                name: name.clone(),
                arguments: "{}".into(),
            };
            let review =
                self.plugin_approval(&run, &control, &probe, &json!({}), &owner, "register")?;
            self.approve_tool(&run, &control, &probe, &json!({}), review, &emit)
                .await?;
            self.verify_plugin_owner(&run, &control, &name, &owner)
                .await?;
            let runtime =
                PluginRuntime::probe_approved(owner.clone(), &component, &control.cancel).await?;
            let command = runtime.exposed_tool(&name, &arguments, mode)?;
            let call = ToolCall {
                id: Uuid::new_v4().simple().to_string(),
                name: name.clone(),
                arguments: serde_json::to_string(&arguments)?,
            };
            let review =
                self.plugin_approval(&run, &control, &call, &arguments, &owner, "invoke")?;
            self.approve_tool(&run, &control, &call, &arguments, review, &emit)
                .await?;
            self.verify_plugin_owner(&run, &control, &name, &owner)
                .await?;
            invoked = true;
            runtime
                .call_approved(command, &arguments, mode, &control.cancel)
                .await
        }
        .await;
        let cancelled = control.cancel.is_cancelled();
        let mut response = match result {
            Ok(result) => json!({"success":result.success && !cancelled,"output":result.output,
                "error":result.error,"data":result.data}),
            Err(error) => json!({"success":false,"output":"","error":error.to_string(),
                "data":{"delivery":if invoked {"unknown"} else {"not_started"}}}),
        };
        let success = response["success"] == true;
        let (status, state) = if cancelled {
            ("cancelled", "cancelled")
        } else if success {
            ("success", "completed")
        } else {
            ("error", "failed")
        };
        response["tool_name"] = json!(name);
        response["status"] = json!(status);
        let saved = lock(&run.store).and_then(|mut store| {
            store.finish_run(&run.session,&run.id,state,
            &json!({"source":"runtime-plugin","tool_name":name,"status":status,"success":success}))
        });
        let removed = lock(&self.active).map(|mut active| {
            active.remove(&run.id);
        });
        emit(json!({"type":"run.finished","state":state,"source":"runtime-plugin"}));
        if saved.and(removed).is_err() {
            return Reply::error(
                id,
                "Runtime plugin receipt could not be committed; do not replay this call.",
            );
        }
        Reply::new(
            Some(id),
            "plugin.tool.result",
            response.as_object().cloned().unwrap_or_default(),
        )
    }
}
