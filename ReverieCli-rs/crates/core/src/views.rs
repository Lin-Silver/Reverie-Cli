//! Project-bound persistent offline views. Execution remains with the ordinary host executor.

use crate::{Result, mcp_apps::ValidatedUiResource};
use cap_std::fs::Dir;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

#[path = "views/calls.rs"]
mod calls;
#[path = "views/lifecycle.rs"]
mod lifecycle;
#[path = "views/manifest.rs"]
mod manifest;
#[path = "views/storage.rs"]
mod storage;
pub use lifecycle::visible_view_references;

pub const VIEW_SCHEMA_VERSION: u32 = 1;
pub const VIEW_POLICY_ID: &str = "local-offline-v1";
pub const MAX_VIEW_ENTRY_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_VIEW_BUNDLE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_VIEW_STATE_BYTES: usize = 64 * 1024;
pub const MAX_VIEW_SUMMARY_BYTES: usize = 8 * 1024;
pub const MAX_VIEW_TITLE_BYTES: usize = 512;
pub const MAX_VIEW_CALL_BYTES: usize = 256 * 1024;
pub const MAX_VIEW_PROVENANCE_BYTES: usize = 256;
pub const MAX_VIEW_CALLABLE_TOOLS: usize = 32;
pub const MAX_VIEW_TOOL_NAME_BYTES: usize = 128;

#[derive(Debug, Clone)]
pub struct ViewIdentity {
    project_id: String,
    session_id: String,
    run_id: String,
    turn_id: String,
    tool_call_id: String,
}

#[derive(Debug, Clone)]
pub struct ViewManifest {
    pub schema_version: u32,
    pub view_id: String,
    pub revision: u64,
    pub session_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub title: String,
    pub summary: String,
    pub source: Value,
    pub mime_type: String,
    pub entry: String,
    pub sha256: String,
    pub created_at: String,
    pub replaces_view_id: Option<String>,
    pub policy_id: String,
    pub callable_tools: Vec<String>,
    pub project_id: Option<String>,
    pub run_id: Option<String>,
    pub extra: Map<String, Value>,
}

pub struct RegisterView<'a> {
    pub artifact_path: &'a Path,
    pub execution_root: &'a Path,
    pub identity: &'a ViewIdentity,
    pub title: &'a str,
    pub summary: &'a str,
    pub replaces_view_id: Option<&'a str>,
    pub callable_tools: &'a [String],
}

pub struct ViewRegistration<'a> {
    pub identity: &'a ViewIdentity,
    pub title: &'a str,
    pub summary: &'a str,
    pub callable_tools: &'a [String],
}

#[derive(Debug)]
pub struct ResolvedView {
    pub entry_path: PathBuf,
    pub manifest: ViewManifest,
}

#[derive(Debug)]
pub struct ViewCallPlan {
    pub manifest: ViewManifest,
    pub tool_name: String,
    pub app_binding: Option<Value>,
}

#[derive(Debug)]
pub struct CallTicket {
    session_id: String,
    view_id: String,
    revision: u64,
    call_id: String,
    fingerprint: String,
    project_id: String,
}

#[derive(Debug)]
pub enum BeginCall {
    Execute(CallTicket),
    Duplicate(Value),
}

pub struct ViewStore {
    views_root: PathBuf,
    project_id: String,
    root: Dir,
    cancel: CancellationToken,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl ViewStore {
    pub fn new(project_root: impl AsRef<Path>, project_data_dir: impl AsRef<Path>) -> Result<Self> {
        use cap_fs_ext::DirExt;
        let project = project_root.as_ref().canonicalize()?;
        if !project.is_dir() {
            return Err("View project root must be a directory.".into());
        }
        std::fs::create_dir_all(project_data_dir.as_ref())?;
        let data = Dir::open_ambient_dir(project_data_dir.as_ref(), cap_std::ambient_authority())?;
        match data.create_dir("views") {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(error.into());
            }
            _ => {}
        }
        let root = data.open_dir_nofollow("views")?;
        let normalized = project
            .to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned();
        #[cfg(windows)]
        let normalized = normalized.to_lowercase();
        Ok(Self {
            views_root: project_data_dir.as_ref().canonicalize()?.join("views"),
            project_id: digest(normalized.as_bytes()),
            root,
            cancel: CancellationToken::new(),
        })
    }
    /// Bind a single host operation. The caller must await the operation's actual completion.
    pub fn with_cancellation(mut self, cancel: CancellationToken) -> Self {
        self.cancel = cancel;
        self
    }
    pub fn views_root(&self) -> &Path {
        &self.views_root
    }
    pub fn project_id(&self) -> &str {
        &self.project_id
    }
    pub fn identity(
        &self,
        session: &str,
        run: &str,
        turn: &str,
        call: &str,
    ) -> Result<ViewIdentity> {
        storage::identifier(session)?;
        storage::text(run, "run_id", MAX_VIEW_PROVENANCE_BYTES, false)?;
        storage::text(turn, "turn_id", MAX_VIEW_PROVENANCE_BYTES, false)?;
        storage::text(call, "tool_call_id", MAX_VIEW_PROVENANCE_BYTES, true)?;
        Ok(ViewIdentity {
            project_id: self.project_id.clone(),
            session_id: session.into(),
            run_id: run.into(),
            turn_id: turn.into(),
            tool_call_id: call.into(),
        })
    }
}

impl ViewIdentity {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    pub fn turn_id(&self) -> &str {
        &self.turn_id
    }
    pub fn tool_call_id(&self) -> &str {
        &self.tool_call_id
    }
}

#[path = "views/render.rs"]
pub mod render;

#[cfg(test)]
#[path = "views/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "views/cancellation_tests.rs"]
mod cancellation_tests;
