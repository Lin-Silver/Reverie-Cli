use super::{EventSink, KernelHost, aio, lock, recovery};
use crate::{Kernel, Result, context_jobs::ContextControl, models};
use reverie_protocol::Reply;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RollbackPayload {
    session_id: Option<String>,
    checkpoint_id: String,
    expected_revision: i64,
    #[serde(default)]
    confirmed: bool,
    operation_id: Option<String>,
    project_root: Option<String>,
    assistant_id: Option<String>,
}

struct Registration {
    id: String,
    control: Arc<ContextControl>,
    jobs: Arc<Mutex<HashMap<String, Arc<ContextControl>>>>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock()
            && jobs
                .get(&self.id)
                .is_some_and(|value| Arc::ptr_eq(value, &self.control))
        {
            jobs.remove(&self.id);
        }
    }
}

struct PendingRollback {
    registration: Registration,
    kernel: Arc<Mutex<Kernel>>,
    root: PathBuf,
    database: PathBuf,
    assistant: bool,
    session: String,
    payload: RollbackPayload,
}

fn writable(config: &Value) -> Result<bool> {
    match config["security"]["permission_level"]
        .as_str()
        .unwrap_or("full_control")
    {
        "read_only" => Ok(false),
        "workspace_write" | "developer" | "full_control" => Ok(true),
        _ => Err("Invalid configured permission level.".into()),
    }
}

impl KernelHost {
    fn prepare_rollback(&self, payload: &Value) -> Result<PendingRollback> {
        let input: RollbackPayload = serde_json::from_value(payload.clone())?;
        if input.checkpoint_id.is_empty() || input.expected_revision < 1 {
            return Err(
                "Recovery requires a session, checkpoint and observed positive revision.".into(),
            );
        }
        if self.context_cancel.is_cancelled() {
            return Err("Kernel is shutting down.".into());
        }
        let id = input
            .operation_id
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        if id.is_empty() || id.len() > 200 {
            return Err("Invalid recovery operation identity.".into());
        }
        let active = lock(&self.active)?;
        let mut kernel = lock(&self.kernel)?;
        let scope = json!({"assistantId":input.assistant_id});
        kernel.configure_assistant(&scope)?;
        if let Some(root) = &input.project_root {
            kernel.configure_project(root)?;
        }
        let session = match input
            .session_id
            .clone()
            .or_else(|| kernel.view_session.clone())
        {
            Some(id) => id,
            None => kernel
                .session_store()?
                .selected()?
                .ok_or("Select a conversation before checkpoint recovery.")?,
        };
        if session.is_empty() {
            return Err("Recovery session identity is empty.".into());
        }
        let root = kernel.project_root.clone();
        if active.values().any(|run| {
            run.session_id == session
                && run.project_root == root
                && run.assistant == kernel.assistant_mode
        }) {
            return Err(
                "Stop and settle active conversation work before checkpoint recovery.".into(),
            );
        }
        let database = kernel.session_store()?.database_path.clone();
        let control = Arc::new(ContextControl::new(
            "rollbackCheckpoint",
            root.clone(),
            self.context_cancel.child_token(),
        ));
        let mut jobs = lock(&self.context_jobs)?;
        if jobs.contains_key(&id) {
            return Err("An operation already uses this identity.".into());
        }
        jobs.insert(id.clone(), control.clone());
        Ok(PendingRollback {
            registration: Registration {
                id,
                control,
                jobs: self.context_jobs.clone(),
            },
            kernel: self.kernel.clone(),
            root,
            database,
            assistant: kernel.assistant_mode,
            session,
            payload: input,
        })
    }

    pub(super) async fn rollback_checkpoint(
        &self,
        id: Value,
        payload: &Value,
        sink: EventSink,
    ) -> Reply {
        let pending = match self.prepare_rollback(payload) {
            Ok(value) => value,
            Err(error) => return Reply::error(id, error),
        };
        match tokio::task::spawn_blocking(move || pending.execute(&sink)).await {
            Ok(Ok(value)) => Reply::new(
                Some(id),
                "rollback.result",
                value.as_object().cloned().unwrap_or_default(),
            ),
            Ok(Err(error)) => Reply::error(id, error),
            Err(_) => Reply::error(
                id,
                "Checkpoint recovery worker interrupted; inspect recovery state before retrying.",
            ),
        }
    }
}

impl PendingRollback {
    fn execute(self, sink: &EventSink) -> Result<Value> {
        let mut kernel = lock(&self.kernel)?;
        if kernel.project_root != self.root
            || kernel.assistant_mode != self.assistant
            || kernel.session_store()?.database_path != self.database
        {
            return Err("Recovery scope changed before execution.".into());
        }
        let defaults = kernel.scoped_effective()?;
        let page = kernel.session_store()?.page(&self.session, None, 1)?;
        let config = page
            .metadata
            .get("runtime_config")
            .map(|snapshot| {
                models::resolve_selection(&defaults, snapshot, models::SelectionUse::State)
            })
            .transpose()?
            .unwrap_or_else(|| defaults.clone());
        let task = if self.assistant {
            aio::task_authority(kernel.session_store()?, &self.session, &page.metadata)?
        } else {
            None
        };
        let allowed = writable(&defaults)?
            && writable(&config)?
            && !task
                .as_ref()
                .is_some_and(|task| task["runType"] == "review");
        let app = kernel.app_root.clone();
        let mut sessions = kernel.session_store()?.reopen_existing()?;
        drop(kernel);
        let registration = &self.registration;
        sink(
            json!({"type":"recovery.progress","operation_id":registration.id,"session_id":self.session,"phase":"preflight"}),
        );
        let result = recovery::rollback(
            &app,
            &mut sessions,
            recovery::RollbackRequest {
                session_id: &self.session,
                checkpoint_id: &self.payload.checkpoint_id,
                expected_revision: Some(self.payload.expected_revision),
                confirmed: self.payload.confirmed,
                writable: allowed,
                cancel: &registration.control.cancel,
            },
        )?;
        let snapshot = crate::recovery_actions::observe(&app, &sessions, Some(&self.session));
        Ok(json!({"result":result,"recovery":snapshot,"operation_id":registration.id}))
    }
}
