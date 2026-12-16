use super::{PluginLease, Result};
use crate::plugins::package;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(super) struct ManagedData {
    application: PathBuf,
    suffix: String,
    pub root: PathBuf,
    package: PathBuf,
    legacy: bool,
}

impl ManagedData {
    pub fn prepare(
        owner: &PluginLease,
        mapping: &Value,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let legacy = match mapping {
            Value::Null => false,
            Value::String(value) if value == "package" => false,
            Value::String(value) if value == "data" => true,
            _ => return Err("Runtime legacy_root must be package or data; arbitrary data paths are not allowed.".into()),
        };
        if cancel.is_cancelled() {
            return Err("Runtime data preparation cancelled.".into());
        }
        let suffix = format!(
            ".reverie/extensions/runtime-data/{}/{}",
            owner.id,
            owner.sha256()
        );
        let root = package::managed_directory(&owner.application_root, &suffix)?;
        Ok(Self {
            application: owner.application_root.clone(),
            suffix,
            root,
            package: owner.root.canonicalize()?,
            legacy,
        })
    }

    pub fn active_root(&self) -> &Path {
        if self.legacy {
            &self.root
        } else {
            &self.package
        }
    }

    pub fn verify(&self) -> Result<()> {
        if package::managed_directory(&self.application, &self.suffix)? != self.root {
            return Err("Runtime data directory identity changed.".into());
        }
        Ok(())
    }

    pub async fn lock(&self, cancel: &CancellationToken) -> Result<fs::File> {
        self.verify()?;
        let path = self.root.join(".runtime.lock");
        if path.symlink_metadata().is_ok() {
            package::checked_path(&self.root, ".runtime.lock")?;
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        package::checked_path(&self.root, ".runtime.lock")?;
        loop {
            if cancel.is_cancelled() {
                return Err(
                    "Runtime operation cancelled while waiting for its data directory.".into(),
                );
            }
            match lock.try_lock() {
                Ok(()) => {
                    self.verify()?;
                    return Ok(lock);
                }
                Err(fs::TryLockError::WouldBlock) => tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err("Runtime operation cancelled while waiting for its data directory.".into()),
                    _ = tokio::time::sleep(Duration::from_millis(20)) => {}
                },
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub fn resource_directory(&self, value: &str) -> Result<PathBuf> {
        self.verify()?;
        let path = Path::new(value);
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.active_root().join(path)
        };
        let resolved = candidate.canonicalize()?;
        let base = if resolved.starts_with(&self.package) {
            &self.package
        } else if resolved.starts_with(&self.root) {
            &self.root
        } else {
            return Err(
                "Runtime Skill resource directory escapes its package or managed data.".into(),
            );
        };
        let external = crate::config::canonical_project(base)?;
        let relative = candidate
            .strip_prefix(base)
            .or_else(|_| candidate.strip_prefix(&external))
            .map_err(|_| "Runtime Skill resource path does not use its approved root.")?;
        let checked = package::checked_path(base, &relative.to_string_lossy())?;
        if !checked.is_dir() {
            return Err("Runtime Skill resources require a managed directory.".into());
        }
        Ok(checked)
    }
}
