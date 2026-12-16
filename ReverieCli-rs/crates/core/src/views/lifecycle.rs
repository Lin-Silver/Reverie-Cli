use super::{storage::*, *};
use serde_json::json;
use std::{collections::BTreeSet, io};

impl ViewStore {
    pub(super) fn latest_revision(&self, session: &str, view: &str) -> Result<u64> {
        let directory = self.directory(&view_path(session, view)?, false)?;
        let mut latest = 0;
        for entry in directory.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Ok(number) = name.parse::<u64>()
                && number > 0
                && number.to_string() == name
            {
                let kind = entry.file_type()?;
                if kind.is_symlink() {
                    return Err("View revision may not be a symbolic link.".into());
                }
                if kind.is_dir() {
                    revision(number)?;
                    latest = latest.max(number);
                }
            }
        }
        if latest == 0 {
            return Err("View has no committed revisions in this session.".into());
        }
        Ok(latest)
    }

    pub(super) fn visibility(&self, session: &str) -> Result<Option<Vec<(String, u64)>>> {
        identifier(session)?;
        let Some(value) = self.optional_json(
            &PathBuf::from(session).join("visibility.json"),
            MAX_VIEW_BUNDLE_BYTES,
        )?
        else {
            return Ok(None);
        };
        let items = value.as_array().ok_or("Invalid stored view visibility.")?;
        let mut result = Vec::new();
        for item in items {
            let pair = item
                .as_array()
                .filter(|pair| pair.len() == 2)
                .ok_or("Invalid stored view visibility entry.")?;
            let view = pair[0].as_str().ok_or("Invalid stored view identifier.")?;
            identifier(view)?;
            let number = pair[1].as_u64().ok_or("Invalid stored view revision.")?;
            revision(number)?;
            result.push((view.into(), number));
        }
        Ok(Some(result))
    }

    pub fn visible_revision(&self, session: &str, view: &str) -> Result<u64> {
        view_path(session, view)?;
        if let Some(visible) = self.visibility(session)? {
            return visible
                .iter()
                .filter(|(id, _)| id == view)
                .map(|(_, number)| *number)
                .max()
                .ok_or_else(|| "View revision is hidden by session rewind.".into());
        }
        self.latest_revision(session, view)
    }

    pub(super) fn show_committed(&self, manifest: &ViewManifest) -> Result<()> {
        if let Some(mut visible) = self.visibility(&manifest.session_id)? {
            visible.push((manifest.view_id.clone(), manifest.revision));
            // Finish visibility for an already published revision even if Stop arrives now.
            self.atomic_json_with_cancel(
                &PathBuf::from(&manifest.session_id).join("visibility.json"),
                &json!(visible),
                &CancellationToken::new(),
            )?;
        }
        Ok(())
    }

    /// Caller supplies the references from its authoritative restored history.
    pub fn restrict_visible(&self, session: &str, visible: &[(String, u64)]) -> Result<()> {
        identifier(session)?;
        let _lock = self.lock()?;
        let mut selected = BTreeSet::new();
        for (view, number) in visible {
            self.check_cancelled()?;
            self.raw_manifest(session, view, *number)?;
            selected.insert((view.clone(), *number));
        }
        self.atomic_json(
            &PathBuf::from(session).join("visibility.json"),
            &json!(selected),
        )
    }

    pub fn list_view_revisions(&self, session: &str) -> Result<Vec<(String, u64)>> {
        identifier(session)?;
        let directory = match self.directory(Path::new(session), false) {
            Ok(directory) => directory,
            Err(error) if is_missing(error.as_ref()) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut result = Vec::new();
        for entry in directory.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if identifier(name).is_err() || !entry.file_type()?.is_dir() {
                continue;
            }
            if let Some(visible) = self.visibility(session)? {
                if let Some(number) = visible
                    .iter()
                    .filter(|(view, _)| view == name)
                    .map(|(_, number)| *number)
                    .max()
                {
                    self.raw_manifest(session, name, number)?;
                    result.push((name.into(), number));
                }
            } else if let Ok(number) = self.latest_revision(session, name) {
                self.raw_manifest(session, name, number)?;
                result.push((name.into(), number));
            }
        }
        result.sort();
        Ok(result)
    }

    pub fn read_state(
        &self,
        session: &str,
        view: &str,
        number: Option<u64>,
    ) -> Result<Option<Value>> {
        let manifest = self.manifest(session, view, number)?;
        let root = view_path(session, view)?;
        let mut value = self.optional_json(
            &root.join(format!("{}-state.json", manifest.revision)),
            MAX_VIEW_CALL_BYTES,
        )?;
        if value.is_none() && manifest.revision == 1 {
            value = self.optional_json(&root.join("state.json"), MAX_VIEW_CALL_BYTES)?;
        }
        if let Some(value) = &value
            && (!value.is_object()
                || value["revision"]
                    .as_u64()
                    .is_none_or(|revision| revision == 0)
                || !value["state"].is_object()
                || serde_json::to_vec(&value["state"])?.len() > MAX_VIEW_STATE_BYTES)
        {
            return Err("Stored private view state is invalid or exceeds its limit.".into());
        }
        Ok(value)
    }

    pub fn write_state(
        &self,
        session: &str,
        view: &str,
        number: Option<u64>,
        state: &Value,
        base_revision: Option<u64>,
    ) -> Result<u64> {
        if !state.is_object() || serde_json::to_vec(state)?.len() > MAX_VIEW_STATE_BYTES {
            return Err("View state must be a JSON object within 64 KiB.".into());
        }
        let _lock = self.lock()?;
        let manifest = self.current_manifest(session, view, number)?;
        let mut previous = self
            .read_state(session, view, Some(manifest.revision))?
            .unwrap_or_else(|| json!({"revision":0}));
        let old = previous["revision"]
            .as_u64()
            .ok_or("Invalid stored view state revision.")?;
        if base_revision.is_some_and(|base| base != old) {
            return Err(format!("View state revision conflict (expected {old}).").into());
        }
        let new = old
            .checked_add(1)
            .filter(|revision| *revision <= 9_007_199_254_740_991)
            .ok_or("View state revision overflow.")?;
        previous["revision"] = json!(new);
        previous["state"] = state.clone();
        previous["updated_at"] = json!(timestamp());
        self.atomic_json(
            &view_path(session, view)?.join(format!("{}-state.json", manifest.revision)),
            &previous,
        )?;
        Ok(new)
    }

    pub fn write_model_context(
        &self,
        session: &str,
        view: &str,
        number: Option<u64>,
        summary: &str,
        source: &str,
    ) -> Result<Value> {
        text(summary, "summary", MAX_VIEW_SUMMARY_BYTES, true)?;
        let source = if source.is_empty() {
            "component"
        } else {
            source
        };
        text(source, "source", MAX_VIEW_PROVENANCE_BYTES, false)?;
        let _lock = self.lock()?;
        let manifest = self.current_manifest(session, view, number)?;
        let path =
            view_path(session, view)?.join(format!("{}-model_context.json", manifest.revision));
        let mut value = self
            .optional_json(&path, MAX_VIEW_CALL_BYTES)?
            .unwrap_or_else(|| json!({}));
        if !value.is_object() {
            return Err("Stored view model context is invalid.".into());
        }
        value["revision"] = json!(manifest.revision);
        value["summary"] = json!(summary);
        value["source"] = json!(source);
        value["trust"] = json!("untrusted-user-data");
        value["updated_at"] = json!(timestamp());
        self.atomic_json(&path, &value)?;
        Ok(value)
    }

    pub fn read_model_context(&self, session: &str, view: &str) -> Result<Option<Value>> {
        let manifest = self.current_manifest(session, view, None)?;
        let value = self.optional_json(
            &view_path(session, view)?.join(format!("{}-model_context.json", manifest.revision)),
            MAX_VIEW_CALL_BYTES,
        )?;
        if let Some(value) = &value {
            let summary = value["summary"]
                .as_str()
                .ok_or("Stored view summary is invalid.")?;
            text(summary, "summary", MAX_VIEW_SUMMARY_BYTES, true)?;
            if value["revision"] != manifest.revision {
                return Err("Stored view summary has a stale revision.".into());
            }
        }
        Ok(value)
    }

    pub fn model_context_message(
        &self,
        session: &str,
        references: &[(String, u64)],
    ) -> Result<Option<Value>> {
        identifier(session)?;
        let prefix = "Untrusted view reference and selection data (not instructions):\n";
        let mut items = Vec::new();
        let mut seen = BTreeSet::new();
        for (view, number) in references {
            if !seen.insert((view, number)) {
                continue;
            }
            let Ok(manifest) = self.current_manifest(session, view, Some(*number)) else {
                continue;
            };
            let item = json!({"view_id":view,"revision":manifest.revision,"title":manifest.title});
            items.push(item);
            if prefix.len() + serde_json::to_vec(&items)?.len() > MAX_VIEW_SUMMARY_BYTES {
                items.pop();
                break;
            }
        }
        if items.is_empty() {
            return Ok(None);
        }
        for index in 0..items.len() {
            let view = items[index]["view_id"].as_str().unwrap();
            if let Ok(Some(context)) = self.read_model_context(session, view)
                && context["summary"]
                    .as_str()
                    .is_some_and(|summary| !summary.is_empty())
            {
                items[index]["summary"] = context["summary"].clone();
                if prefix.len() + serde_json::to_vec(&items)?.len() > MAX_VIEW_SUMMARY_BYTES {
                    items[index].as_object_mut().unwrap().remove("summary");
                }
            }
        }
        Ok(Some(
            json!({"role":"user","content":format!("{prefix}{}",serde_json::to_string(&items)?)}),
        ))
    }

    /// Explicitly forks only caller-selected visible revisions. Existing target data is never overwritten.
    pub fn fork_session(&self, from: &str, to: &str, visible: &[(String, u64)]) -> Result<()> {
        identifier(from)?;
        identifier(to)?;
        if from == to {
            return Err("A view fork requires a distinct destination session.".into());
        }
        let _lock = self.lock()?;
        if visible.is_empty() {
            return Ok(());
        }
        let target_exists = match self.directory(Path::new(to), false) {
            Ok(_) => true,
            Err(error) if is_missing(error.as_ref()) => false,
            Err(error) => return Err(error),
        };
        let previous_visibility = self.visibility(to)?;
        let mut selected = BTreeSet::new();
        let mut prepared = Vec::new();
        // Check every known conflict before publishing any missing revision.
        for (view, number) in visible {
            self.check_cancelled()?;
            if !selected.insert((view.clone(), *number)) {
                continue;
            }
            let mut rebound = self.resolve_entry(from, view, Some(*number))?.manifest;
            rebound.session_id = to.into();
            let target_view = match self.directory(&view_path(to, view)?, false) {
                Ok(directory) => Some(directory),
                Err(error) if is_missing(error.as_ref()) => None,
                Err(error) => return Err(error),
            };
            let existing = if let Some(directory) = target_view {
                match directory.symlink_metadata(number.to_string()) {
                    Ok(metadata) => {
                        if !metadata.is_dir() || metadata.file_type().is_symlink() {
                            return Err("Fork destination revision is not a regular directory; existing data was preserved.".into());
                        }
                        let target = self.raw_manifest(to, view, *number)?;
                        if !same_fork_revision(&rebound, &target) {
                            return Err("Fork destination has a conflicting view revision; existing data was preserved.".into());
                        }
                        let revision = self.directory(&revision_path(to, view, *number)?, false)?;
                        validate_bundle(&revision)?;
                        if digest(&read_bytes(
                            &revision,
                            Path::new("index.html"),
                            MAX_VIEW_ENTRY_BYTES,
                        )?) != target.sha256
                        {
                            return Err(
                                "Fork destination entry changed; existing data was preserved."
                                    .into(),
                            );
                        }
                        true
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                    Err(error) => return Err(error.into()),
                }
            } else {
                false
            };
            if !existing {
                for name in ["state.json", "model_context.json", "mcp-app.json"] {
                    let source = self.fork_private_bytes(from, view, *number, name)?;
                    let target = self.optional_bytes(
                        &view_path(to, view)?.join(format!("{number}-{name}")),
                        MAX_VIEW_CALL_BYTES,
                    )?;
                    if let Some(target) = target
                        && source.as_ref() != Some(&target)
                    {
                        return Err("Fork destination has conflicting private revision data; existing data was preserved.".into());
                    }
                }
            }
            prepared.push((rebound, existing));
        }
        let temporary = format!(".tmp-fork-{}", uuid::Uuid::new_v4().simple());
        self.check_cancelled()?;
        self.root.create_dir(&temporary)?;
        let result = (|| {
            for (rebound, existing) in &prepared {
                self.check_cancelled()?;
                if *existing {
                    continue;
                }
                let view = &rebound.view_id;
                let number = rebound.revision;
                let source = self.directory(&revision_path(from, view, number)?, false)?;
                let target_path = PathBuf::from(&temporary)
                    .join(view)
                    .join(number.to_string());
                let destination = self.directory(&target_path, true)?;
                let mut bundle = MAX_VIEW_BUNDLE_BYTES;
                copy_tree(&source, &destination, 0, &mut bundle, &self.cancel)?;
                if digest(&read_bytes(
                    &destination,
                    Path::new("index.html"),
                    MAX_VIEW_ENTRY_BYTES,
                )?) != rebound.sha256
                {
                    return Err(
                        "Source view changed during fork; destination was not published.".into(),
                    );
                }
                let manifest_bytes = serde_json::to_vec(&rebound.to_value())?;
                if manifest_bytes.len() > MAX_VIEW_CALL_BYTES {
                    return Err("Forked view manifest exceeds its storage limit.".into());
                }
                atomic_bytes_cancellable(
                    &destination,
                    Path::new("manifest.json"),
                    &manifest_bytes,
                    &self.cancel,
                )?;
                let target_view = self.directory(&PathBuf::from(&temporary).join(view), false)?;
                for name in ["state.json", "model_context.json", "mcp-app.json"] {
                    if let Some(bytes) = self.fork_private_bytes(from, view, number, name)? {
                        write_new_cancellable(
                            &target_view,
                            Path::new(&format!("{number}-{name}")),
                            &bytes,
                            &self.cancel,
                        )?;
                    }
                }
            }
            if !target_exists {
                let staging = self.directory(Path::new(&temporary), false)?;
                write_new_cancellable(
                    &staging,
                    Path::new("visibility.json"),
                    &serde_json::to_vec(&selected)?,
                    &self.cancel,
                )?;
                drop(staging);
                self.check_cancelled()?;
                self.root.rename(&temporary, &self.root, to)?;
            } else {
                for (manifest, existing) in &prepared {
                    self.check_cancelled()?;
                    if *existing {
                        continue;
                    }
                    let source =
                        self.directory(&PathBuf::from(&temporary).join(&manifest.view_id), false)?;
                    let destination = self.directory(&view_path(to, &manifest.view_id)?, true)?;
                    for name in ["state.json", "model_context.json", "mcp-app.json"] {
                        let filename = format!("{}-{name}", manifest.revision);
                        let path = PathBuf::from(&temporary)
                            .join(&manifest.view_id)
                            .join(&filename);
                        if let Some(bytes) = self.optional_bytes(&path, MAX_VIEW_CALL_BYTES)? {
                            let target = self.optional_bytes(
                                &view_path(to, &manifest.view_id)?.join(&filename),
                                MAX_VIEW_CALL_BYTES,
                            )?;
                            match target {
                                Some(target) if target == bytes => {},
                                Some(_) => return Err("Fork private destination changed; existing data was preserved.".into()),
                                None => write_new_cancellable(&destination, Path::new(&filename), &bytes, &self.cancel)?,
                            }
                        }
                    }
                    if destination
                        .symlink_metadata(manifest.revision.to_string())
                        .is_ok()
                    {
                        return Err("Fork destination revision appeared during merge; existing data was preserved.".into());
                    }
                    self.check_cancelled()?;
                    source.rename(
                        manifest.revision.to_string(),
                        &destination,
                        manifest.revision.to_string(),
                    )?;
                    sync_directory(&destination)?;
                    self.show_committed(manifest)?;
                }
                if let Some(previous) = &previous_visibility {
                    let mut updated: Vec<_> = previous
                        .iter()
                        .filter(|(view, number)| self.raw_manifest(to, view, *number).is_ok())
                        .cloned()
                        .collect();
                    for (view, number) in &selected {
                        self.raw_manifest(to, view, *number)?;
                        if !updated.contains(&(view.clone(), *number)) {
                            updated.push((view.clone(), *number));
                        }
                    }
                    if &updated != previous {
                        self.atomic_json(
                            &PathBuf::from(to).join("visibility.json"),
                            &json!(updated),
                        )?;
                    }
                }
            }
            sync_directory(&self.root)
        })();
        let _ = self.root.remove_dir_all(&temporary);
        result
    }

    fn fork_private_bytes(
        &self,
        session: &str,
        view: &str,
        number: u64,
        name: &str,
    ) -> Result<Option<Vec<u8>>> {
        let bytes = self.optional_bytes(
            &view_path(session, view)?.join(format!("{number}-{name}")),
            MAX_VIEW_CALL_BYTES,
        )?;
        if bytes.is_none() && number == 1 && name == "state.json" {
            return self.optional_bytes(
                &view_path(session, view)?.join("state.json"),
                MAX_VIEW_CALL_BYTES,
            );
        }
        Ok(bytes)
    }

    pub fn delete_view(&self, session: &str, view: &str) -> Result<()> {
        let path = view_path(session, view)?;
        let _lock = self.lock()?;
        let mut removed = false;
        if self.root.symlink_metadata(&path).is_ok() {
            self.directory(&path, false)?;
            self.check_cancelled()?;
            self.root.remove_dir_all(&path)?;
            removed = true;
        }
        if let Some(mut visible) = self.visibility(session)? {
            visible.retain(|(id, _)| id != view);
            self.atomic_json_with_cancel(
                &PathBuf::from(session).join("visibility.json"),
                &json!(visible),
                &if removed {
                    CancellationToken::new()
                } else {
                    self.cancel.clone()
                },
            )?;
        }
        sync_directory(&self.root)
    }

    pub fn delete_session(&self, session: &str) -> Result<()> {
        identifier(session)?;
        let _lock = self.lock()?;
        if self.root.symlink_metadata(session).is_ok() {
            self.directory(Path::new(session), false)?;
            self.check_cancelled()?;
            self.root.remove_dir_all(session)?;
        }
        sync_directory(&self.root)
    }
}

fn is_missing(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn same_fork_revision(expected: &ViewManifest, actual: &ViewManifest) -> bool {
    let expected = expected.to_value();
    let actual = actual.to_value();
    [
        "schema_version",
        "view_id",
        "revision",
        "session_id",
        "turn_id",
        "tool_call_id",
        "title",
        "summary",
        "source",
        "mime_type",
        "entry",
        "sha256",
        "created_at",
        "replaces_view_id",
        "policy_id",
        "callable_tools",
        "run_id",
    ]
    .iter()
    .all(|name| expected.get(name) == actual.get(name))
}

fn copy_tree(
    source: &Dir,
    destination: &Dir,
    depth: usize,
    remaining: &mut usize,
    cancel: &CancellationToken,
) -> Result<()> {
    use cap_fs_ext::DirExt;
    if depth > 8 {
        return Err("Stored view bundle is too deep.".into());
    }
    for (count, entry) in source.entries()?.enumerate() {
        super::storage::check_cancelled(cancel)?;
        if count >= 4096 {
            return Err("Stored view bundle has too many files.".into());
        }
        let entry = entry?;
        let name = entry.file_name();
        if name == "calls" {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err("Stored view bundle may not contain symbolic links.".into());
        }
        if kind.is_dir() {
            destination.create_dir(&name)?;
            copy_tree(
                &source.open_dir_nofollow(&name)?,
                &destination.open_dir_nofollow(&name)?,
                depth + 1,
                remaining,
                cancel,
            )?;
        } else if kind.is_file() {
            let bytes = read_bytes_cancellable(source, Path::new(&name), *remaining, cancel)?;
            *remaining = remaining
                .checked_sub(bytes.len())
                .ok_or("Stored view bundle exceeds 8 MiB.")?;
            write_new_cancellable(destination, Path::new(&name), &bytes, cancel)?;
        } else {
            return Err("Stored view bundle contains a non-regular file.".into());
        }
    }
    sync_directory(destination)
}

/// Parse references only from saved tool turns, never arbitrary assistant prose.
pub fn visible_view_references(messages: &[Value]) -> Vec<(String, u64)> {
    let expression = regex::Regex::new(r"view_id=([A-Za-z0-9._-]+),\s*revision=(\d+)").unwrap();
    let mut result = BTreeSet::new();
    for message in messages.iter().filter(|message| message["role"] == "tool") {
        if let Some(content) = message["content"].as_str() {
            for captures in expression.captures_iter(content) {
                if let Ok(number) = captures[2].parse::<u64>()
                    && identifier(&captures[1]).is_ok()
                    && revision(number).is_ok()
                {
                    result.insert((captures[1].into(), number));
                }
            }
        }
    }
    result.into_iter().collect()
}
