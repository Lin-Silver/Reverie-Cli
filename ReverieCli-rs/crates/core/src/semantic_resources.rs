use crate::{Result, config};
use reverie_context::{
    inference::{Device, LocalModels},
    resources,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, TryLockError, Weak},
};

pub use reverie_protocol::SemanticSelection as Selection;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingCleanup {
    directory: String,
    version: String,
    platform: String,
    architecture: String,
    bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    schema: String,
    revision: u64,
    current: Option<Selection>,
    previous: Option<Selection>,
    pending_removal: Vec<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pending_cleanup: HashMap<String, PendingCleanup>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            schema: "reverie.semantic-activation.v1".into(),
            revision: 0,
            current: None,
            previous: None,
            pending_removal: Vec::new(),
            pending_cleanup: HashMap::new(),
        }
    }
}
fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
fn read_registry(store: &Path) -> Result<Registry> {
    let bytes = match fs::read(store.join("active.json")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Registry::default());
        }
        Err(error) => return Err(error.into()),
    };
    if bytes.len() > 65536 {
        return Err("Semantic activation record is too large.".into());
    }
    let registry: Registry = serde_json::from_slice(&bytes)?;
    let mut cleanup_directories = HashSet::new();
    if registry.schema != "reverie.semantic-activation.v1"
        || registry
            .current
            .iter()
            .chain(registry.previous.iter())
            .any(|item| {
                !valid_digest(&item.manifest_sha256)
                    || item.version.trim().is_empty()
                    || !(1..=256).contains(&item.threads)
            })
        || registry
            .pending_removal
            .iter()
            .any(|digest| !valid_digest(digest))
        || registry.pending_cleanup.iter().any(|(digest, cleanup)| {
            !valid_digest(digest)
                || !cleanup
                    .directory
                    .strip_prefix("removing-")
                    .is_some_and(|name| {
                        name.len() == 32
                            && name
                                .bytes()
                                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                    })
                || cleanup.version.trim().is_empty()
                || !cleanup_directories.insert(&cleanup.directory)
                || registry.pending_removal.contains(digest)
                || registry
                    .current
                    .iter()
                    .chain(registry.previous.iter())
                    .any(|selection| &selection.manifest_sha256 == digest)
        })
    {
        return Err("Invalid semantic activation record; it has been preserved.".into());
    }
    Ok(registry)
}

fn ensure_no_pending_cleanup(store: &Path, digest: &str) -> Result<()> {
    if read_registry(store)?.pending_cleanup.contains_key(digest) {
        return Err("Semantic resources have pending cleanup; explicitly retry removal before installing or activating them.".into());
    }
    Ok(())
}

struct ResourceLease(fs::File);

impl Drop for ResourceLease {
    fn drop(&mut self) {
        // Closing one descriptor need not release the OS lock if a duplicate is still open.
        let _ = self.0.unlock();
    }
}

pub struct ModelVersion {
    pub selection: Selection,
    directory: PathBuf,
    models: Mutex<Option<Arc<LocalModels>>>,
    _lease: ResourceLease,
}
impl ModelVersion {
    fn new(store: &Path, selection: Selection) -> Result<Self> {
        if !valid_digest(&selection.manifest_sha256) {
            return Err("Invalid semantic resource identity.".into());
        }
        ensure_no_pending_cleanup(store, &selection.manifest_sha256)?;
        let leases = store.join("leases");
        checked_directory(store)?;
        checked_directory(&leases)?;
        let directory = store.join("versions").join(&selection.manifest_sha256);
        let manifest = resources::inspect_manifest(&directory, &selection.manifest_sha256)?;
        if manifest.version != selection.version {
            return Err("Selected semantic resource version does not match its manifest.".into());
        }
        let lease = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(leases.join(format!("{}.lock", selection.manifest_sha256)))?;
        lease.try_lock_shared().map_err(
            |_| "Semantic resources are being removed; retry after the operation finishes.",
        )?;
        Ok(Self {
            directory,
            selection,
            _lease: ResourceLease(lease),
            models: Mutex::new(None),
        })
    }

    pub fn models(&self, cancelled: &impl Fn() -> bool) -> Result<Arc<LocalModels>> {
        // The first request verifies the entire bundle under this lock. A
        // queued caller must be able to stop without cancelling that verifier.
        let mut models = loop {
            match self.models.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::WouldBlock) => {
                    if cancelled() {
                        return Err(
                            "Semantic model loading cancelled while waiting for verification."
                                .into(),
                        );
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(TryLockError::Poisoned(_)) => {
                    return Err("Semantic resource model lock was poisoned.".into());
                }
            }
        };
        if cancelled() {
            return Err("Semantic model loading cancelled.".into());
        }
        if let Some(models) = models.as_ref() {
            return Ok(models.clone());
        }
        let bundle =
            resources::verify(&self.directory, &self.selection.manifest_sha256, cancelled)?;
        let loaded = Arc::new(LocalModels::new(
            bundle,
            self.selection.device,
            self.selection.threads,
        )?);
        *models = Some(loaded.clone());
        Ok(loaded)
    }
    fn status(&self) -> Value {
        match self.models.try_lock() {
            Ok(models)=>models.as_ref().map(|models|models.status().unwrap_or_else(|error|json!({"available":false,"status":"error","error":error.to_string()}))).unwrap_or_else(||json!({"available":true,"status":"on_demand","embedding_loaded":false,"reranker_loaded":false})),
            Err(_)=>json!({"available":true,"status":"verifying"}),
        }
    }
}

struct State {
    registry: Registry,
    active: Option<Arc<ModelVersion>>,
    versions: HashMap<String, Weak<ModelVersion>>,
    error: String,
}
pub struct SemanticResources {
    store: PathBuf,
    state: Mutex<State>,
}
impl SemanticResources {
    pub fn new(store: PathBuf) -> Self {
        let (registry, error) = match read_registry(&store) {
            Ok(registry) => (registry, String::new()),
            Err(error) => (Registry::default(), error.to_string()),
        };
        Self {
            store,
            state: Mutex::new(State {
                registry,
                active: None,
                versions: HashMap::new(),
                error,
            }),
        }
    }
    pub fn revision(&self) -> Result<u64> {
        self.refresh()?;
        let state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        if !state.error.is_empty() {
            return Err(state.error.clone().into());
        }
        Ok(state.registry.revision)
    }
    pub fn capture(&self) -> Result<Option<Arc<ModelVersion>>> {
        self.refresh()?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        if !state.error.is_empty() {
            return Err(state.error.clone().into());
        }
        let Some(selection) = state.registry.current.clone() else {
            return Ok(None);
        };
        if let Some(version) = state.active.as_ref() {
            return Ok(Some(version.clone()));
        }
        let key = serde_json::to_string(&selection)?;
        let version = match state.versions.get(&key).and_then(Weak::upgrade) {
            Some(version) => version,
            None => Arc::new(ModelVersion::new(&self.store, selection)?),
        };
        state.versions.insert(key, Arc::downgrade(&version));
        state.active = Some(version.clone());
        Ok(Some(version))
    }
    pub fn status(&self) -> Value {
        let state = match self.state.try_lock() {
            Ok(state) => state,
            Err(_) => {
                return json!({"available":false,"status":"busy","active":null,"previous":null,"models":{},"error":"","pending_restart":[]});
            }
        };
        let models = state
            .active
            .as_ref()
            .map(|version| version.status())
            .unwrap_or_else(
                || json!({"embedding_loaded":false,"reranker_loaded":false,"status":"on_demand"}),
            );
        json!({"available":state.error.is_empty()&&state.registry.current.is_some(),"status":if !state.error.is_empty(){"error"}else if state.registry.current.is_some(){models["status"].as_str().unwrap_or("on_demand")}else{"resource_not_installed"},
            "revision":state.registry.revision,"active":state.registry.current,"previous":state.registry.previous,"models":models,"error":state.error,"pending_restart":state.registry.pending_removal})
    }

    fn refresh(&self) -> Result<()> {
        let registry = read_registry(&self.store);
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        match registry {
            Ok(registry) => {
                if registry != state.registry {
                    state.registry = registry;
                    state.active = None;
                }
                state.error.clear();
                Ok(())
            }
            Err(error) => {
                state.error = error.to_string();
                Err(error)
            }
        }
    }

    pub fn inventory(&self) -> Value {
        let _ = self.refresh();
        let mut records = Vec::new();
        let mut errors = Vec::new();
        let status = self.status();
        let cleanup = self
            .state
            .lock()
            .ok()
            .filter(|state| state.error.is_empty())
            .map(|state| state.registry.pending_cleanup.clone())
            .unwrap_or_default();
        for (digest, pending) in &cleanup {
            records.push(json!({"manifest_sha256":digest,"version":pending.version,"platform":pending.platform,
                "architecture":pending.architecture,"bytes":pending.bytes,"active":false,
                "removal_pending":true,"integrity":"cleanup_pending"}));
        }
        match fs::read_dir(self.store.join("versions")) {
            Ok(entries) => {
                for entry in entries {
                    let result = (|| -> Result<Value> {
                        let entry = entry?;
                        let digest = entry.file_name().to_string_lossy().into_owned();
                        if cleanup.contains_key(&digest)
                            || cleanup.values().any(|pending| pending.directory == digest)
                        {
                            return Ok(Value::Null);
                        }
                        if !valid_digest(&digest) {
                            return Err(format!(
                                "Unrecognized managed resource directory: {digest}"
                            )
                            .into());
                        }
                        let manifest = resources::inspect_manifest(&entry.path(), &digest)?;
                        Ok(
                            json!({"manifest_sha256":digest,"version":manifest.version,"platform":manifest.platform,"architecture":manifest.architecture,
                        "bytes":manifest.files.values().map(|file|file.bytes).sum::<u64>(),"active":status["active"]["manifest_sha256"]==digest,
                        "removal_pending":status["pending_restart"].as_array().is_some_and(|items|items.contains(&json!(digest))),"integrity":"manifest_verified"}),
                        )
                    })();
                    match result {
                        Ok(record) if !record.is_null() => records.push(record),
                        Ok(_) => {}
                        Err(error) => errors.push(error.to_string()),
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => errors.push(error.to_string()),
        }
        records.sort_by(|left, right| {
            left["manifest_sha256"]
                .as_str()
                .cmp(&right["manifest_sha256"].as_str())
        });
        let mut result = status;
        result["records"] = json!(records);
        result["inventory_errors"] = json!(errors);
        result
    }

    pub fn install(
        &self,
        source: &Path,
        digest: &str,
        device: Device,
        threads: usize,
        expected: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        let bundle = {
            let _writer = writer_lock(&self.store, cancelled)?;
            ensure_no_pending_cleanup(&self.store, digest)?;
            resources::stage(&self.store, source, digest, cancelled)?
        };
        self.activate(
            Selection {
                manifest_sha256: bundle.digest,
                version: bundle.manifest.version,
                device,
                threads,
            },
            expected,
            cancelled,
        )
    }

    pub fn select(
        &self,
        digest: &str,
        device: Device,
        threads: usize,
        expected: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        if !valid_digest(digest) {
            return Err("Invalid semantic resource identity.".into());
        }
        ensure_no_pending_cleanup(&self.store, digest)?;
        let manifest =
            resources::inspect_manifest(&self.store.join("versions").join(digest), digest)?;
        self.activate(
            Selection {
                manifest_sha256: digest.into(),
                version: manifest.version,
                device,
                threads,
            },
            expected,
            cancelled,
        )
    }

    pub fn rollback(&self, expected: u64, cancelled: &impl Fn() -> bool) -> Result<Value> {
        let previous = read_registry(&self.store)?
            .previous
            .ok_or("No previous semantic resource activation is available.")?;
        self.activate(previous, expected, cancelled)
    }

    fn activate(
        &self,
        selection: Selection,
        expected: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        if !(1..=256).contains(&selection.threads) {
            return Err("Semantic intra-op threads must be between 1 and 256.".into());
        }
        let version = Arc::new(ModelVersion::new(&self.store, selection.clone())?);
        let models = version.models(cancelled)?;
        let health = models.probe_with_cancel(cancelled)?;
        models.unload()?;
        resources::verify(&version.directory, &selection.manifest_sha256, cancelled)?;
        let _writer = writer_lock(&self.store, cancelled)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        let mut registry = read_registry(&self.store)?;
        if registry
            .pending_cleanup
            .contains_key(&selection.manifest_sha256)
        {
            return Err("Semantic resources have pending cleanup; explicitly retry removal before activating them.".into());
        }
        if registry.revision != expected {
            return Err(
                "Semantic activation changed while validating the candidate; refresh and retry."
                    .into(),
            );
        }
        if cancelled() {
            return Err(
                "Semantic resource activation cancelled; the previous version remains selected."
                    .into(),
            );
        }
        registry.revision = registry
            .revision
            .checked_add(1)
            .ok_or("Semantic activation revision exhausted.")?;
        registry.previous = registry.current;
        registry.current = Some(selection.clone());
        registry
            .pending_removal
            .retain(|digest| digest != &selection.manifest_sha256);
        config::atomic_json(
            &self.store.join("active.json"),
            &serde_json::to_value(&registry)?,
        )?;
        state
            .versions
            .insert(serde_json::to_string(&selection)?, Arc::downgrade(&version));
        state.registry = registry;
        state.active = Some(version);
        state.error.clear();
        drop(state);
        Ok(json!({"activated":true,"health":health,"semantic":self.inventory()}))
    }

    pub fn disable(&self, expected: u64, cancelled: &impl Fn() -> bool) -> Result<Value> {
        let _writer = writer_lock(&self.store, cancelled)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        let mut registry = read_registry(&self.store)?;
        if registry.revision != expected {
            return Err("Semantic activation changed; refresh and retry.".into());
        }
        registry.revision = registry
            .revision
            .checked_add(1)
            .ok_or("Semantic activation revision exhausted.")?;
        registry.previous = registry.current.take();
        if cancelled() {
            return Err("Semantic resource deactivation cancelled.".into());
        }
        config::atomic_json(
            &self.store.join("active.json"),
            &serde_json::to_value(&registry)?,
        )?;
        state.registry = registry;
        state.active = None;
        drop(state);
        Ok(json!({"deactivated":true,"semantic":self.inventory()}))
    }

    pub fn unload(&self) -> Result<Value> {
        let state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        if let Some(version) = state.active.as_ref() {
            if Arc::strong_count(version) > 1 {
                return Err(
                    "Semantic models are held by a running operation; wait before unloading."
                        .into(),
                );
            }
            let models = version
                .models
                .lock()
                .map_err(|_| "Semantic resource model lock was poisoned.")?;
            if let Some(models) = models.as_ref() {
                models.unload()?;
            }
        }
        drop(state);
        Ok(json!({"unloaded":true,"semantic":self.inventory()}))
    }

    pub fn remove(
        &self,
        digest: &str,
        expected: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        if !valid_digest(digest) {
            return Err("Invalid managed semantic resource identity.".into());
        }
        let _writer = writer_lock(&self.store, cancelled)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| "Semantic resource state lock was poisoned.")?;
        let mut registry = read_registry(&self.store)?;
        if registry.revision != expected {
            return Err("Semantic activation changed; refresh before removing resources.".into());
        }
        let versions = self.store.join("versions");
        checked_directory(&versions)?;
        let target = versions.join(digest);
        let existing_cleanup = registry.pending_cleanup.get(digest).cloned();
        let (cleanup_target, cleanup, pinned) = if let Some(cleanup) = existing_cleanup {
            (
                pending_cleanup_target(&versions, digest, &cleanup)?,
                Some(cleanup),
                false,
            )
        } else {
            let manifest = resources::inspect_manifest(&target, digest)?;
            if linked(&fs::symlink_metadata(&target)?)
                || target.canonicalize()?.parent() != Some(versions.canonicalize()?.as_path())
            {
                return Err("Resource removal target is outside managed versions.".into());
            }
            check_tree(&target)?;
            let pinned =
                reverie_context::inference::runtime_directory()?.is_some_and(|directory| {
                    target
                        .canonicalize()
                        .is_ok_and(|target| directory == target)
                });
            let cleanup = (!pinned).then(|| PendingCleanup {
                directory: format!("removing-{}", uuid::Uuid::new_v4().simple()),
                version: manifest.version,
                platform: manifest.platform,
                architecture: manifest.architecture,
                bytes: manifest.files.values().map(|file| file.bytes).sum(),
            });
            (Some(target), cleanup, pinned)
        };
        for version in state.versions.values() {
            if let Some(version) = version.upgrade()
                && version.selection.manifest_sha256 == digest
            {
                let own = state
                    .active
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &version));
                if Arc::strong_count(&version) > 1 + usize::from(own) {
                    return Err(
                        "Semantic resources are held by a running task; wait before removing them."
                            .into(),
                    );
                }
            }
        }
        let leases = self.store.join("leases");
        checked_directory(&leases)?;
        let exclusive = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(leases.join(format!("{digest}.lock")))?;
        if registry
            .current
            .as_ref()
            .is_some_and(|selection| selection.manifest_sha256 == digest)
        {
            registry.current = None;
        }
        if registry
            .previous
            .as_ref()
            .is_some_and(|selection| selection.manifest_sha256 == digest)
        {
            registry.previous = None;
        }
        registry.pending_removal.retain(|value| value != digest);
        if pinned {
            registry.pending_removal.push(digest.into());
        }
        if let Some(cleanup) = &cleanup {
            registry
                .pending_cleanup
                .insert(digest.into(), cleanup.clone());
        }
        registry.revision = registry
            .revision
            .checked_add(1)
            .ok_or("Semantic activation revision exhausted.")?;
        if cancelled() {
            return Err("Semantic resource removal cancelled.".into());
        }
        let active = state
            .active
            .as_ref()
            .filter(|version| version.selection.manifest_sha256 == digest);
        if let Some(version) = active {
            version._lease.0.unlock()?;
        }
        // Keep the selected models alive until the registry commits. The writer
        // lock prevents another remover from winning while we restore a lease.
        let update = (|| -> Result<()> {
            exclusive.try_lock().map_err(
                |_| "Another process or task holds these semantic resources; retry after it closes.",
            )?;
            config::atomic_json(
                &self.store.join("active.json"),
                &serde_json::to_value(&registry)?,
            )?;
            Ok(())
        })();
        if let Err(error) = update {
            drop(exclusive);
            if let Some(version) = active {
                version._lease.0.try_lock_shared()?;
            }
            return Err(error);
        }
        if active.is_some() {
            state.active = None;
        }
        state.registry = registry.clone();
        drop(state);
        if let Some(cleanup) = cleanup {
            let finish = (|| -> Result<()> {
                if let Some(target) = cleanup_target {
                    let trash = versions.join(cleanup.directory);
                    if target != trash {
                        fs::rename(&target, &trash)?;
                    }
                    check_tree(&trash)?;
                    fs::remove_dir_all(&trash)?;
                }
                registry.pending_cleanup.remove(digest);
                config::atomic_json(
                    &self.store.join("active.json"),
                    &serde_json::to_value(&registry)?,
                )?;
                self.state
                    .lock()
                    .map_err(|_| "Semantic resource state lock was poisoned.")?
                    .registry = registry;
                Ok(())
            })();
            if let Err(error) = finish {
                return Err(format!("Semantic resources were deactivated; cleanup is pending. Explicitly retry removal after resolving the file error: {error}").into());
            }
        }
        Ok(
            json!({"removed":!pinned,"deactivated":true,"pending_restart":pinned,"semantic":self.inventory()}),
        )
    }
}

fn pending_cleanup_target(
    versions: &Path,
    digest: &str,
    cleanup: &PendingCleanup,
) -> Result<Option<PathBuf>> {
    let original = versions.join(digest);
    let quarantine = versions.join(&cleanup.directory);
    let exists = |path: &Path| -> Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(metadata) if linked(&metadata) || !metadata.is_dir() => {
                Err("Managed cleanup target cannot be a link or file; files were preserved.".into())
            }
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    };
    let target =
        match (exists(&original)?, exists(&quarantine)?) {
            (true, true) => return Err(
                "Both original and cleanup directories exist; files were preserved for inspection."
                    .into(),
            ),
            (true, false) => original,
            (false, true) => quarantine,
            (false, false) => return Ok(None),
        };
    if target.canonicalize()?.parent() != Some(versions.canonicalize()?.as_path()) {
        return Err("Resource cleanup target is outside managed versions.".into());
    }
    check_tree(&target)?;
    Ok(Some(target))
}

fn linked(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}
fn checked_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    if linked(&fs::symlink_metadata(path)?) || !path.is_dir() {
        return Err("Managed semantic resource directories cannot be links.".into());
    }
    Ok(())
}
fn check_tree(path: &Path) -> Result<()> {
    if linked(&fs::symlink_metadata(path)?) {
        return Err("Managed resource removal encountered a link; files were preserved.".into());
    }
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            check_tree(&entry?.path())?;
        }
    }
    Ok(())
}
fn writer_lock(store: &Path, cancelled: &impl Fn() -> bool) -> Result<fs::File> {
    checked_directory(store)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(store.join("registry.lock"))?;
    loop {
        if cancelled() {
            return Err(
                "Semantic resource operation cancelled while waiting for the registry.".into(),
            );
        }
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrupted_activation_is_preserved_and_empty_store_is_on_demand() {
        let root = tempfile::tempdir().unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        assert_eq!(manager.status()["available"], false);
        assert!(manager.capture().unwrap().is_none());
        let bytes = b"{\"schema\":\"unrelated\",\"data\":42}";
        fs::write(root.path().join("active.json"), bytes).unwrap();
        let broken = SemanticResources::new(root.path().to_owned());
        assert_eq!(broken.status()["status"], "error");
        assert!(broken.capture().is_err());
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), bytes);
    }
    fn installed_lease_fixture() -> (tempfile::TempDir, String, Selection) {
        let root = tempfile::tempdir().unwrap();
        let fixture = root.path().join("fixture");
        fs::create_dir(&fixture).unwrap();
        let mut files = serde_json::Map::new();
        for role in ["embedding", "reranker"] {
            for file in [
                "model.onnx",
                "tokenizer.json",
                "config.json",
                "special_tokens_map.json",
                "tokenizer_config.json",
            ] {
                files.insert(
                    format!("{role}/{file}"),
                    json!({"bytes":1,"sha256":"0".repeat(64)}),
                );
            }
        }
        for file in ["runtime/library", "LICENSE"] {
            files.insert(file.into(), json!({"bytes":1,"sha256":"0".repeat(64)}));
        }
        let model = |role: &str, id: &str, revision: &str| json!({"id":id,"revision":revision,"onnx":format!("{role}/model.onnx"),"tokenizer_directory":role,"max_length":512,"precision":"fp32"});
        let manifest = json!({"schema":"reverie.semantic-resource.v1","version":"lease-fixture","platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,"dimensions":384,
            "runtime":{"version":"1.31.0","api_version":24,"library":"runtime/library"},"embedding":model("embedding","intfloat/multilingual-e5-small",resources::E5_REVISION),"reranker":model("reranker","BAAI/bge-reranker-base",resources::BGE_REVISION),"files":files,"licenses":["LICENSE"],"provenance":{"scope":"Manifest and OS file-lease fixture only, not model health"}});
        fs::write(
            fixture.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let digest = resources::hash_file(&fixture.join("manifest.json")).unwrap();
        fs::create_dir(root.path().join("versions")).unwrap();
        fs::rename(&fixture, root.path().join("versions").join(&digest)).unwrap();
        let selection = Selection {
            manifest_sha256: digest.clone(),
            version: "lease-fixture".into(),
            device: Device::Cpu,
            threads: 6,
        };
        let registry = Registry {
            current: Some(selection.clone()),
            ..Default::default()
        };
        config::atomic_json(
            &root.path().join("active.json"),
            &serde_json::to_value(&registry).unwrap(),
        )
        .unwrap();
        (root, digest, selection)
    }

    #[test]
    fn queued_model_request_can_cancel_while_another_task_verifies() {
        let (root, _, selection) = installed_lease_fixture();
        let version = ModelVersion::new(root.path(), selection).unwrap();
        let held = version.models.lock().unwrap();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let version = &version;
            scope.spawn(move || {
                entered_tx.send(()).unwrap();
                let checks = std::cell::Cell::new(0);
                let err = version
                    .models(&|| {
                        checks.set(checks.get() + 1);
                        checks.get() >= 2
                    })
                    .err()
                    .expect("cancel before model load");
                done_tx.send(err.to_string()).unwrap();
            });
            entered_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
            let result = done_rx.recv_timeout(std::time::Duration::from_secs(1));
            assert!(held.is_none());
            drop(held);
            let reason = result.expect("cancellation must not wait for the verifier to finish");
            assert!(reason.contains("cancelled"), "{reason}");
        });
        assert!(version.models.lock().unwrap().is_none());
    }

    #[test]
    fn cancelled_removal_keeps_selected_resources_leased() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let (root, digest, selection) = installed_lease_fixture();
        let manager = SemanticResources::new(root.path().to_owned());
        drop(manager.capture().unwrap().unwrap());
        let before = fs::read(root.path().join("active.json")).unwrap();
        let checks = AtomicUsize::new(0);
        let error = manager
            .remove(&digest, 0, &|| checks.fetch_add(1, Ordering::SeqCst) > 0)
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"));
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert!(root.path().join("versions").join(&digest).is_dir());
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.path().join("leases").join(format!("{digest}.lock")))
            .unwrap();
        assert!(
            matches!(exclusive.try_lock(), Err(fs::TryLockError::WouldBlock)),
            "Cancelling removal must retain the selected version's shared resource lease."
        );
        assert_eq!(manager.capture().unwrap().unwrap().selection, selection);
    }

    fn cleanup_fixture() -> (tempfile::TempDir, String, PathBuf) {
        let (root, digest, _) = installed_lease_fixture();
        let trash_name = format!("removing-{}", "1".repeat(32));
        let trash = root.path().join("versions").join(&trash_name);
        fs::rename(root.path().join("versions").join(&digest), &trash).unwrap();
        fs::remove_file(trash.join("manifest.json")).unwrap();
        fs::write(
            trash.join("remaining.bin"),
            b"preserve until explicit retry",
        )
        .unwrap();
        let registry = json!({"schema":"reverie.semantic-activation.v1","revision":1,
        "current":null,"previous":null,"pending_removal":[],"pending_cleanup":{
            &digest:{"directory":trash_name,"version":"lease-fixture","platform":std::env::consts::OS,
                "architecture":std::env::consts::ARCH,"bytes":12}
        }});
        config::atomic_json(&root.path().join("active.json"), &registry).unwrap();
        (root, digest, trash)
    }

    #[cfg(windows)]
    #[test]
    fn cleanup_records_rename_failure_and_retries_after_restart() {
        use std::os::windows::fs::OpenOptionsExt;

        let (root, digest, _) = installed_lease_fixture();
        let target = root.path().join("versions").join(&digest);
        let handle = fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x02000000)
            .share_mode(3)
            .open(&target)
            .unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        assert!(manager.remove(&digest, 0, &|| false).is_err());
        let record: Value =
            serde_json::from_slice(&fs::read(root.path().join("active.json")).unwrap()).unwrap();
        assert_eq!(record["revision"], 1);
        assert!(record["current"].is_null());
        assert!(
            record["pending_cleanup"][&digest].is_object(),
            "A committed removal must retain an addressable cleanup record."
        );
        drop(manager);
        drop(handle);
        let restarted = SemanticResources::new(root.path().to_owned());
        let inventory = restarted.inventory();
        assert_eq!(inventory["records"][0]["integrity"], "cleanup_pending");
        assert_eq!(inventory["records"][0]["removal_pending"], true);
        assert!(
            target.exists(),
            "Restart must not delete pending resources."
        );
        assert!(restarted.capture().unwrap().is_none());
        assert_eq!(
            restarted.remove(&digest, 1, &|| false).unwrap()["removed"],
            true
        );
        assert!(!target.exists());
        assert_eq!(restarted.revision().unwrap(), 2);
        assert_eq!(restarted.inventory()["records"], json!([]));
    }

    #[test]
    fn cleanup_retries_partial_deletion_without_manifest_only_after_explicit_request() {
        let (root, digest, trash) = cleanup_fixture();
        let before = fs::read(root.path().join("active.json")).unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        let inventory = manager.inventory();
        assert_eq!(inventory["status"], "resource_not_installed");
        assert_eq!(inventory["inventory_errors"], json!([]));
        assert_eq!(inventory["records"][0]["manifest_sha256"], digest);
        assert_eq!(inventory["records"][0]["integrity"], "cleanup_pending");
        assert_eq!(inventory["records"][0]["bytes"], 12);
        assert!(manager.remove(&digest, 0, &|| false).is_err());
        assert!(manager.remove(&digest, 1, &|| true).is_err());
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert_eq!(
            fs::read(trash.join("remaining.bin")).unwrap(),
            b"preserve until explicit retry"
        );
        assert!(
            manager
                .select(&digest, Device::Cpu, 6, 1, &|| false)
                .unwrap_err()
                .to_string()
                .contains("pending cleanup")
        );
        assert!(
            manager
                .install(&trash, &digest, Device::Cpu, 6, 1, &|| false)
                .unwrap_err()
                .to_string()
                .contains("pending cleanup")
        );
        let result = manager.remove(&digest, 1, &|| false).unwrap();
        assert_eq!(result["removed"], true);
        assert!(!trash.exists());
        assert_eq!(manager.revision().unwrap(), 2);
        assert_eq!(manager.inventory()["records"], json!([]));
    }

    #[test]
    fn cleanup_retry_keeps_record_and_files_when_another_owner_holds_the_lease() {
        let (root, digest, trash) = cleanup_fixture();
        let leases = root.path().join("leases");
        fs::create_dir_all(&leases).unwrap();
        let owner = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(leases.join(format!("{digest}.lock")))
            .unwrap();
        owner.try_lock_shared().unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        let before = fs::read(root.path().join("active.json")).unwrap();
        let error = manager.remove(&digest, 1, &|| false).unwrap_err();
        assert!(error.to_string().contains("Another process or task"));
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert!(trash.join("remaining.bin").exists());
        drop(owner);
        assert_eq!(
            manager.remove(&digest, 1, &|| false).unwrap()["removed"],
            true
        );
    }

    #[test]
    fn cleanup_reconciles_already_deleted_files_only_on_explicit_retry() {
        let (root, digest, trash) = cleanup_fixture();
        fs::remove_dir_all(&trash).unwrap();
        let before = fs::read(root.path().join("active.json")).unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        assert_eq!(
            manager.inventory()["records"][0]["integrity"],
            "cleanup_pending"
        );
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert_eq!(
            manager.remove(&digest, 1, &|| false).unwrap()["removed"],
            true
        );
        assert_eq!(manager.revision().unwrap(), 2);
        assert_eq!(manager.inventory()["records"], json!([]));
    }

    #[test]
    fn cleanup_refuses_ambiguous_directories_and_preserves_unmapped_quarantine() {
        let (root, digest, trash) = cleanup_fixture();
        let target = root.path().join("versions").join(&digest);
        fs::create_dir(&target).unwrap();
        fs::write(target.join("unrelated.bin"), b"do not adopt").unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        let before = fs::read(root.path().join("active.json")).unwrap();
        assert!(
            manager
                .remove(&digest, 1, &|| false)
                .unwrap_err()
                .to_string()
                .contains("Both")
        );
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert!(trash.join("remaining.bin").exists());
        assert!(target.join("unrelated.bin").exists());
        let untracked = root
            .path()
            .join("versions")
            .join(format!("removing-{}", "2".repeat(32)));
        fs::create_dir(&untracked).unwrap();
        let inventory = manager.inventory();
        assert!(
            inventory["inventory_errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|error| error.as_str().unwrap().contains("Unrecognized"))
        );
        assert!(untracked.exists());
    }

    #[test]
    fn cleanup_rejects_traversal_in_persisted_mapping_without_touching_files() {
        let (root, digest, trash) = cleanup_fixture();
        let record_path = root.path().join("active.json");
        let mut record: Value = serde_json::from_slice(&fs::read(&record_path).unwrap()).unwrap();
        record["pending_cleanup"][&digest]["directory"] = json!("../../outside");
        config::atomic_json(&record_path, &record).unwrap();
        let before = fs::read(&record_path).unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        assert_eq!(manager.inventory()["status"], "error");
        assert!(manager.remove(&digest, 1, &|| false).is_err());
        assert_eq!(fs::read(&record_path).unwrap(), before);
        assert!(trash.join("remaining.bin").exists());
    }

    #[test]
    fn cleanup_retry_preserves_link_targets_and_the_pending_record() {
        let (root, digest, trash) = cleanup_fixture();
        let outside = root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("sentinel"), b"outside managed versions").unwrap();
        let link = trash.join("linked-child");
        #[cfg(windows)]
        {
            let output = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let before = fs::read(root.path().join("active.json")).unwrap();
        let manager = SemanticResources::new(root.path().to_owned());
        assert!(
            manager
                .remove(&digest, 1, &|| false)
                .unwrap_err()
                .to_string()
                .contains("link")
        );
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert_eq!(
            fs::read(outside.join("sentinel")).unwrap(),
            b"outside managed versions"
        );
        assert!(trash.join("remaining.bin").exists());
    }

    #[test]
    fn cleanup_success_advances_ordinary_removal_revision_once() {
        let (root, digest, _) = installed_lease_fixture();
        let manager = SemanticResources::new(root.path().to_owned());
        assert_eq!(
            manager.remove(&digest, 0, &|| false).unwrap()["removed"],
            true
        );
        let record: Value =
            serde_json::from_slice(&fs::read(root.path().join("active.json")).unwrap()).unwrap();
        assert_eq!(record["revision"], 1);
        assert!(record.get("pending_cleanup").is_none());
        assert_eq!(manager.inventory()["records"], json!([]));
    }

    #[test]
    fn contested_removal_keeps_selected_resources_leased() {
        let (root, digest, selection) = installed_lease_fixture();
        let manager = SemanticResources::new(root.path().to_owned());
        drop(manager.capture().unwrap().unwrap());
        let other_owner = ModelVersion::new(root.path(), selection.clone()).unwrap();
        let before = fs::read(root.path().join("active.json")).unwrap();
        let error = manager.remove(&digest, 0, &|| false).unwrap_err();
        assert!(error.to_string().contains("Another process or task"));
        drop(other_owner);
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert!(root.path().join("versions").join(&digest).is_dir());
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.path().join("leases").join(format!("{digest}.lock")))
            .unwrap();
        assert!(
            matches!(exclusive.try_lock(), Err(fs::TryLockError::WouldBlock)),
            "Rejected removal must retain the selected version's own shared lease."
        );
        assert_eq!(manager.capture().unwrap().unwrap().selection, selection);
    }

    #[cfg(windows)]
    #[test]
    fn failed_removal_record_write_keeps_selected_resources_leased() {
        use std::os::windows::fs::OpenOptionsExt;

        let (root, digest, selection) = installed_lease_fixture();
        let manager = SemanticResources::new(root.path().to_owned());
        drop(manager.capture().unwrap().unwrap());
        let before = fs::read(root.path().join("active.json")).unwrap();
        let record = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(root.path().join("active.json"))
            .unwrap();
        assert!(manager.remove(&digest, 0, &|| false).is_err());
        drop(record);
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), before);
        assert!(root.path().join("versions").join(&digest).is_dir());
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.path().join("leases").join(format!("{digest}.lock")))
            .unwrap();
        assert!(
            matches!(exclusive.try_lock(), Err(fs::TryLockError::WouldBlock)),
            "A failed removal record write must retain the selected resource lease."
        );
        assert_eq!(manager.capture().unwrap().unwrap().selection, selection);
    }

    #[test]
    fn deactivation_keeps_existing_task_leases_and_cancelled_changes_preserve_the_record() {
        let (root, digest, selection) = installed_lease_fixture();
        let manager = SemanticResources::new(root.path().to_owned());
        let task = manager.capture().unwrap().unwrap();
        let other_owner = ModelVersion::new(root.path(), selection.clone()).unwrap();
        assert_eq!(task.selection, selection);
        assert!(manager.unload().is_err());
        manager.disable(0, &|| false).unwrap();
        assert!(manager.capture().unwrap().is_none());
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.path().join("leases").join(format!("{digest}.lock")))
            .unwrap();
        assert!(exclusive.try_lock().is_err());
        let bytes = fs::read(root.path().join("active.json")).unwrap();
        assert!(manager.disable(1, &|| true).is_err());
        assert_eq!(fs::read(root.path().join("active.json")).unwrap(), bytes);
        // A descriptor inherited by a just-forked child can remain open until exec.
        let inherited = task._lease.0.try_clone().unwrap();
        drop(task);
        assert!(exclusive.try_lock().is_err());
        drop(other_owner);
        exclusive.try_lock().unwrap();
        drop(inherited);
    }
}
