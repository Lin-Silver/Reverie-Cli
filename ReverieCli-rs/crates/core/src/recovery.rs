//! Private, durable bookkeeping for tracked file writes and confirmed recovery.
//! Opening or observing the ledger never replays a filesystem operation.

use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[path = "recovery/files.rs"]
mod files;
#[path = "recovery/journal.rs"]
mod journal;
#[path = "recovery/legacy.rs"]
pub(crate) mod legacy;
#[path = "recovery/store.rs"]
mod store;

pub use files::{FilePermissions, FileSnapshot, RootLease, capture};
pub use journal::RollbackJournal;
pub use store::{Checkpoint, FileOperation, MutationPreparation, RecoveryStore};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecoveryOwner {
    pub database: PathBuf,
    pub session_id: String,
    pub key: String,
}

impl RecoveryOwner {
    pub fn new(database: &Path, session_id: &str) -> Result<Self> {
        if session_id.is_empty() {
            return Err("Recovery owner requires a session ID.".into());
        }
        let database = database.canonicalize()?;
        if !database.is_file() {
            return Err("Recovery owner requires an existing session database.".into());
        }
        let key = digest(&serde_json::to_vec(&(path_key(&database)?, session_id))?);
        Ok(Self {
            database,
            session_id: session_id.into(),
            key,
        })
    }

    fn validate(&self) -> Result<()> {
        if Self::new(&self.database, &self.session_id)? != *self {
            return Err("Recovery session database identity changed.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct OperationIdentity {
    pub owner: RecoveryOwner,
    pub run_id: String,
    pub call_id: String,
    pub args_digest: String,
}

impl OperationIdentity {
    pub fn new(
        owner: RecoveryOwner,
        run_id: &str,
        call_id: &str,
        args: &serde_json::Value,
    ) -> Self {
        Self {
            owner,
            run_id: run_id.into(),
            call_id: call_id.into(),
            args_digest: digest(&serde_json::to_vec(args).expect("JSON values serialize")),
        }
    }

    fn validate(&self) -> Result<()> {
        self.owner.validate()?;
        if self.run_id.is_empty() || self.call_id.is_empty() || !valid_digest(&self.args_digest) {
            return Err("Recovery operation identity is incomplete.".into());
        }
        Ok(())
    }
}

pub fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn path_key(path: &Path) -> Result<String> {
    let text = path.to_str().ok_or("Recovery paths must be Unicode.")?;
    Ok(if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into()
    })
}

#[cfg(test)]
#[path = "recovery/tests.rs"]
mod tests;
