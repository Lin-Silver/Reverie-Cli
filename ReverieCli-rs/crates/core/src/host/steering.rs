//! Ordinary chat steering. Lock order is run commit gate -> inbox -> store.
use super::{KernelHost, Result, Run, RunControl, lock};
use crate::session::SessionStore;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

pub(super) struct Inbox {
    id: String,
    control: Arc<RunControl>,
    store: Arc<Mutex<SessionStore>>,
    accepting: Mutex<bool>,
}

impl Inbox {
    pub(super) fn new(run: &Run, control: Arc<RunControl>) -> Self {
        Self {
            id: run.id.clone(),
            control,
            store: run.store.clone(),
            accepting: Mutex::new(true),
        }
    }

    fn enqueue(&self, text: &str) -> Result<String> {
        let _commit = lock(&self.control.commit_gate)?;
        let accepting = lock(&self.accepting)?;
        if !*accepting || self.control.cancel.is_cancelled() {
            return Err("The selected prompt no longer accepts guidance.".into());
        }
        lock(&self.store)?.enqueue_steering(&self.control.session_id, &self.id, text)
    }

    pub(super) fn consume(&self) -> Result<Vec<(String, Value)>> {
        let _commit = lock(&self.control.commit_gate)?;
        let accepting = lock(&self.accepting)?;
        if !*accepting || self.control.cancel.is_cancelled() {
            return Ok(Vec::new());
        }
        let mut store = lock(&self.store)?;
        if store
            .pending_steering(&self.control.session_id, &self.id)?
            .is_empty()
        {
            return Ok(Vec::new());
        }
        store.consume_steering(&self.control.session_id, &self.id)
    }

    pub(super) fn finish_round(&self, has_capacity: bool) -> Result<bool> {
        let _commit = lock(&self.control.commit_gate)?;
        let mut accepting = lock(&self.accepting)?;
        if has_capacity
            && *accepting
            && !self.control.cancel.is_cancelled()
            && !lock(&self.store)?
                .pending_steering(&self.control.session_id, &self.id)?
                .is_empty()
        {
            return Ok(true);
        }
        *accepting = false;
        Ok(false)
    }

    pub(super) fn close(&self) -> Result<()> {
        let _commit = lock(&self.control.commit_gate)?;
        *lock(&self.accepting)? = false;
        Ok(())
    }
}

impl KernelHost {
    pub(super) fn steer(&self, payload: &Value) -> Result<(&'static str, Value)> {
        if !payload["assistantId"].is_null() {
            return Err("Guidance is currently supported only for ordinary chat.".into());
        }
        if payload
            .get("attachments")
            .is_some_and(|value| !value.is_null() && !value.as_array().is_some_and(Vec::is_empty))
        {
            return Err(
                "Attachments cannot be sent as running guidance; your draft was not accepted."
                    .into(),
            );
        }
        let session = crate::string(payload, "sessionId")?;
        let text = crate::string(payload, "prompt")?;
        let root =
            crate::config::canonical_project(Path::new(crate::string(payload, "projectRoot")?))?;
        let id = payload["runId"].as_str();
        if !payload["runId"].is_null() && id.is_none() {
            return Err("Invalid guidance run identity.".into());
        }
        let inbox = {
            lock(&self.steering)?
                .values()
                .find(|candidate| {
                    candidate.control.session_id == session
                        && candidate.control.project_root == root
                        && id.is_none_or(|id| id == candidate.id)
                })
                .cloned()
        }
        .ok_or("No active ordinary prompt matches this workspace and conversation.")?;
        let message_id = inbox.enqueue(text)?;
        Ok((
            "run.control",
            json!({
                "state":"waiting", "run_id":inbox.id, "message_id":message_id,
                "session_id":inbox.control.session_id, "project_root":inbox.control.project_root
            }),
        ))
    }
}
