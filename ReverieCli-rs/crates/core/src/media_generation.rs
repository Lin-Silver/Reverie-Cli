//! Generic OpenAI-compatible media primitives; the host owns approval and tool wiring.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

#[path = "media_generation/config.rs"]
mod config;
pub use config::{
    MediaApiFormat, MediaConfig, MediaDiagnostic, MediaMigration, migrate_legacy_media,
};

#[path = "media_generation/agnes.rs"]
mod agnes;

#[path = "media_generation/client.rs"]
mod client;
#[path = "media_generation/store.rs"]
mod store;
pub use client::MediaClient;
pub(crate) use store::completed_artifact;
pub use store::{read_artifact, read_call};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaIdentity {
    pub project_root: PathBuf,
    pub execution_root: PathBuf,
    pub data_root: PathBuf,
    pub session_id: String,
    pub run_id: String,
    pub call_id: String,
    pub assistant_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaDelivery {
    NotSent,
    Unknown,
    Accepted,
    Rejected,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MediaIssue {
    pub code: String,
    pub http_status: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MediaArtifact {
    pub path: PathBuf,
    pub relative_path: String,
    pub mime_type: String,
    pub sha256: String,
    pub byte_length: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaOutcome {
    pub identity: MediaIdentity,
    pub kind: MediaKind,
    pub status: MediaStatus,
    pub delivery: MediaDelivery,
    pub remote_id: Option<String>,
    pub remote_status: Option<String>,
    pub poll_attempts: u32,
    pub artifacts: Vec<MediaArtifact>,
    pub issue: Option<MediaIssue>,
    pub create_response: Option<Value>,
    pub raw_response: Option<Value>,
}

impl MediaOutcome {
    fn new(identity: MediaIdentity, kind: MediaKind) -> Self {
        Self {
            identity,
            kind,
            status: MediaStatus::Running,
            delivery: MediaDelivery::NotSent,
            remote_id: None,
            remote_status: None,
            poll_attempts: 0,
            artifacts: Vec::new(),
            issue: None,
            create_response: None,
            raw_response: None,
        }
    }
}

fn image_timeout() -> u64 {
    300
}
fn video_timeout() -> u64 {
    900
}
fn default_poll_seconds() -> u64 {
    600
}
fn default_poll_interval() -> u64 {
    10
}
fn one() -> u32 {
    1
}
fn output_directory() -> String {
    "generated-media".to_owned()
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageRequest {
    pub prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "one")]
    pub n: u32,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub response_format: Option<String>,
    #[serde(default = "output_directory")]
    pub output_path: String,
    #[serde(default = "image_timeout")]
    pub timeout_seconds: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoRequest {
    pub prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub seconds: Option<u32>,
    #[serde(default = "output_directory")]
    pub output_path: String,
    #[serde(default = "video_timeout")]
    pub timeout_seconds: u64,
    #[serde(default = "default_poll_seconds")]
    pub max_poll_seconds: u64,
    #[serde(default = "default_poll_interval")]
    pub poll_interval_seconds: u64,
}

#[cfg(test)]
#[path = "media_generation/runtime_tests.rs"]
mod runtime_tests;

#[cfg(test)]
#[path = "media_generation/config_tests.rs"]
mod config_tests;

#[cfg(test)]
#[path = "media_generation/formats.rs"]
mod formats;
#[cfg(test)]
#[path = "media_generation/regressions.rs"]
mod regressions;
