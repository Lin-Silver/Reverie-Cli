use super::{
    field, hydrate, invalid, project_record, project_section, read_profile, reject_profile_links,
    slug, validate_profile_filename,
};
use crate::config::{ConfigStore, atomic_json, atomic_json_cancellable};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub(crate) struct Snapshot {
    pub(crate) effective: Value,
    index: PathBuf,
    legacy: PathBuf,
    raw: Value,
    section_key: String,
    sources: Vec<Original>,
    entries: Vec<Entry>,
}

#[derive(Debug)]
pub(crate) struct Written {
    pub(crate) effective: Value,
    pub(crate) manifest: PathBuf,
}

#[derive(Debug)]
struct Original {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
}

#[derive(Debug)]
struct Entry {
    id: String,
    raw_ref: Value,
    flat: Value,
    existing_l2: Option<PathBuf>,
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn json_bytes(value: &Value) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn read_json(path: &Path) -> io::Result<Value> {
    let bytes = fs::read(path)?;
    let value: Value =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
    if !value.is_object() {
        return Err(invalid("Custom storage document must be an object"));
    }
    Ok(value)
}

fn conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "Custom provider original changed; reload and retry",
    )
}

pub(crate) fn guard_directory(path: &Path) -> io::Result<()> {
    let mut existing = path;
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| invalid("Storage directory has no existing parent"))?;
    }
    reject_profile_links(existing)
}

pub(crate) fn guard_write_scope(index: &Path) -> io::Result<()> {
    guard_directory(
        index
            .parent()
            .ok_or_else(|| invalid("Index parent missing"))?,
    )?;
    let lock = index.parent().unwrap().join("config.lock");
    if fs::symlink_metadata(&lock).is_ok() {
        reject_profile_links(&lock)?;
    }
    Ok(())
}

fn check_cancelled(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Custom provider write cancelled before commit",
        ))
    } else {
        Ok(())
    }
}

fn ensure_unchanged(sources: &[Original]) -> io::Result<()> {
    for source in sources {
        match &source.bytes {
            Some(bytes) => {
                reject_profile_links(&source.path)?;
                if fs::read(&source.path)? != *bytes {
                    return Err(conflict());
                }
            }
            None => match fs::symlink_metadata(&source.path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Ok(_) => return Err(conflict()),
                Err(error) => return Err(error),
            },
        }
    }
    Ok(())
}

fn pending_manifest(index: &Path) -> io::Result<Option<PathBuf>> {
    let directory = index
        .parent()
        .ok_or_else(|| invalid("Index parent is missing"))?
        .join("backups");
    if !directory.is_dir() {
        return Ok(None);
    }
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("custom-transaction-") && name.ends_with(".json"))
        {
            reject_profile_links(&path)?;
            let value = read_json(&path)?;
            if value["index"].as_str() == index.to_str()
                && !matches!(value["phase"].as_str(), Some("completed" | "restored"))
            {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

fn capture(path: &Path) -> io::Result<Original> {
    reject_profile_links(path)?;
    if !fs::metadata(path)?.is_file() {
        return Err(invalid("Custom storage input must be a file"));
    }
    Ok(Original {
        path: path.to_path_buf(),
        bytes: Some(fs::read(path)?),
    })
}

fn capture_index(path: &Path) -> io::Result<Original> {
    match fs::symlink_metadata(path) {
        Ok(_) => capture(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Original {
            path: path.to_path_buf(),
            bytes: None,
        }),
        Err(error) => Err(error),
    }
}

pub(crate) fn snapshot(index: &Path, legacy: &Path) -> io::Result<Snapshot> {
    if let Some(path) = pending_manifest(index)? {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            format!(
                "Custom provider transaction pending at {}; retry or restore it first",
                path.display()
            ),
        ));
    }
    snapshot_inner(index, legacy)
}

fn snapshot_inner(index: &Path, legacy: &Path) -> io::Result<Snapshot> {
    let original = capture_index(index)?;
    let raw: Value = if let Some(bytes) = &original.bytes {
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))?
    } else {
        ConfigStore::at(index.to_path_buf()).load()?
    };
    if !raw.is_object() {
        return Err(invalid("Custom index must be an object"));
    }
    let key = if raw.get("custom_providers").is_some() {
        "custom_providers"
    } else if raw.get("customProviders").is_some() {
        "customProviders"
    } else {
        "custom_providers"
    };
    let section = raw.get(key).cloned().unwrap_or_else(|| json!({}));
    project_section(&section)?;
    let raw_rows: Vec<Value> = match section.get("providers") {
        None => Vec::new(),
        Some(Value::Array(rows)) => rows.clone(),
        Some(Value::Object(rows)) => rows
            .iter()
            .map(|(key, row)| {
                let mut row = row.clone();
                if field(&row, "id").is_empty() {
                    row["id"] = json!(key);
                }
                row
            })
            .collect(),
        _ => return Err(invalid("Custom provider list is malformed")),
    };
    let profiles = index
        .parent()
        .ok_or_else(|| invalid("Index parent missing"))?
        .join("Providers");
    let mut sources = vec![original];
    let mut entries = Vec::new();
    let mut owned = HashSet::new();
    for raw_ref in raw_rows {
        let effective = project_record(&raw_ref)?;
        let id = field(&effective, "id").to_owned();
        let mut flat = raw_ref.clone();
        let mut existing_l2 = None;
        if let Some(reference) = raw_ref.get("profile") {
            let profile = read_profile(&profiles, reference, &id)?;
            let path = profiles.join(reference.as_str().unwrap());
            if !owned.insert(caseless::default_case_fold_str(&path.to_string_lossy())) {
                return Err(invalid(
                    "Custom profile is referenced by multiple providers",
                ));
            }
            sources.push(capture(&path)?);
            flat = profile;
            // Storage references in the profile are unknown profile metadata, never index ownership.
            existing_l2 = Some(path);
        } else if let Some(reference) = raw_ref.get("catalog_profile") {
            let inventory = read_profile(legacy, reference, &id)?;
            let path = legacy.join(reference.as_str().unwrap());
            if !owned.insert(caseless::default_case_fold_str(&path.to_string_lossy())) {
                return Err(invalid(
                    "Custom inventory is referenced by multiple providers",
                ));
            }
            sources.push(capture(&path)?);
            flat["models"] = inventory["models"].clone();
            flat["model_context_limits"] = inventory
                .get("model_context_limits")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if let Some(connection) = inventory.get("connection_key") {
                if !flat["model_catalog"].is_object() {
                    flat["model_catalog"] = json!({});
                }
                flat["model_catalog"]["connection_key"] = connection.clone();
            }
        }
        if existing_l2.is_none() || flat.get("id").is_some() {
            flat["id"] = json!(id);
        }
        flat["provider_id"] = json!(id);
        if !flat["models"].is_array() {
            flat["models"] = json!([]);
        }
        entries.push(Entry {
            id,
            raw_ref,
            flat,
            existing_l2,
        });
    }
    let mut effective = raw.clone();
    hydrate(index, legacy, &mut effective)?;
    ensure_unchanged(&sources)?;
    Ok(Snapshot {
        effective,
        index: index.to_path_buf(),
        legacy: legacy.to_path_buf(),
        raw,
        section_key: key.to_owned(),
        sources,
        entries,
    })
}

fn chosen_filename(name: &str, id: &str, used: &mut HashSet<String>) -> io::Result<String> {
    let mut stem: String = name
        .chars()
        .map(|letter| {
            if letter.is_control() || "<>:\"/\\|?*".contains(letter) {
                '_'
            } else {
                letter
            }
        })
        .collect::<String>()
        .trim()
        .trim_end_matches([' ', '.'])
        .chars()
        .take(80)
        .collect();
    stem.truncate(stem.trim_end_matches([' ', '.']).len());
    if stem.is_empty() {
        stem = id.to_owned();
    }
    if validate_profile_filename(&format!("{stem}.json")).is_err() {
        stem.insert(0, '_');
    }
    let mut sequence = 0;
    loop {
        let candidate = if sequence == 0 {
            format!("{stem}.json")
        } else if sequence == 1 {
            format!("{stem}-{id}.json")
        } else {
            format!("{stem}-{id}-{sequence}.json")
        };
        validate_profile_filename(&candidate)?;
        if used.insert(caseless::default_case_fold_str(&candidate)) {
            return Ok(candidate);
        }
        sequence += 1;
    }
}

fn build_plan(
    snapshot: &Snapshot,
    records: &[Value],
    activate_provider: Option<&str>,
) -> io::Result<Value> {
    let index = &snapshot.index;
    let profiles = index.parent().unwrap().join("Providers");
    let mut used = HashSet::new();
    for name in [
        "Manual Models.json",
        "ModelScope.json",
        "NVIDIA.json",
        "OpenCode.json",
        "Pollinations.json",
        "Gemini.json",
        "Codex.json",
        "Agnes.json",
        "AiHubMix.json",
        "SenseNova.json",
    ] {
        used.insert(name.to_lowercase());
    }
    if profiles.exists() {
        reject_profile_links(&profiles)?;
        for file in fs::read_dir(&profiles)? {
            used.insert(caseless::default_case_fold_str(
                &file?.file_name().to_string_lossy(),
            ));
        }
    }
    for entry in &snapshot.entries {
        if let Some(path) = &entry.existing_l2 {
            used.insert(caseless::default_case_fold_str(
                &path.file_name().unwrap().to_string_lossy(),
            ));
        }
    }
    let mut refs = Vec::new();
    let mut outputs = Vec::new();
    for edited in records {
        let id = field(edited, "id");
        let added = Entry {
            id: id.to_owned(),
            raw_ref: json!({}),
            flat: edited.clone(),
            existing_l2: None,
        };
        let entry = snapshot
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .unwrap_or(&added);
        let mut flat = entry.flat.clone();
        if let Some(before) = snapshot.effective["custom_providers"]["providers"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| field(row, "id") == id))
        {
            let previous = before.as_object().unwrap();
            let changed = edited.as_object().unwrap();
            for key in previous
                .keys()
                .chain(changed.keys())
                .collect::<HashSet<_>>()
            {
                if previous.get(key) != changed.get(key) {
                    if let Some(value) = changed.get(key) {
                        flat[key] = value.clone();
                    } else {
                        flat.as_object_mut().unwrap().remove(key);
                    }
                }
            }
        }
        let path = if let Some(path) = &entry.existing_l2 {
            path.clone()
        } else {
            let display = field(&flat, "name");
            profiles.join(chosen_filename(
                if display.is_empty() {
                    &entry.id
                } else {
                    display
                },
                &entry.id,
                &mut used,
            )?)
        };
        if entry.existing_l2.is_none() || flat.get("id").is_some() {
            flat["id"] = json!(entry.id);
        }
        flat["provider_id"] = json!(entry.id);
        let mut reference = if entry.existing_l2.is_some() {
            entry.raw_ref.clone()
        } else {
            json!({})
        };
        reference["id"] = json!(entry.id);
        reference["profile"] = json!(path.file_name().unwrap().to_string_lossy());
        if entry.existing_l2.is_none() {
            reference.as_object_mut().unwrap().remove("catalog_profile");
        }
        refs.push(reference);
        let before_source = snapshot.sources.iter().find(|source| source.path == path);
        let unchanged = before_source
            .and_then(|source| source.bytes.as_ref())
            .and_then(|bytes| {
                serde_json::from_slice::<Value>(
                    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes),
                )
                .ok()
            })
            .as_ref()
            == Some(&flat);
        if !unchanged {
            outputs.push(json!({"path":path,"provider_id":entry.id,"after":flat,"after_sha256":digest(&json_bytes(&flat)?),"before_sha256":before_source.and_then(|source|source.bytes.as_ref().map(|bytes|digest(bytes)))}));
        }
    }
    let mut after_index = snapshot.raw.clone();
    if after_index.get(&snapshot.section_key).is_none() {
        after_index[&snapshot.section_key] = json!({});
    }
    after_index[&snapshot.section_key]["providers"] = json!(refs);
    if let Some(provider) = activate_provider {
        after_index[&snapshot.section_key]["active_provider_id"] = json!(provider);
        after_index["active_model_source"] = json!("custom");
    }
    let active = field(&after_index[&snapshot.section_key], "active_provider_id");
    if !active.is_empty() && !records.iter().any(|row| field(row, "id") == active) {
        after_index[&snapshot.section_key]["active_provider_id"] = json!("");
    }
    let index_changed = after_index != snapshot.raw;
    let originals: Vec<Value> = snapshot
        .sources
        .iter()
        .map(|source| json!({"target":source.path,"before_sha256":source.bytes.as_ref().map(|bytes|digest(bytes))}))
        .collect();
    Ok(
        json!({"schema":2,"index":index,"legacy_root":snapshot.legacy,"phase":"prepared","backups":[],"originals":originals,
        "outputs":outputs,"after_index":after_index,"after_index_sha256":if index_changed{digest(&json_bytes(&after_index)?)}else{snapshot.sources[0].bytes.as_ref().map(|bytes|digest(bytes)).unwrap_or_default()},"index_changed":index_changed}),
    )
}

fn ensure_outputs_current(plan: &Value, allow_after: bool) -> io::Result<()> {
    for output in plan["outputs"]
        .as_array()
        .ok_or_else(|| invalid("Transaction outputs missing"))?
    {
        let path = Path::new(
            output["path"]
                .as_str()
                .ok_or_else(|| invalid("Invalid transaction target"))?,
        );
        let current = match fs::symlink_metadata(path) {
            Ok(_) => {
                reject_profile_links(path)?;
                Some(digest(&fs::read(path)?))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let before = output["before_sha256"].as_str();
        if current.as_deref() != before
            && !(allow_after && current.as_deref() == output["after_sha256"].as_str())
        {
            return Err(conflict());
        }
    }
    Ok(())
}

pub(crate) fn update_cancellable(
    store: &ConfigStore,
    snapshot: &Snapshot,
    selected: &str,
    edit: impl FnOnce(&mut Value) -> io::Result<()>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Written> {
    let mut records = snapshot.effective["custom_providers"]["providers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let selected = slug(selected);
    let target = records
        .iter_mut()
        .find(|row| field(row, "id") == selected)
        .ok_or_else(|| invalid("Custom provider not found"))?;
    let before = target.clone();
    edit(target)?;
    if !target.is_object() {
        return Err(invalid("Custom provider edit must preserve a record"));
    }
    for key in ["id", "provider_id", "profile", "catalog_profile"] {
        if before.get(key) != target.get(key) {
            return Err(invalid(
                "Custom provider edit cannot change storage identity",
            ));
        }
    }
    project_record(target)?;
    save_records(store, snapshot, &records, None, cancelled)
}

#[cfg(test)]
pub(crate) fn add(
    store: &ConfigStore,
    snapshot: &Snapshot,
    payload: &Value,
) -> io::Result<Written> {
    let section = snapshot
        .effective
        .get("custom_providers")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let created = super::create(&section, payload)?;
    let mut records = section["providers"].as_array().cloned().unwrap_or_default();
    records.push(created);
    save_records(store, snapshot, &records, None, &|| false)
}

#[cfg(test)]
pub(crate) fn delete(
    store: &ConfigStore,
    snapshot: &Snapshot,
    selected: &str,
) -> io::Result<Written> {
    let selected = slug(selected);
    let records = snapshot.effective["custom_providers"]["providers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !records.iter().any(|row| field(row, "id") == selected) {
        return Err(invalid("Custom provider not found"));
    }
    let kept: Vec<_> = records
        .into_iter()
        .filter(|row| field(row, "id") != selected)
        .collect();
    save_records(store, snapshot, &kept, None, &|| false)
}

pub(crate) fn save_records(
    store: &ConfigStore,
    snapshot: &Snapshot,
    records: &[Value],
    activate_provider: Option<&str>,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Written> {
    check_cancelled(cancelled)?;
    if store.path != snapshot.index {
        return Err(invalid("Custom snapshot belongs to another scope"));
    }
    if pending_manifest(&store.path)?.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Custom provider transaction pending; retry or restore first",
        ));
    }
    ensure_unchanged(&snapshot.sources)?;
    let mut plan = build_plan(snapshot, records, activate_provider)?;
    if plan["outputs"].as_array().unwrap().is_empty() && !plan["index_changed"].as_bool().unwrap() {
        return Ok(Written {
            effective: snapshot.effective.clone(),
            manifest: PathBuf::new(),
        });
    }
    ensure_outputs_current(&plan, false)?;
    let mut backups = Vec::new();
    for source in &snapshot.sources {
        let Some(original) = &source.bytes else {
            continue;
        };
        check_cancelled(cancelled)?;
        let backup = ConfigStore::custom_backup_original_path(&source.path)?;
        let bytes = fs::read(&backup)?;
        if bytes != *original {
            return Err(conflict());
        }
        backups.push(json!({"target":source.path,"path":backup,"before_sha256":digest(&bytes)}));
    }
    ensure_unchanged(&snapshot.sources)?;
    plan["backups"] = json!(backups);
    let manifest = store.path.parent().unwrap().join("backups").join(format!(
        "custom-transaction-{}.json",
        uuid::Uuid::new_v4().simple()
    ));
    atomic_json(&manifest, &plan)?;
    commit_plan(store, &snapshot.legacy, &manifest, plan, cancelled)
}

pub(crate) fn select(
    store: &ConfigStore,
    snapshot: &Snapshot,
    provider_id: &str,
    model_id: &str,
    context: Option<u64>,
    reasoning: Option<&str>,
) -> io::Result<Written> {
    let mut records = snapshot.effective["custom_providers"]["providers"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut providers: Vec<_> = records
        .iter_mut()
        .filter(|provider| field(provider, "id") == provider_id)
        .collect();
    let [provider] = providers.as_mut_slice() else {
        return Err(invalid(
            "Custom provider selection is unavailable or ambiguous",
        ));
    };
    let provider = &mut **provider;
    super::views::choose(provider, model_id, context, reasoning)?;
    save_records(store, snapshot, &records, Some(provider_id), &|| false)
}

fn check_original_states(plan: &Value, allow_after: bool) -> io::Result<()> {
    let index = Path::new(
        plan["index"]
            .as_str()
            .ok_or_else(|| invalid("Invalid transaction index"))?,
    );
    for original in plan["originals"]
        .as_array()
        .ok_or_else(|| invalid("Original state list missing"))?
    {
        let path = Path::new(
            original["target"]
                .as_str()
                .ok_or_else(|| invalid("Invalid original path"))?,
        );
        guard_directory(
            path.parent()
                .ok_or_else(|| invalid("Original parent missing"))?,
        )?;
        if fs::symlink_metadata(path).is_ok() {
            reject_profile_links(path)?;
        }
        let current = match fs::read(path) {
            Ok(bytes) => Some(digest(&bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let after = if path == index {
            plan["after_index_sha256"].as_str()
        } else {
            plan["outputs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|output| output["path"].as_str() == path.to_str())
                .and_then(|output| output["after_sha256"].as_str())
        };
        if current.as_deref() != original["before_sha256"].as_str()
            && !(allow_after && current.is_some() && current.as_deref() == after)
        {
            return Err(conflict());
        }
    }
    ensure_outputs_current(plan, allow_after)
}

fn commit_plan(
    store: &ConfigStore,
    legacy: &Path,
    manifest: &Path,
    mut plan: Value,
    cancelled: &impl Fn() -> bool,
) -> io::Result<Written> {
    check_original_states(&plan, true)?;
    let attempt: io::Result<()> = (|| {
        for output in plan["outputs"].as_array().unwrap() {
            check_cancelled(cancelled)?;
            let path = Path::new(output["path"].as_str().unwrap());
            if fs::read(path)
                .ok()
                .is_some_and(|bytes| digest(&bytes) == field(output, "after_sha256"))
            {
                continue;
            }
            guard_directory(path.parent().unwrap())?;
            atomic_json_cancellable(path, &output["after"], cancelled)?;
        }
        plan["phase"] = json!("profiles_committed");
        atomic_json(manifest, &plan)?;
        check_original_states(&plan, true)?;
        if plan["index_changed"].as_bool() == Some(true) {
            let current = match fs::read(&store.path) {
                Ok(bytes) => Some(digest(&bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if current.as_deref() != plan["after_index_sha256"].as_str() {
                atomic_json_cancellable(&store.path, &plan["after_index"], cancelled)?;
            }
        }
        plan["phase"] = json!("completed");
        atomic_json(manifest, &plan)?;
        Ok(())
    })();
    if let Err(error) = attempt {
        return Err(io::Error::new(
            error.kind(),
            format!(
                "Custom provider transaction pending at {}: {error}; checked retry or restore is required",
                manifest.display()
            ),
        ));
    }
    let effective = snapshot_inner(&store.path, legacy)?.effective;
    Ok(Written {
        effective,
        manifest: manifest.to_path_buf(),
    })
}

fn load_plan(store: &ConfigStore, legacy: &Path, manifest: &Path) -> io::Result<Value> {
    if manifest.parent()
        != store
            .path
            .parent()
            .map(|parent| parent.join("backups"))
            .as_deref()
        || !manifest
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("custom-transaction-") && name.ends_with(".json"))
    {
        return Err(invalid("Transaction receipt is outside this scope"));
    }
    reject_profile_links(manifest)?;
    let plan = read_json(manifest)?;
    if !matches!(plan["schema"].as_u64(), Some(1 | 2))
        || plan["index"].as_str() != store.path.to_str()
        || plan["legacy_root"].as_str() != legacy.to_str()
    {
        return Err(invalid("Transaction receipt identity mismatch"));
    }
    if !matches!(
        plan["phase"].as_str(),
        Some("prepared" | "profiles_committed" | "completed" | "restoring" | "restored")
    ) || !plan["after_index"].is_object()
        || !plan["index_changed"].is_boolean()
        || (plan["index_changed"].as_bool() == Some(true)
            && digest(&json_bytes(&plan["after_index"])?) != field(&plan, "after_index_sha256"))
    {
        return Err(invalid("Transaction phase or index digest is invalid"));
    }
    let profile_root = store.path.parent().unwrap().join("Providers");
    for output in plan["outputs"]
        .as_array()
        .ok_or_else(|| invalid("Missing transaction outputs"))?
    {
        let path = Path::new(
            output["path"]
                .as_str()
                .ok_or_else(|| invalid("Invalid transaction output path"))?,
        );
        if path.parent() != Some(profile_root.as_path()) {
            return Err(invalid("Transaction target is outside Providers"));
        }
        validate_profile_filename(
            path.file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| invalid("Invalid output filename"))?,
        )?;
        if digest(&json_bytes(&output["after"])?) != field(output, "after_sha256")
            || output["after"]["provider_id"] != output["provider_id"]
            || !output["after"]["models"].is_array()
        {
            return Err(invalid("Transaction output identity or digest mismatch"));
        }
    }
    let mut restored_targets = HashSet::new();
    let originals = plan["originals"]
        .as_array()
        .ok_or_else(|| invalid("Original version list missing"))?;
    let mut absent = 0;
    for original in originals {
        if original["before_sha256"].is_null() {
            if plan["schema"] != 2 || original["target"].as_str() != store.path.to_str() {
                return Err(invalid(
                    "Only a schema-2 absent index may lack an original-byte backup",
                ));
            }
            absent += 1;
        }
    }
    if absent > 1
        || !originals
            .iter()
            .any(|original| original["target"].as_str() == store.path.to_str())
    {
        return Err(invalid(
            "Transaction original index state is missing or duplicated",
        ));
    }
    for backup in plan["backups"]
        .as_array()
        .ok_or_else(|| invalid("Missing transaction backups"))?
    {
        let target = Path::new(
            backup["target"]
                .as_str()
                .ok_or_else(|| invalid("Invalid backup target"))?,
        );
        if target != store.path
            && target.parent() != Some(profile_root.as_path())
            && target.parent() != Some(legacy)
        {
            return Err(invalid("Backup target is outside its scope"));
        }
        if target != store.path {
            validate_profile_filename(
                target
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| invalid("Invalid backup target filename"))?,
            )?;
        }
        if !restored_targets.insert(target.to_path_buf()) {
            return Err(invalid("Duplicate backup target"));
        }
        let path = Path::new(
            backup["path"]
                .as_str()
                .ok_or_else(|| invalid("Invalid backup path"))?,
        );
        if path.parent()
            != target
                .parent()
                .map(|parent| parent.join("backups"))
                .as_deref()
        {
            return Err(invalid("Backup file is outside its owning directory"));
        }
        reject_profile_links(path)?;
        if digest(&fs::read(path)?) != field(backup, "before_sha256") {
            return Err(invalid("Original-byte backup digest mismatch"));
        }
        if !plan["originals"]
            .as_array()
            .ok_or_else(|| invalid("Original version list missing"))?
            .iter()
            .any(|original| {
                original["target"] == backup["target"]
                    && original["before_sha256"] == backup["before_sha256"]
            })
        {
            return Err(invalid("Backup does not match an original read version"));
        }
    }
    if (absent == 0 && !restored_targets.contains(&store.path))
        || (absent == 1 && restored_targets.contains(&store.path))
        || restored_targets.len() != originals.len() - absent
    {
        return Err(invalid("Transaction backup set is incomplete"));
    }
    Ok(plan)
}

pub(crate) fn retry(store: &ConfigStore, legacy: &Path, manifest: &Path) -> io::Result<Written> {
    let plan = load_plan(store, legacy, manifest)?;
    if plan["phase"] == "restored" {
        return Err(invalid("Restored transaction cannot be retried"));
    }
    commit_plan(store, legacy, manifest, plan, &|| false)
}

pub(crate) fn restore(store: &ConfigStore, legacy: &Path, manifest: &Path) -> io::Result<()> {
    let mut plan = load_plan(store, legacy, manifest)?;
    check_original_states(&plan, true)?;
    plan["phase"] = json!("restoring");
    atomic_json(manifest, &plan)?;
    let index = &store.path;
    for backup in plan["backups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|backup| backup["target"].as_str() != index.to_str())
    {
        restore_original_bytes(
            Path::new(backup["target"].as_str().unwrap()),
            &fs::read(backup["path"].as_str().unwrap())?,
        )?;
    }
    let backup = plan["backups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|backup| backup["target"].as_str() == index.to_str());
    if let Some(backup) = backup {
        restore_original_bytes(index, &fs::read(backup["path"].as_str().unwrap())?)?;
    } else {
        match fs::remove_file(index) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    plan["phase"] = json!("restored");
    atomic_json(manifest, &plan)?;
    snapshot_inner(index, legacy)?;
    Ok(())
}

fn restore_original_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Restore target parent missing"))?;
    fs::create_dir_all(parent)?;
    #[cfg(windows)]
    let absolute = fs::canonicalize(parent)?.join(
        path.file_name()
            .ok_or_else(|| invalid("Restore target name missing"))?,
    );
    #[cfg(windows)]
    let (parent, path) = (absolute.parent().unwrap(), absolute.as_path());
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    #[cfg(windows)]
    for ms in [10, 20, 40, 80, 160] {
        match file.persist(path) {
            Ok(_) => return Ok(()),
            Err(error) if matches!(error.error.raw_os_error(), Some(5 | 32 | 33)) => {
                file = error.file;
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            Err(error) => return Err(error.error),
        }
    }
    file.persist(path).map(|_| ()).map_err(|error| error.error)
}

#[cfg(test)]
mod writer_tests;
