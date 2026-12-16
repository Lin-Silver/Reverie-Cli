//! General Subagent lifecycle. Models and tools execute only through the host callback.

use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

#[path = "subagents/config.rs"]
mod config;
#[path = "subagents/policy.rs"]
mod policy;
#[path = "subagents/runtime.rs"]
mod runtime;
#[path = "subagents/slots.rs"]
mod slots;
#[path = "subagents/store.rs"]
mod store;
#[path = "subagents/tool.rs"]
mod tool;
pub use config::{Roster, SubagentSpec, mode_available};
pub use policy::{Assignment, ChildPolicy, ParentContext};
pub use runtime::SubagentManager;
pub use slots::{ExecutionLease, ExecutionSlots};
pub use store::SubagentStore;
pub use tool::tool_definition;

pub type EventSink = Arc<dyn Fn(Value) + Send + Sync>;
pub type ChildFuture = Pin<Box<dyn Future<Output = Result<ChildResult>> + Send>>;

pub trait ChildRuntime: Send + Sync {
    fn execute(
        &self,
        request: ChildRequest,
        cancel: CancellationToken,
        sink: EventSink,
    ) -> ChildFuture;
}

pub trait AgentDefinitions: Send + Sync {
    fn definitions(&self, owner: &SubagentOwner) -> Result<Vec<SubagentDefinition>>;
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubagentDefinition {
    pub spec: SubagentSpec,
    pub source: Value,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SubagentOwner {
    pub project_root: PathBuf,
    pub data_root: PathBuf,
    pub assistant_id: Option<String>,
    pub parent_session: String,
    pub parent_run: String,
}

impl SubagentOwner {
    pub fn new(
        project_root: &Path,
        data_root: &Path,
        assistant_id: Option<&str>,
        parent_session: &str,
        parent_run: &str,
    ) -> Result<Self> {
        if assistant_id.is_some_and(|id| id != "aio")
            || parent_session.is_empty()
            || parent_run.is_empty()
        {
            return Err(
                "Subagent owner requires a real parent session/run and known assistant scope."
                    .into(),
            );
        }
        store::directory(project_root)?;
        store::directory(data_root)?;
        Ok(Self {
            project_root: project_root.canonicalize()?,
            data_root: data_root.canonicalize()?,
            assistant_id: assistant_id.map(str::to_owned),
            parent_session: parent_session.into(),
            parent_run: parent_run.into(),
        })
    }

    pub(crate) fn same_scope(&self, other: &Self) -> bool {
        self.project_root == other.project_root
            && self.data_root == other.data_root
            && self.assistant_id == other.assistant_id
    }
}

#[derive(Clone, Debug)]
pub struct ChildRequest {
    pub owner: SubagentOwner,
    pub spec: SubagentSpec,
    pub run_id: String,
    pub task_id: String,
    pub configuration: Value,
    pub assignment: Assignment,
    pub prompt: String,
    pub selected_context: Value,
    pub policy: ChildPolicy,
    pub definition_source: Value,
}

#[derive(Clone, Debug, Default)]
pub struct ChildResult {
    pub summary: String,
    pub model: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubagentRun {
    pub run_id: String,
    pub subagent_id: String,
    pub task_id: String,
    pub status: String,
    pub started_at: String,
    pub ended_at: String,
    pub summary: String,
    pub error: String,
    pub log_path: String,
}

impl SubagentRun {
    pub fn terminal(&self) -> bool {
        matches!(
            self.status.as_str(),
            "completed" | "failed" | "cancelled" | "interrupted"
        )
    }
}

pub(crate) fn now() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.6fZ")
        .to_string()
}

#[cfg(test)]
#[path = "subagents/tests.rs"]
mod tests;
