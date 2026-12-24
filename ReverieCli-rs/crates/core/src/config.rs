use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

pub fn canonical_project(path: &Path) -> io::Result<PathBuf> {
    let path = path.canonicalize()?;
    if !path.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Project path must be a directory.",
        ));
    }
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(value) = text.strip_prefix("\\\\?\\UNC\\") {
            return Ok(PathBuf::from(format!("\\\\{value}")));
        }
        if let Some(value) = text.strip_prefix("\\\\?\\") {
            return Ok(PathBuf::from(value));
        }
    }
    Ok(path)
}

/// Compare a stored, fixed execution path against the current filesystem
/// target. Only Windows verbatim drive/UNC spelling is normalized on the
/// stored side; re-canonicalizing it would hide a directory redirection.
pub(crate) fn verify_recorded_project(recorded: &Path) -> io::Result<Option<PathBuf>> {
    let canonical = canonical_project(recorded)?;
    #[cfg(windows)]
    let original = {
        use std::path::{Component, Prefix};
        match (recorded.components().next(), recorded.to_str()) {
            (Some(Component::Prefix(prefix)), Some(spelling)) => match prefix.kind() {
                Prefix::VerbatimDisk(_) => {
                    PathBuf::from(spelling.strip_prefix(r"\\?\").unwrap_or(spelling))
                }
                Prefix::VerbatimUNC(_, _) => spelling
                    .strip_prefix(r"\\?\UNC\")
                    .map(|rest| PathBuf::from(format!(r"\\{rest}")))
                    .unwrap_or_else(|| recorded.to_path_buf()),
                _ => recorded.to_path_buf(),
            },
            _ => recorded.to_path_buf(),
        }
    };
    #[cfg(not(windows))]
    let original = recorded.to_path_buf();
    Ok((canonical == original).then_some(canonical))
}

pub fn app_root() -> io::Result<PathBuf> {
    if let Some(value) = env::var_os("REVERIE_APP_ROOT") {
        return Ok(PathBuf::from(value));
    }
    env::current_exe()?
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::other("Executable has no parent directory."))
}

pub fn project_name(project: &Path) -> String {
    let mut value = String::new();
    for ch in project.to_string_lossy().trim().chars() {
        let ch = if ch < ' ' || "<>:\"/\\|?*".contains(ch) {
            '_'
        } else {
            ch
        };
        if (ch == '_' && value.ends_with('_')) || (ch.is_whitespace() && value.ends_with(' ')) {
            continue;
        }
        value.push(if ch.is_whitespace() { ' ' } else { ch });
    }
    let value: String = value
        .trim_matches([' ', '.', '_'])
        .chars()
        .take(120)
        .collect();
    let reserved = matches!(value.to_uppercase().as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (1..=9).any(|number| {
            value.eq_ignore_ascii_case(&format!("COM{number}"))
                || value.eq_ignore_ascii_case(&format!("LPT{number}"))
        });
    if value.is_empty() || reserved {
        "workspace".into()
    } else {
        value
    }
}

pub fn workspace_metadata(project: &Path) -> Value {
    let normalized = project
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    let digest: String = Sha1::digest(normalized.as_bytes())[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    json!({"workspace_id": digest, "workspace_path": project})
}

pub fn atomic_json(path: &Path, value: &Value) -> io::Result<()> {
    atomic_json_cancellable(path, value, &|| false)
}

pub(crate) fn atomic_json_cancellable(
    path: &Path,
    value: &Value,
    cancelled: &impl Fn() -> bool,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Configuration path has no parent."))?;
    fs::create_dir_all(parent)?;
    // tempfile persists through Win32 calls that require verbatim paths beyond MAX_PATH.
    #[cfg(windows)]
    let absolute_path = fs::canonicalize(parent)?.join(
        path.file_name()
            .ok_or_else(|| io::Error::other("Configuration path has no filename."))?,
    );
    #[cfg(windows)]
    let (parent, path) = (absolute_path.parent().unwrap(), absolute_path.as_path());
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    let check_cancelled = || {
        if cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Operation cancelled before configuration commit.",
            ))
        } else {
            Ok(())
        }
    };
    // A Windows reader that omitted FILE_SHARE_DELETE temporarily prevents replacement.
    #[cfg(windows)]
    for ms in [10, 20, 40, 80, 160] {
        check_cancelled()?;
        match file.persist(path) {
            Ok(_) => return Ok(()),
            Err(error) if matches!(error.error.raw_os_error(), Some(5 | 32 | 33)) => {
                file = error.file;
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            Err(error) => return Err(error.error),
        }
    }
    check_cancelled()?;
    file.persist(path).map(|_| ()).map_err(|error| error.error)
}

pub struct ConfigStore {
    pub path: PathBuf,
    backup_taken: AtomicBool,
}

// Once both replacements have committed, the main index remains editable by older clients.
// During a split-file write the newer inventory carries the index that belongs to its rows.
fn pending_standard_index(
    root: &Map<String, Value>,
    profile: &Map<String, Value>,
) -> Option<usize> {
    let revision = profile.get("selection_revision")?.as_str()?;
    if root
        .get("standard_selection_revision")
        .and_then(Value::as_str)
        == Some(revision)
    {
        return None;
    }
    profile
        .get("active_model_index")?
        .as_u64()
        .map(|index| index as usize)
}

impl ConfigStore {
    pub fn new(app: &Path) -> Self {
        Self::at(app.join(".reverie/config.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self {
            path,
            backup_taken: AtomicBool::new(false),
        }
    }

    pub fn load(&self) -> io::Result<Value> {
        match fs::read(&self.path) {
            Ok(bytes) => {
                let value: Value = serde_json::from_slice(
                    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
                )?;
                if !value.is_object() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Configuration must be a JSON object.",
                    ));
                }
                Ok(value)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(
                json!({"models":[], "active_model_index":0, "active_model_source":"standard", "mode":"reverie", "auto_index":true, "stream_responses":true, "max_context_tokens":128000, "thinking_tool":false, "api_compatibility":false, "thinking_output_style":"full"}),
            ),
            Err(error) => Err(error),
        }
    }

    pub fn update(
        &self,
        edit: impl FnOnce(&mut Map<String, Value>) -> io::Result<()>,
    ) -> io::Result<Value> {
        self.update_if(|fields| {
            edit(fields)?;
            Ok(true)
        })
    }

    fn update_if(
        &self,
        edit: impl FnOnce(&mut Map<String, Value>) -> io::Result<bool>,
    ) -> io::Result<Value> {
        self.update_if_cancellable(&|| false, edit)
    }

    pub(crate) fn update_if_cancellable(
        &self,
        cancelled: &impl Fn() -> bool,
        edit: impl FnOnce(&mut Map<String, Value>) -> io::Result<bool>,
    ) -> io::Result<Value> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Missing configuration parent."))?;
        fs::create_dir_all(parent)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(parent.join("config.lock"))?;
        loop {
            if cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Configuration write cancelled while waiting for its lock.",
                ));
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(20))
                }
                Err(error) => return Err(error.into()),
            }
        }
        let mut value = self.load()?;
        if !edit(
            value
                .as_object_mut()
                .expect("load validates the configuration object"),
        )? {
            return Ok(value);
        }
        self.backup_original()?;
        atomic_json_cancellable(&self.path, &value, cancelled)?;
        Ok(value)
    }

    fn backup_original(&self) -> io::Result<()> {
        if self.path.exists() && !self.backup_taken.load(Ordering::Acquire) {
            let parent = self.path.parent().unwrap();
            let backup = parent.join("backups");
            fs::create_dir_all(&backup)?;
            let bytes = fs::read(&self.path)?;
            let file = backup.join(format!(
                "config.before-rust-3.0-{}.json",
                Uuid::new_v4().simple()
            ));
            let mut output = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(file)?;
            output.write_all(&bytes)?;
            output.sync_all()?;
            self.backup_taken.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn provider_path(&self, filename: &Value) -> io::Result<PathBuf> {
        let filename = filename
            .as_str()
            .ok_or_else(|| io::Error::other("Provider profile filename must be text."))?;
        if !filename.ends_with(".json")
            || filename.contains(['/', '\\', ':'])
            || filename.starts_with('.')
        {
            return Err(io::Error::other("Invalid provider profile filename."));
        }
        Ok(self.path.parent().unwrap().join("Providers").join(filename))
    }

    pub(crate) fn update_provider(
        &self,
        source: &str,
        activate: bool,
        edit: impl FnOnce(&mut Value) -> io::Result<()>,
    ) -> io::Result<Value> {
        let name = match source {
            "modelscope" => "ModelScope",
            "nvidia" => "NVIDIA",
            "opencode" => "OpenCode",
            "codex" => "Codex",
            "aihubmix" => "AIhubMix",
            "agnes" => "Agnes",
            "sensenova" => "SenseNova",
            "gemini" => "Gemini",
            _ => return Err(io::Error::other("Unsupported provider configuration.")),
        };
        let mut selected = Value::Null;
        self.update_if(|root| {
            let apply = |section: &mut Value| {
                if section.is_null() {
                    *section = json!({});
                }
                if !section.is_object() {
                    return Err(io::Error::other(format!("Invalid {name} configuration.")));
                }
                let previous = section.clone();
                edit(section)?;
                selected = section.clone();
                Ok(previous != *section)
            };
            let changed = if let Some(file) = root
                .get("provider_files")
                .and_then(|files| files.get(source))
            {
                Self::at(self.provider_path(file)?).update_if(|profile| {
                    if profile.get("provider_id").and_then(Value::as_str) != Some(source) {
                        return Err(io::Error::other("Provider profile identity mismatch."));
                    }
                    apply(profile.entry("chat").or_insert_with(|| json!({})))
                })?;
                false
            } else {
                apply(root.entry(source).or_insert_with(|| json!({})))?
            };
            let switched =
                activate && root.get("active_model_source").and_then(Value::as_str) != Some(source);
            if switched {
                root.insert("active_model_source".into(), json!(source));
            }
            Ok(changed || switched)
        })?;
        Ok(selected)
    }

    pub(crate) fn activate_provider(
        &self,
        source: &str,
        edit: impl FnOnce(&mut Value) -> io::Result<()>,
        prepare: impl FnOnce(&Value) -> io::Result<usize>,
    ) -> io::Result<Value> {
        let name = match source {
            "modelscope" => "ModelScope",
            "nvidia" => "NVIDIA",
            "opencode" => "OpenCode",
            "codex" => "Codex",
            "aihubmix" => "AIhubMix",
            "agnes" => "Agnes",
            "sensenova" => "SenseNova",
            "gemini" => "Gemini",
            _ => return Err(io::Error::other("Unsupported provider configuration.")),
        };
        let mut selected = Value::Null;
        let mut frozen = None;
        let result = self.update_if(|root| {
            let provider = root
                .get("provider_files")
                .and_then(|files| files.get(source))
                .map(|file| self.provider_path(file).map(Self::at))
                .transpose()?;
            let previous = if let Some(store) = &provider {
                let profile = store.load()?;
                if profile["provider_id"] != source {
                    return Err(io::Error::other("Provider profile identity mismatch."));
                }
                profile.get("chat").cloned().unwrap_or_else(|| json!({}))
            } else {
                root.get(source).cloned().unwrap_or_else(|| json!({}))
            };
            selected = previous.clone();
            if selected.is_null() {
                selected = json!({});
            }
            if !selected.is_object() {
                return Err(io::Error::other(format!("Invalid {name} configuration.")));
            }
            // Validate the requested target before backing up or importing any session.
            edit(&mut selected)?;
            let effective = self.effective_from_value(Value::Object(root.clone()))?;
            self.backup_original()?;
            frozen = Some(prepare(&effective)?);
            let changed = if let Some(store) = &provider {
                store
                    .update_if(|profile| {
                        if profile.get("provider_id").and_then(Value::as_str) != Some(source)
                            || profile.get("chat").cloned().unwrap_or_else(|| json!({})) != previous
                        {
                            return Err(io::Error::other(format!(
                                "{name} configuration changed during activation; retry."
                            )));
                        }
                        if previous == selected {
                            return Ok(false);
                        }
                        profile.insert("chat".into(), selected.clone());
                        Ok(true)
                    })
                    .map_err(|error| {
                        io::Error::new(
                            error.kind(),
                            format!(
                                "Could not update {name} provider at {}: {error}",
                                store.path.display()
                            ),
                        )
                    })?;
                false
            } else if previous != selected {
                root.insert(source.into(), selected.clone());
                true
            } else {
                false
            };
            let switched = root.get("active_model_source").and_then(Value::as_str) != Some(source);
            if switched {
                root.insert("active_model_source".into(), json!(source));
            }
            Ok(changed || switched)
        });
        if let Err(error) = result {
            return Err(if let Some(count) = frozen {
                io::Error::other(format!(
                    "{name} activation failed after freezing {count} conversations; configuration write did not complete at {}: {error}. Already frozen conversations remain saved; retry is safe.",
                    self.path.display()
                ))
            } else {
                error
            });
        }
        Ok(selected)
    }

    pub fn update_standard_models(
        &self,
        edit: impl FnOnce(&mut Vec<Value>, &mut usize) -> io::Result<()>,
    ) -> io::Result<()> {
        self.update(|root| {
            let mut active = root
                .get("active_model_index")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let apply = |fields: &mut Map<String, Value>, active: &mut usize| {
                let items = fields
                    .entry("models")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .ok_or_else(|| io::Error::other("Models must be an array."))?;
                crate::models::fill_profile_ids(items);
                edit(items, active)
            };
            if let Some(file) = root
                .get("provider_files")
                .and_then(|files| files.get("standard"))
            {
                let store = Self::at(self.provider_path(file)?);
                let revision = Uuid::new_v4().simple().to_string();
                store.update(|profile| {
                    if profile.get("provider_id") != Some(&json!("standard"))
                        || !profile.get("models").is_some_and(Value::is_array)
                    {
                        return Err(io::Error::other("Invalid standard provider inventory."));
                    }
                    if let Some(saved) = pending_standard_index(root, profile) {
                        active = saved;
                    }
                    apply(profile, &mut active)?;
                    // The inventory and its index must survive a process exit between file replacements.
                    profile.insert("active_model_index".into(), json!(active));
                    profile.insert("selection_revision".into(), json!(revision));
                    Ok(())
                })?;
                root.insert("standard_selection_revision".into(), json!(revision));
            } else {
                apply(root, &mut active)?;
            }
            root.insert("active_model_index".into(), json!(active));
            Ok(())
        })?;
        Ok(())
    }

    pub fn effective(&self) -> io::Result<Value> {
        self.effective_from_value(self.load()?)
    }

    pub(crate) fn effective_with_custom(&self, legacy_root: &Path) -> io::Result<Value> {
        let custom = crate::custom_providers::storage::snapshot(&self.path, legacy_root)?
            .effective
            .get("custom_providers")
            .cloned();
        let mut effective = self.effective()?;
        if let Some(custom) = custom {
            effective["custom_providers"] = custom;
        } else if let Some(root) = effective.as_object_mut() {
            root.remove("custom_providers");
            root.remove("customProviders");
        }
        Ok(effective)
    }

    fn effective_from_value(&self, mut value: Value) -> io::Result<Value> {
        let fields = value
            .as_object_mut()
            .expect("load validates the configuration object");
        fields
            .entry("thinking_tool")
            .or_insert_with(|| json!(false));
        fields
            .entry("api_compatibility")
            .or_insert_with(|| json!(false));
        fields
            .entry("thinking_output_style")
            .or_insert_with(|| json!("full"));
        let files = value
            .get("provider_files")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (source, filename) in files {
            let path = self.provider_path(&filename)?;
            let bytes = fs::read(path)?;
            let profile: Value =
                serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
            if profile["provider_id"] != source {
                return Err(io::Error::other("Provider profile identity mismatch."));
            }
            if source == "standard" {
                if !profile["models"].is_array() {
                    return Err(io::Error::other("Provider inventory must be an array."));
                }
                value["models"] = profile["models"].clone();
                if let Some(index) =
                    pending_standard_index(value.as_object().unwrap(), profile.as_object().unwrap())
                {
                    value["active_model_index"] = json!(index);
                    value["standard_selection_revision"] = profile["selection_revision"].clone();
                }
            } else if let Some(chat) = profile.get("chat") {
                value[&source] = chat.clone();
            }
        }
        if let Some(items) = value["models"].as_array_mut() {
            crate::models::fill_profile_ids(items);
        }
        for source in ["modelscope", "nvidia", "opencode"] {
            if !value[source].is_null() && !value[source].is_object() {
                return Err(io::Error::other(format!("Invalid {source} configuration.")));
            }
        }
        Ok(value)
    }
}

include!("config_custom.rs");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experimental_settings_start_disabled_with_full_public_summary_style() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path());
        let defaults = store.load().unwrap();
        assert_eq!(defaults["thinking_tool"], false);
        assert_eq!(defaults["api_compatibility"], false);
        assert_eq!(defaults["thinking_output_style"], "full");
        assert!(
            !store.path.exists(),
            "Reading defaults must not create configuration"
        );
    }

    #[test]
    fn legacy_effective_experimental_defaults_do_not_rewrite_stored_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path());
        let legacy = json!({"models":[],"mode":"reverie","preserved":"  原文😀\r\n  "});
        atomic_json(&store.path, &legacy).unwrap();
        let bytes = fs::read(&store.path).unwrap();
        let effective = store.effective().unwrap();
        assert_eq!(effective["thinking_tool"], false);
        assert_eq!(effective["api_compatibility"], false);
        assert_eq!(effective["thinking_output_style"], "full");
        assert_eq!(store.load().unwrap(), legacy);
        assert_eq!(fs::read(&store.path).unwrap(), bytes);
    }

    #[test]
    fn modelscope_freeze_activation_validates_before_preparing_and_uses_locked_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        let root = json!({"active_model_source":"standard","active_model_index":0,
            "models":[{"model":"before","profile_id":"preserved-profile"}],"modelscope":{"selected_model_id":"old"}});
        atomic_json(&store.path, &root).unwrap();
        assert!(
            store
                .activate_provider(
                    "modelscope",
                    |_| Err(io::Error::other("invalid target")),
                    |_| panic!("must not prepare invalid selection")
                )
                .is_err()
        );
        assert!(!store.path.parent().unwrap().join("backups").exists());
        let before = fs::read(&store.path).unwrap();
        store
            .activate_provider(
                "modelscope",
                |section| {
                    section["selected_model_id"] = json!("new");
                    Ok(())
                },
                |effective| {
                    assert_eq!(effective["active_model_source"], "standard");
                    assert_eq!(
                        crate::models::capture(effective)["model_ref"]["profile_id"],
                        "preserved-profile"
                    );
                    let backups = fs::read_dir(store.path.parent().unwrap().join("backups"))?
                        .collect::<io::Result<Vec<_>>>()?;
                    assert_eq!(backups.len(), 1);
                    assert_eq!(fs::read(backups[0].path())?, before);
                    assert_eq!(store.load()?["active_model_source"], "standard");
                    Ok(0)
                },
            )
            .unwrap();
        assert_eq!(store.load().unwrap()["active_model_source"], "modelscope");
    }

    #[test]
    fn modelscope_freeze_preparation_failure_keeps_inline_and_split_defaults() {
        for split in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = ConfigStore::new(dir.path());
            let mut root = json!({"active_model_source":"standard","models":[],"modelscope":{"selected_model_id":"before"}});
            let profile = store
                .path
                .parent()
                .unwrap()
                .join("Providers/modelscope.json");
            if split {
                root.as_object_mut().unwrap().remove("modelscope");
                root["provider_files"] = json!({"modelscope":"modelscope.json"});
                atomic_json(&profile,&json!({"provider_id":"modelscope","chat":{"selected_model_id":"before"},"private":"keep"})).unwrap();
            }
            atomic_json(&store.path, &root).unwrap();
            let original = fs::read(&store.path).unwrap();
            let original_profile = split.then(|| fs::read(&profile).unwrap());
            let result = store.activate_provider(
                "modelscope",
                |section| {
                    section["selected_model_id"] = json!("after");
                    Ok(())
                },
                |_| Err(io::Error::other("freeze failed after earlier saved work")),
            );
            assert!(result.is_err());
            assert_eq!(fs::read(&store.path).unwrap(), original);
            if let Some(before) = original_profile {
                assert_eq!(fs::read(&profile).unwrap(), before);
            }
        }
    }

    #[test]
    fn modelscope_freeze_configuration_backup_failure_stops_preparation() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        atomic_json(
            &store.path,
            &json!({"models":[],"active_model_source":"standard","modelscope":{}}),
        )
        .unwrap();
        let before = fs::read(&store.path).unwrap();
        fs::write(
            store.path.parent().unwrap().join("backups"),
            b"block backup",
        )
        .unwrap();
        assert!(
            store
                .activate_provider(
                    "modelscope",
                    |section| {
                        section["selected_model_id"] = json!("new");
                        Ok(())
                    },
                    |_| panic!("backup must precede preparation")
                )
                .is_err()
        );
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }

    #[test]
    fn modelscope_freeze_split_write_error_reports_provider_path() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        let profile = store
            .path
            .parent()
            .unwrap()
            .join("Providers")
            .join("modelscope.json");
        atomic_json(
            &profile,
            &json!({"provider_id":"modelscope","chat":{"selected_model_id":"before"}}),
        )
        .unwrap();
        atomic_json(
            &store.path,
            &json!({"active_model_source":"standard","models":[],
                "provider_files":{"modelscope":"modelscope.json"}}),
        )
        .unwrap();
        let original = fs::read(&store.path).unwrap();
        let original_profile = fs::read(&profile).unwrap();
        fs::write(profile.parent().unwrap().join("backups"), b"block backup").unwrap();
        let error = store
            .activate_provider(
                "modelscope",
                |section| {
                    section["selected_model_id"] = json!("after");
                    Ok(())
                },
                |_| Ok(3),
            )
            .unwrap_err()
            .to_string();
        assert!(error.contains("freezing 3 conversations"), "{error}");
        assert!(error.contains(&profile.display().to_string()), "{error}");
        assert!(error.contains(&store.path.display().to_string()), "{error}");
        assert_eq!(fs::read(&store.path).unwrap(), original);
        assert_eq!(fs::read(&profile).unwrap(), original_profile);
    }

    #[test]
    fn split_inventory_recovers_its_index_until_the_main_file_is_committed() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        let mut root = json!({"active_model_index":0, "standard_selection_revision":"old", "provider_files":{"standard":"manual.json"}});
        atomic_json(&store.path, &root).unwrap();
        atomic_json(
            &store.provider_path(&json!("manual.json")).unwrap(),
            &json!({
                "provider_id":"standard", "models":[{"model":"one"},{"model":"two"}],
                "active_model_index":1, "selection_revision":"new"
            }),
        )
        .unwrap();
        assert_eq!(store.effective().unwrap()["active_model_index"], 1);
        root["standard_selection_revision"] = json!("new");
        atomic_json(&store.path, &root).unwrap();
        assert_eq!(store.effective().unwrap()["active_model_index"], 0);
    }

    #[test]
    fn updates_preserve_unknown_configuration_and_backup_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        let before = json!({"models":[], "extension_private":{"token":"keep locally", "nested":["中文", "😀"]}});
        atomic_json(&store.path, &before).unwrap();
        let original = fs::read(&store.path).unwrap();
        let updated = store
            .update(|fields| {
                fields.insert("mode".into(), json!("writer"));
                Ok(())
            })
            .unwrap();
        assert_eq!(updated["extension_private"], before["extension_private"]);
        let backup = fs::read_dir(dir.path().join(".reverie/backups"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read(backup).unwrap(), original);
        assert_eq!(store.load().unwrap()["mode"], "writer");
    }

    #[test]
    fn failed_edits_leave_the_existing_configuration_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path());
        atomic_json(&store.path, &json!({"mode":"reverie"})).unwrap();
        let before = fs::read(&store.path).unwrap();
        assert!(
            store
                .update(|fields| {
                    fields.insert("mode".into(), json!("gamer"));
                    Err(io::Error::other("reject invalid setting"))
                })
                .is_err()
        );
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }

    #[cfg(windows)]
    #[test]
    fn atomic_replacement_handles_a_long_windows_configuration_path() {
        let dir = tempfile::tempdir().unwrap();
        let parent = canonical_project(dir.path())
            .unwrap()
            .join("project".repeat(15))
            .join("storage".repeat(15))
            .join("Providers");
        fs::create_dir_all(&parent).unwrap();
        let path = parent.join("modelscope.json");
        assert!(path.as_os_str().len() > 260);
        atomic_json(&path, &json!({"revision":1})).unwrap();
        atomic_json(&path, &json!({"revision":2,"private":"保留 😀"})).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
            json!({"revision":2,"private":"保留 😀"})
        );
        assert_eq!(fs::read_dir(parent).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn atomic_replacement_survives_a_short_lived_windows_reader() {
        use std::{os::windows::fs::OpenOptionsExt, thread, time::Duration};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        atomic_json(&path, &json!({"revision":1})).unwrap();
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let finish = thread::spawn(move || {
            thread::sleep(Duration::from_millis(90));
            drop(reader);
        });
        let result = atomic_json(&path, &json!({"revision":2}));
        finish.join().unwrap();
        result.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap(),
            json!({"revision":2})
        );
    }
}
