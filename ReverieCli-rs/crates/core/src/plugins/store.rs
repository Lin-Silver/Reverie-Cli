use super::{manifest, package};
use crate::{Result, config};
use reverie_protocol::{
    ActivatePluginRequest, PluginCandidate, PluginControlRequest, PluginRecord, PluginsState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "health.rs"]
mod health;

#[cfg(test)]
#[path = "store/component_lease_tests.rs"]
mod component_lease_tests;

#[cfg(test)]
#[path = "store/component_version_tests.rs"]
mod component_version_tests;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Version {
    pub snapshot: package::Snapshot,
    pub metadata: manifest::Metadata,
    pub source: Value,
    pub source_request: reverie_protocol::PluginSourceRequest,
    pub verification: String,
    pub profile: String,
}

fn public_description(value: &str) -> Option<&str> {
    // Bound the passive inventory field without truncating Unicode or publishing
    // the raw manifest. Retain the declared bytes of ordinary plain-text prose.
    if value.len() > 2_048
        || value.trim().is_empty()
        || value
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
    {
        return None;
    }
    Some(value)
}

impl Version {
    pub fn public(&self) -> Result<PluginCandidate> {
        Ok(PluginCandidate {
            sha256: self.snapshot.sha256.clone(),
            name: self.metadata.display_name.clone(),
            version: self.metadata.version.clone(),
            source: self.source.clone(),
            bytes: self.snapshot.bytes,
            signing_key: self.snapshot.signing_key.clone(),
            verification: self.verification.clone(),
            approval_profile_sha256: self.profile.clone(),
            approval_required: self.verification == "candidate_approval_required",
            components: self
                .metadata
                .components
                .iter()
                .map(|component| serde_json::from_value(component.public()))
                .collect::<std::result::Result<_, _>>()?,
            license: self.metadata.license.clone(),
            license_files: self.metadata.license_files.clone(),
            approval: json!({"source":self.source,"publisher":self.metadata.approval_profile["publisher"],
                "signing_key":self.snapshot.signing_key,"license":self.metadata.license,
                "license_files":self.metadata.license_files,"permissions":self.metadata.approval_profile["permissions"],
                "dependencies":self.metadata.approval_profile["dependencies"],"terms":self.metadata.approval_profile["terms"],
                "privacy":self.metadata.approval_profile["privacy"],
                "components":self.metadata.components.iter().map(manifest::Component::public).collect::<Vec<_>>()}),
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Installed {
    name: String,
    current: Option<String>,
    previous: Option<String>,
    versions: BTreeMap<String, String>,
    trusted_profile: Option<String>,
    enabled: bool,
    hooks_enabled: bool,
    auto_update: bool,
}

#[derive(Serialize, Deserialize)]
struct Registry {
    schema: String,
    revision: u64,
    plugins: BTreeMap<String, Installed>,
    projects: BTreeMap<String, BTreeMap<String, bool>>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            schema: "reverie.extension-activation.v1".into(),
            revision: 0,
            plugins: BTreeMap::new(),
            projects: BTreeMap::new(),
        }
    }
}

#[derive(Clone)]
pub struct PluginStore {
    root: PathBuf,
    app: PathBuf,
}

pub struct PluginLease {
    pub id: String,
    pub root: PathBuf,
    pub(super) application_root: PathBuf,
    pub(super) version: Version,
    pub hooks_enabled: bool,
    _lease: fs::File,
}
impl PluginLease {
    pub fn metadata(&self) -> &manifest::Metadata {
        &self.version.metadata
    }
    pub fn sha256(&self) -> &str {
        &self.version.snapshot.sha256
    }
    pub(crate) fn approval_profile_sha256(&self) -> &str {
        &self.version.profile
    }
    pub fn text(&self, relative: &str) -> Result<String> {
        let bytes = package::bounded_text(
            &package::checked_path(&self.root, relative)?,
            16 * 1024 * 1024,
        )?;
        self.verify_content(relative, &bytes)?;
        Ok(String::from_utf8(bytes)?)
    }
    pub(crate) fn verify_content(&self, relative: &str, bytes: &[u8]) -> Result<()> {
        let expected = self
            .version
            .snapshot
            .files
            .iter()
            .find(|file| file.path == relative)
            .ok_or("File is not part of the approved extension version.")?;
        if bytes.len() as u64 != expected.bytes || package::digest(bytes) != expected.sha256 {
            return Err("Installed extension content changed; execution was refused.".into());
        }
        Ok(())
    }
}

fn identity(value: &str) -> Result<()> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err("Invalid extension content identity.".into());
    }
    Ok(())
}
fn project_key(project: &Path) -> Result<String> {
    let path = config::canonical_project(project)?
        .to_string_lossy()
        .into_owned();
    Ok(package::digest(
        if cfg!(windows) {
            path.to_lowercase()
        } else {
            path
        }
        .as_bytes(),
    ))
}
impl PluginStore {
    pub fn new(app: &Path) -> Result<Self> {
        fs::create_dir_all(app)?;
        Ok(Self {
            root: package::managed_directory(app, ".reverie/extensions/installations")?,
            app: config::canonical_project(app)?,
        })
    }
    pub(super) fn root(&self) -> &Path {
        &self.root
    }
    fn read(&self) -> Result<Registry> {
        let path = self.root.join("active.json");
        if !path.exists() {
            return Ok(Registry::default());
        }
        let registry: Registry =
            serde_json::from_slice(&package::bounded_text(&path, 16 * 1024 * 1024)?)?;
        if registry.schema != "reverie.extension-activation.v1" {
            return Err(
                "Unsupported extension activation schema; the original record was preserved."
                    .into(),
            );
        }
        for (id, installed) in &registry.plugins {
            identity(id)?;
            for (version, descriptor) in &installed.versions {
                identity(version)?;
                identity(descriptor)?;
            }
            for version in installed.current.iter().chain(&installed.previous) {
                if !installed.versions.contains_key(version) {
                    return Err("Extension activation refers to an unregistered version.".into());
                }
            }
        }
        Ok(registry)
    }
    fn writer(
        &self,
        expected: Option<u64>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(fs::File, Registry)> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("activation.lock"))?;
        loop {
            if cancelled() {
                return Err("Extension operation cancelled while waiting for activation.".into());
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(20))
                }
                Err(error) => return Err(error.into()),
            }
        }
        let registry = self.read()?;
        if expected.is_some_and(|expected| expected != registry.revision) {
            return Err("Extension activation changed; reload before retrying.".into());
        }
        if cancelled() {
            return Err("Extension operation cancelled before activation.".into());
        }
        Ok((lock, registry))
    }
    fn commit(&self, registry: &mut Registry, cancelled: &impl Fn() -> bool) -> Result<()> {
        registry.revision = registry
            .revision
            .checked_add(1)
            .ok_or("Extension revision overflow.")?;
        let value = serde_json::to_value(registry)?;
        if cancelled() {
            return Err("Extension operation cancelled before activation commit.".into());
        }
        config::atomic_json_cancellable(&self.root.join("active.json"), &value, cancelled)?;
        Ok(())
    }
    fn change<T>(
        &self,
        expected: Option<u64>,
        cancelled: &impl Fn() -> bool,
        edit: impl FnOnce(&mut Registry) -> Result<T>,
    ) -> Result<T> {
        let (_lock, mut registry) = self.writer(expected, cancelled)?;
        let result = edit(&mut registry)?;
        self.commit(&mut registry, cancelled)?;
        Ok(result)
    }
    fn version_root(&self, id: &str, hash: &str) -> Result<PathBuf> {
        identity(id)?;
        identity(hash)?;
        Ok(self.root.join("versions").join(id).join(hash))
    }
    fn version(&self, id: &str, hash: &str, installed: &Installed) -> Result<Version> {
        let expected = installed
            .versions
            .get(hash)
            .ok_or("Extension candidate is not registered.")?;
        let path = self.version_root(id, hash)?;
        let bytes = package::bounded_text(
            &package::checked_path(&path, "version.json")?,
            16 * 1024 * 1024,
        )?;
        if package::digest(&bytes) != *expected {
            return Err("Extension version record changed; original files were preserved.".into());
        }
        let version: Version = serde_json::from_slice(&bytes)?;
        if version.snapshot.sha256 != hash || version.metadata.name != installed.name {
            return Err("Extension version identity does not match its activation record.".into());
        }
        Ok(version)
    }
    fn candidate(&self, id: &str, hash: &str, installed: &Installed) -> Result<PluginCandidate> {
        match self.version(id, hash, installed) {
            Ok(version) => version.public(),
            Err(error) => Ok(PluginCandidate {
                sha256: hash.into(),
                name: installed.name.clone(),
                version: String::new(),
                source: json!({"status":"unavailable","reason":"invalid_descriptor"}),
                bytes: 0,
                signing_key: None,
                verification: "invalid_descriptor".into(),
                approval_profile_sha256: String::new(),
                approval_required: true,
                components: Vec::new(),
                license: String::new(),
                license_files: Vec::new(),
                approval: json!({"available":false,"error":error.to_string()}),
            }),
        }
    }
    fn verify(
        &self,
        id: &str,
        hash: &str,
        installed: &Installed,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Version> {
        let version = self.version(id, hash, installed)?;
        let root = self.version_root(id, hash)?.join("package");
        let snapshot = package::inspect(&root, cancelled)?;
        if snapshot.sha256 != hash || snapshot.signing_key != version.snapshot.signing_key {
            return Err("Extension candidate no longer matches its verified content.".into());
        }
        let catalog = if matches!(
            version.source_request.kind,
            reverie_protocol::PluginSourceKind::Market
        ) && version.source["resolved"]["kind"] != "mcp_registry"
        {
            let origin = &version.source["origin"];
            let market_id = origin["market_id"]
                .as_str()
                .ok_or("Installed extension has no original market identity.")?;
            let entry_id = version
                .source_request
                .entry_id
                .as_deref()
                .ok_or("Installed extension has no original entry identity.")?;
            if origin["kind"] != "market" || origin["entry_id"].as_str() != Some(entry_id) {
                return Err(
                    "Installed extension catalog provenance does not match its source.".into(),
                );
            }
            let catalog_sha256 = version.source["catalog_sha256"]
                .as_str()
                .ok_or("Installed extension has no original catalog digest.")?;
            Some(
                crate::markets::retained_plugin_entry(
                    &self.app,
                    market_id,
                    entry_id,
                    catalog_sha256,
                )?
                .manifest,
            )
        } else {
            None
        };
        let metadata = manifest::inspect(&root, catalog.as_ref(), &snapshot)?;
        // The original catalog and every package file retain their own content identities.
        // The activation record separately binds the prepared descriptor and approval profile.
        if metadata.name != version.metadata.name
            || metadata.approval_profile != version.metadata.approval_profile
        {
            return Err("Extension manifest identity or approved registration changed.".into());
        }
        super::validate_components(&root, &version.metadata)?;
        Ok(version)
    }
    pub(super) fn register(
        &self,
        id: &str,
        version: Version,
        staging: tempfile::TempDir,
        expected: Option<u64>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        identity(id)?;
        let hash = version.snapshot.sha256.clone();
        let parent = package::managed_directory(&self.root, &format!("versions/{id}"))?;
        let target = parent.join(&hash);
        config::atomic_json(
            &staging.path().join("version.json"),
            &serde_json::to_value(&version)?,
        )?;
        // Hash exactly the bytes persisted by atomic_json, including its newline.
        let descriptor = package::digest(&fs::read(staging.path().join("version.json"))?);
        let (_lock, mut registry) = self.writer(expected, cancelled)?;
        let installed = registry.plugins.entry(id.into()).or_default();
        if !installed.name.is_empty() && installed.name != version.metadata.name {
            return Err("An update cannot replace the installed plugin identity.".into());
        }
        let published = !target.exists();
        if !published {
            let bytes = package::bounded_text(
                &package::checked_path(&target, "version.json")?,
                16 * 1024 * 1024,
            )?;
            let original: Version = serde_json::from_slice(&bytes)?;
            if original.snapshot.sha256 != hash
                || original.source != version.source
                || original.profile != version.profile
            {
                return Err("The same extension content was prepared with different provenance; the existing record was preserved.".into());
            }
            let registered_descriptor = package::digest(&bytes);
            if registered_descriptor == descriptor
                && installed.versions.get(&hash) == Some(&registered_descriptor)
            {
                // A real change must invalidate earlier reviews, but a byte-identical
                // package already recorded by this revision must not. Reverify the
                // installed package, not just the freshly staged copy, before reuse.
                let verified = self.verify(id, &hash, installed, cancelled)?;
                if cancelled() {
                    return Err("Extension operation cancelled before activation commit.".into());
                }
                return Ok(
                    json!({"plugin_id":id,"candidate":verified.public()?,"plugins":self.state(None)?}),
                );
            }
            installed
                .versions
                .insert(hash.clone(), registered_descriptor);
        } else {
            fs::rename(staging.path(), &target)?;
            installed.versions.insert(hash.clone(), descriptor);
        }
        installed.name = version.metadata.name.clone();
        if let Err(error) = self.commit(&mut registry, cancelled) {
            if published {
                fs::rename(&target, staging.path()).map_err(|cleanup| {
                    format!(
                        "{error} New extension files could not be returned to staging: {cleanup}"
                    )
                })?;
            }
            return Err(error);
        }
        Ok(json!({"plugin_id":id,"candidate":version.public()?,"plugins":self.state(None)?}))
    }
    pub fn state(&self, project: Option<&Path>) -> Result<PluginsState> {
        let registry = self.read()?;
        let project = project.map(project_key).transpose()?;
        let mut records = Vec::new();
        let mut hooks = BTreeMap::new();
        for (id, installed) in &registry.plugins {
            let selected = installed
                .current
                .as_ref()
                .or_else(|| installed.versions.keys().next_back());
            let Some(selected) = selected else {
                continue;
            };
            let version = self.version(id, selected, installed)?;
            let trusted = installed.current.is_some()
                && installed.trusted_profile.as_deref() == Some(&version.profile);
            let enabled = project
                .as_ref()
                .and_then(|key| registry.projects.get(key))
                .and_then(|items| items.get(id))
                .copied()
                .unwrap_or(installed.enabled);
            let status = if installed.current.is_none() {
                "candidate"
            } else if !trusted {
                "trust_required"
            } else if enabled {
                "ready"
            } else {
                "disabled"
            };
            if installed.current.is_some()
                && let Some(status) = super::components::hook_summary(&version.metadata.components)
            {
                hooks.insert(id, status);
            }
            records.push(PluginRecord {
                id: id.clone(),
                name: version.metadata.display_name.clone(),
                description: public_description(&version.metadata.description).map(str::to_owned),
                family: version.metadata.family.clone(),
                version: version.metadata.version.clone(),
                status: status.into(),
                status_label: status.into(),
                enabled,
                trusted,
                protocol_status: "compatible".into(),
                protocol_label: "compatible".into(),
                tool_count: version
                    .metadata
                    .components
                    .iter()
                    .filter(|component| component.kind == "mcp")
                    .count(),
                command_count: version
                    .metadata
                    .components
                    .iter()
                    .filter(|component| component.kind == "command")
                    .count(),
                skill_count: version
                    .metadata
                    .components
                    .iter()
                    .filter(|component| component.kind == "skill")
                    .count(),
                entry_path: version
                    .metadata
                    .components
                    .iter()
                    .find(|component| component.kind == "runtime")
                    .map(|component| component.path.clone())
                    .unwrap_or_default(),
                install_dir: self
                    .version_root(id, selected)?
                    .join("package")
                    .to_string_lossy()
                    .into_owned(),
                active_sha256: installed.current.clone().unwrap_or_default(),
                approval_profile_sha256: version.profile.clone(),
                hooks_enabled: installed.hooks_enabled,
                auto_update: installed.auto_update,
                previous_sha256: installed.previous.clone().unwrap_or_default(),
                source: version.source.clone(),
                candidates: installed
                    .versions
                    .keys()
                    .filter(|hash| installed.current.as_ref() != Some(hash))
                    .map(|hash| self.candidate(id, hash, installed))
                    .collect::<Result<_>>()?,
            });
        }
        let mut summary = json!({"available":true,"count":records.len(),"status":"ready"});
        if !hooks.is_empty() {
            summary["hooks"] = json!(hooks);
        }
        Ok(PluginsState {
            revision: registry.revision,
            summary,
            records,
        })
    }
    pub fn inspect(&self, id: &str, project: Option<&Path>) -> Result<Value> {
        let state = self.state(project)?;
        let record = state
            .records
            .iter()
            .find(|record| record.id == id)
            .ok_or("Extension is not installed or prepared.")?;
        let registry = self.read()?;
        let installed = registry
            .plugins
            .get(id)
            .ok_or("Extension was removed during inspection.")?;
        let current = installed
            .current
            .as_ref()
            .map(|hash| self.version(id, hash, installed)?.public())
            .transpose()?;
        Ok(json!({"plugin_id":id,"record":record,"active":current,"revision":state.revision}))
    }
    pub fn activate(&self, request: ActivatePluginRequest) -> Result<Value> {
        self.activate_cancellable(request, &|| false)
    }
    pub(crate) fn activate_cancellable(
        &self,
        request: ActivatePluginRequest,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.change(request.expected_revision, cancelled, |registry| {
            let installed = registry.plugins.get_mut(&request.plugin_id).ok_or("Prepared extension was not found.")?;
            let version = self.verify(&request.plugin_id, &request.candidate_sha256, installed, cancelled)?;
            if version.verification == "candidate_approval_required" && request.approved_sha256.as_deref() != Some(&version.snapshot.sha256) {
                return Err("Approve this exact candidate SHA-256 before activating content without published or fixed Git evidence.".into());
            }
            if installed.trusted_profile.as_ref().is_some_and(|profile| profile != &version.profile) {
                if request.approved_profile_sha256.as_deref() != Some(&version.profile) {
                    return Err("Extension source, execution, permissions, dependencies or terms changed; approve the new profile before switching.".into());
                }
                installed.trusted_profile = Some(version.profile.clone());
                installed.hooks_enabled = false;
            }
            if installed.current.as_deref() != Some(&request.candidate_sha256) {
                installed.previous = installed.current.replace(request.candidate_sha256.clone());
            }
            Ok(())
        })?;
        Ok(json!({"plugin_id":request.plugin_id,"plugins":self.state(None)?}))
    }
    pub fn control(&self, action: &str, request: PluginControlRequest) -> Result<Value> {
        self.control_cancellable(action, request, &|| false)
    }
    pub(crate) fn control_cancellable(
        &self,
        action: &str,
        request: PluginControlRequest,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        let project = request
            .project_root
            .as_deref()
            .map(Path::new)
            .map(project_key)
            .transpose()?;
        self.change(request.expected_revision, cancelled, |registry| {
            if action == "removePlugin" {
                if request.confirmed != Some(true) { return Err("Confirm removal of this extension's activation and registration.".into()); }
                registry.plugins.remove(&request.plugin_id).ok_or("Extension was not found.")?;
                for entries in registry.projects.values_mut() { entries.remove(&request.plugin_id); }
                return Ok(());
            }
            let installed = registry.plugins.get_mut(&request.plugin_id).ok_or("Extension was not found.")?;
            let hash = if action == "rollbackPlugin" {
                installed.previous.as_ref().ok_or("No previous extension version is available.")?
            } else {
                installed.current.as_ref().ok_or("Activate a verified version before enabling or trusting it.")?
            }.clone();
            let version = self.verify(&request.plugin_id, &hash, installed, cancelled)?;
            match action {
                "setPluginTrust" => {
                    let trusted = request.trusted.ok_or("trusted is required.")?;
                    if trusted {
                        if request.candidate_sha256.as_deref() != Some(&hash) || request.approval_profile_sha256.as_deref() != Some(&version.profile) {
                            return Err("Trust must name the inspected content SHA-256 and approval profile.".into());
                        }
                        installed.trusted_profile = Some(version.profile); installed.auto_update = true;
                    } else { installed.trusted_profile = None; installed.hooks_enabled = false; installed.auto_update = false; }
                }
                "setPluginEnabled" => {
                    let enabled = request.enabled.ok_or("enabled is required.")?;
                    if enabled && installed.trusted_profile.as_deref() != Some(&version.profile) { return Err("Trust the extension before enabling its components.".into()); }
                    if let Some(project) = &project { registry.projects.entry(project.clone()).or_default().insert(request.plugin_id.clone(), enabled); }
                    else { installed.enabled = enabled; }
                }
                "setPluginHooks" => {
                    let enabled = request.hooks_enabled.ok_or("hooks_enabled is required.")?;
                    if enabled && (installed.trusted_profile.as_deref() != Some(&version.profile) || request.approval_profile_sha256.as_deref() != Some(&version.profile)) {
                        return Err("Confirm the inspected hook events, entries and permissions before enabling Hooks.".into());
                    }
                    installed.hooks_enabled = enabled;
                }
                "setPluginAutoUpdate" => {
                    let enabled = request.auto_update.ok_or("auto_update is required.")?;
                    if enabled && installed.trusted_profile.as_deref() != Some(&version.profile) { return Err("Only explicitly trusted extensions may update automatically.".into()); }
                    installed.auto_update = enabled;
                }
                "rollbackPlugin" => {
                    let old = version;
                    if installed.trusted_profile.as_ref().is_some_and(|profile| profile != &old.profile) {
                        if request.approval_profile_sha256.as_deref() != Some(&old.profile) { return Err("Approve the previous execution profile before rollback.".into()); }
                        installed.trusted_profile = Some(old.profile); installed.hooks_enabled = false;
                    }
                    installed.previous = installed.current.replace(hash);
                }
                _ => return Err("Unsupported extension control action.".into()),
            }
            Ok(())
        })?;
        Ok(
            json!({"plugin_id":request.plugin_id,"retained_versions":action=="removePlugin","plugins":self.state(request.project_root.as_deref().map(Path::new))?}),
        )
    }
    pub fn leases(
        &self,
        project: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Arc<PluginLease>>> {
        let registry = self.read()?;
        let project = project_key(project)?;
        let directory = package::managed_directory(&self.root, "leases")?;
        let mut result = Vec::new();
        for (id, installed) in &registry.plugins {
            if !registry
                .projects
                .get(&project)
                .and_then(|items| items.get(id))
                .copied()
                .unwrap_or(installed.enabled)
            {
                continue;
            }
            let Some(hash) = installed.current.as_ref() else {
                continue;
            };
            let lock = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(directory.join(format!("{id}-{hash}.lock")))?;
            lock.try_lock_shared()
                .map_err(|_| "Extension version is being removed; retry when it is available.")?;
            let version = self.verify(id, hash, installed, cancelled)?;
            if installed.trusted_profile.as_deref() != Some(&version.profile) {
                continue;
            }
            result.push(Arc::new(PluginLease {
                id: id.clone(),
                root: self.version_root(id, hash)?.join("package"),
                application_root: self.app.clone(),
                version,
                hooks_enabled: installed.hooks_enabled,
                _lease: lock,
            }));
        }
        Ok(result)
    }
    pub(crate) fn lease_component_version(
        &self,
        project: &Path,
        id: &str,
        sha256: &str,
        expected_profile: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Arc<PluginLease>> {
        if cancelled() {
            return Err("Component version lease acquisition was cancelled.".into());
        }
        let root = self.version_root(id, sha256)?.join("package");
        identity(expected_profile)?;
        let registry = self.read()?;
        let installed = registry
            .plugins
            .get(id)
            .ok_or("Component extension was not found in this managed application.")?;
        if installed.current.is_none()
            || !registry
                .projects
                .get(&project_key(project)?)
                .and_then(|entries| entries.get(id))
                .copied()
                .unwrap_or(installed.enabled)
            || installed.trusted_profile.as_deref() != Some(expected_profile)
        {
            return Err("Component extension activation or approval was revoked.".into());
        }
        let directory = package::managed_directory(&self.root, "leases")?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(format!("{id}-{sha256}.lock")))?;
        lock.try_lock_shared()
            .map_err(|_| "Extension version is being removed; retry when it is available.")?;
        let version = self.version(id, sha256, installed)?;
        if version.profile != expected_profile {
            return Err("The fixed component version has a different approval profile.".into());
        }
        let owner = Arc::new(PluginLease {
            id: id.into(),
            root,
            application_root: self.app.clone(),
            version,
            hooks_enabled: installed.hooks_enabled,
            _lease: lock,
        });
        self.verify_component_lease(project, &owner, cancelled)?;
        Ok(owner)
    }
    pub(crate) fn verify_component_lease(
        &self,
        project: &Path,
        owner: &PluginLease,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        if cancelled() {
            return Err("Component lease verification was cancelled.".into());
        }
        if owner.application_root != self.app
            || owner.root
                != self
                    .version_root(&owner.id, owner.sha256())?
                    .join("package")
        {
            return Err("Component lease does not belong to this managed application.".into());
        }
        let project = project_key(project)?;
        // register persists this exact Value serialization and trailing newline.
        let mut descriptor = serde_json::to_vec_pretty(&serde_json::to_value(&owner.version)?)?;
        descriptor.push(b'\n');
        let descriptor = package::digest(&descriptor);
        let eligible = |registry: &Registry| -> Result<()> {
            let installed = registry
                .plugins
                .get(&owner.id)
                .ok_or("Component extension was removed.")?;
            if installed.current.is_none()
                || !registry
                    .projects
                    .get(&project)
                    .and_then(|entries| entries.get(&owner.id))
                    .copied()
                    .unwrap_or(installed.enabled)
                || installed.trusted_profile.as_deref() != Some(&owner.version.profile)
            {
                return Err("Component extension activation or approval was revoked.".into());
            }
            if installed.versions.get(owner.sha256()) != Some(&descriptor) {
                return Err(
                    "Component lease no longer matches its registered version record.".into(),
                );
            }
            Ok(())
        };
        let registry = self.read()?;
        eligible(&registry)?;
        self.verify(
            &owner.id,
            owner.sha256(),
            &registry.plugins[&owner.id],
            cancelled,
        )?;
        if cancelled() {
            return Err("Component lease verification was cancelled.".into());
        }
        eligible(&self.read()?)
    }
    pub(super) fn source_for_update(
        &self,
        id: &str,
    ) -> Result<reverie_protocol::PluginSourceRequest> {
        let registry = self.read()?;
        let installed = registry.plugins.get(id).ok_or("Extension was not found.")?;
        let current = installed
            .current
            .as_ref()
            .ok_or("No installed version is available.")?;
        Ok(self.version(id, current, installed)?.source_request)
    }
    pub(super) fn automatic_update_source(
        &self,
        id: &str,
        hash: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<reverie_protocol::PluginSourceRequest> {
        let registry = self.read()?;
        let installed = registry.plugins.get(id).ok_or("Extension was not found.")?;
        if installed.current.as_deref() != Some(hash) || !installed.auto_update {
            return Err(
                "Extension activation or automatic update changed during its check.".into(),
            );
        }
        let version = self.verify(id, hash, installed, cancelled)?;
        if installed.trusted_profile.as_deref() != Some(&version.profile) {
            return Err("Extension approval changed during its automatic update check.".into());
        }
        Ok(version.source_request)
    }
    pub(super) fn update_lease(
        &self,
        project: &Path,
        id: &str,
        hash: &str,
        expected: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Arc<PluginLease>> {
        let registry = self.read()?;
        if registry.revision != expected {
            return Err("Extension state changed before update health validation.".into());
        }
        let installed = registry.plugins.get(id).ok_or("Extension was removed.")?;
        if !installed.auto_update
            || !registry
                .projects
                .get(&project_key(project)?)
                .and_then(|entries| entries.get(id))
                .copied()
                .unwrap_or(installed.enabled)
        {
            return Err("Extension automatic update or project activation changed.".into());
        }
        let directory = package::managed_directory(&self.root, "leases")?;
        let lease = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(format!("{id}-{hash}.lock")))?;
        lease
            .try_lock_shared()
            .map_err(|_| "Extension version is being removed.")?;
        let version = self.verify(id, hash, installed, cancelled)?;
        if installed.trusted_profile.as_deref() != Some(&version.profile)
            || version.verification == "candidate_approval_required"
        {
            return Err(
                "This update requires explicit candidate or execution-profile approval.".into(),
            );
        }
        Ok(Arc::new(PluginLease {
            id: id.into(),
            root: self.version_root(id, hash)?.join("package"),
            application_root: self.app.clone(),
            version,
            hooks_enabled: false,
            _lease: lease,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn directory() -> tempfile::TempDir {
        let root = std::env::current_dir()
            .unwrap()
            .join(".runtime/extension-commit-tests");
        fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    #[test]
    fn cancelled_edit_does_not_replace_activation_record() {
        let app = directory();
        let store = PluginStore::new(app.path()).unwrap();
        store.change(None, &|| false, |_| Ok(())).unwrap();
        let before = fs::read(store.root.join("active.json")).unwrap();
        let cancelled = Cell::new(false);
        let result = store.change(Some(1), &|| cancelled.get(), |registry| {
            registry
                .projects
                .insert("uncommitted".into(), BTreeMap::new());
            cancelled.set(true);
            Ok(())
        });
        assert!(result.is_err(), "cancelled in-memory edit was committed");
        assert_eq!(fs::read(store.root.join("active.json")).unwrap(), before);
    }

    #[test]
    fn writer_wait_cancellation_returns_before_lock_release() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        };
        use std::time::Duration;

        let app = directory();
        let store = PluginStore::new(app.path()).unwrap();
        store.change(None, &|| false, |_| Ok(())).unwrap();
        let before = fs::read(store.root.join("active.json")).unwrap();
        let writer = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(store.root.join("activation.lock"))
            .unwrap();
        writer.try_lock().unwrap();
        let cancelled = AtomicBool::new(false);
        let (waiting, ready) = mpsc::sync_channel(1);
        let (completed, result) = mpsc::sync_channel(1);
        let (entered_wait, finished_while_locked) = std::thread::scope(|scope| {
            let writer = writer;
            scope.spawn(|| {
                let checks = Cell::new(0);
                let result = store.change(
                    Some(1),
                    &|| {
                        let checked = checks.get();
                        checks.set(checked + 1);
                        if checked == 1 {
                            waiting.send(()).unwrap();
                        }
                        cancelled.load(Ordering::SeqCst)
                    },
                    |registry| {
                        registry
                            .projects
                            .insert("uncommitted".into(), BTreeMap::new());
                        Ok(())
                    },
                );
                completed
                    .send(result.map_err(|error| error.to_string()))
                    .unwrap();
            });
            let entered_wait = ready.recv_timeout(Duration::from_secs(5));
            cancelled.store(true, Ordering::SeqCst);
            let finished_while_locked = result.recv_timeout(Duration::from_secs(2));
            drop(writer);
            (entered_wait, finished_while_locked)
        });
        entered_wait.expect("activation writer did not retry the held lock");
        let error = finished_while_locked
            .expect("activation writer ignored cancellation until lock release")
            .expect_err("cancelled activation writer committed");
        assert!(error.contains("cancel"));
        assert_eq!(fs::read(store.root.join("active.json")).unwrap(), before);
    }

    #[cfg(windows)]
    #[test]
    fn cancellation_during_replacement_retry_does_not_commit() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        };
        use std::time::{Duration, Instant};

        let app = directory();
        let store = PluginStore::new(app.path()).unwrap();
        store.change(None, &|| false, |_| Ok(())).unwrap();
        let registry = store.root.join("active.json");
        let before = fs::read(&registry).unwrap();
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&registry)
            .unwrap();
        let cancelled = AtomicBool::new(false);
        let (edited, ready) = mpsc::sync_channel(0);
        let result = std::thread::scope(|scope| {
            let pending = scope.spawn(|| {
                store.change(Some(1), &|| cancelled.load(Ordering::SeqCst), |registry| {
                    registry
                        .projects
                        .insert("uncommitted".into(), BTreeMap::new());
                    edited.send(()).unwrap();
                    Ok(())
                })
            });
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !fs::read_dir(&store.root).unwrap().any(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".tmp")
            }) {
                assert!(
                    Instant::now() < deadline,
                    "atomic replacement did not start"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            std::thread::sleep(Duration::from_millis(30));
            cancelled.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            drop(reader);
            pending.join().unwrap()
        });
        assert!(
            result.is_err(),
            "cancelled replacement retry committed activation"
        );
        assert_eq!(fs::read(&registry).unwrap(), before);
    }

    #[test]
    fn cancelled_registration_retracts_only_the_new_version() {
        let app = directory();
        let store = PluginStore::new(app.path()).unwrap();
        store.change(None, &|| false, |_| Ok(())).unwrap();
        let before = fs::read(store.root.join("active.json")).unwrap();
        let staging = tempfile::tempdir_in(store.root()).unwrap();
        let package = staging.path().join("package");
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("plugin.json"),
            r#"{"name":"cancel-fixture","version":"1.0.0","license":"MIT"}"#,
        )
        .unwrap();
        fs::write(package.join("LICENSE"), "MIT test fixture\n").unwrap();
        fs::create_dir_all(package.join("skills/sample")).unwrap();
        fs::write(
            package.join("skills/sample/SKILL.md"),
            "---\nname: sample\ndescription: Cancellation fixture\n---\nSample\n",
        )
        .unwrap();
        let snapshot = package::inspect(&package, &|| false).unwrap();
        let metadata = manifest::inspect(&package, None, &snapshot).unwrap();
        let id = package::digest(b"cancel-registration");
        let target = store.version_root(&id, &snapshot.sha256).unwrap();
        let retained = target.parent().unwrap().join(package::digest(b"retained"));
        fs::create_dir_all(&retained).unwrap();
        fs::write(retained.join("evidence"), "preserve").unwrap();
        let version = Version {
            snapshot,
            metadata,
            source: json!({"kind":"directory"}),
            source_request: serde_json::from_value(json!({"kind":"directory","location":package}))
                .unwrap(),
            verification: "candidate_approval_required".into(),
            profile: package::digest(b"profile"),
        };
        let staging_path = staging.path().to_owned();
        let result = store.register(&id, version, staging, Some(1), &|| target.exists());
        assert!(result.is_err(), "cancelled registration was committed");
        assert!(!target.exists(), "cancelled new version was left published");
        assert!(!staging_path.exists(), "cancelled staging was not released");
        assert_eq!(fs::read(store.root.join("active.json")).unwrap(), before);
        assert_eq!(
            fs::read_to_string(retained.join("evidence")).unwrap(),
            "preserve"
        );
    }
}
