use crate::{
    Kernel, Result, config, models,
    skills::{MAX_PINNED, SkillCatalog, SkillPins, normalize},
};
use reverie_protocol::{SkillIssue, SkillLookupRequest, SkillsState};
use serde_json::{Map, Value, json};
use std::{fs, path::Path, sync::Arc};

impl Kernel {
    pub(crate) fn skill_catalog_at(
        &mut self,
        root: &Path,
        mode: &str,
        refresh: bool,
    ) -> Result<Arc<SkillCatalog>> {
        let key = (root.to_owned(), mode.to_owned());
        if refresh || !self.skill_catalogs.contains_key(&key) {
            let plugins =
                crate::plugins::PluginStore::new(&self.app_root)?.leases(root, &|| false)?;
            let catalog = Arc::new(SkillCatalog::discover_with_plugins(
                root,
                &self.app_root,
                mode,
                plugins,
            )?);
            self.skill_catalogs.insert(key.clone(), catalog);
        }
        Ok(self.skill_catalogs[&key].clone())
    }
    pub(crate) fn skill_pins(&mut self, session: Option<&str>) -> Result<SkillPins> {
        let value = if let Some(id) = session {
            let page = self.session_store()?.page(id, None, 1)?;
            if page.metadata.contains_key("pinned_skills") {
                json!(page.metadata)
            } else {
                page.metadata
                    .get("runtime_config")
                    .cloned()
                    .unwrap_or_else(|| json!([]))
            }
        } else {
            match fs::read(self.project_data_dir.join("desktop/draft-skills.json")) {
                Ok(bytes) => serde_json::from_slice(&bytes)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!([]),
                Err(error) => return Err(error.into()),
            }
        };
        SkillPins::from_saved(&value)
    }
    fn write_skill_pins(
        &mut self,
        session: Option<&str>,
        pins: &SkillPins,
        expected: Option<i64>,
    ) -> Result<()> {
        if let Some(id) = session {
            let page = self.session_store()?.page(id, None, 1)?;
            let defaults = self.scoped_effective()?;
            let mut snapshot = page
                .metadata
                .get("runtime_config")
                .cloned()
                .unwrap_or_else(|| models::capture(&defaults));
            if !snapshot.is_object() {
                return Err("Saved conversation configuration is invalid.".into());
            }
            snapshot["pinned_skills"] = json!(pins.names);
            snapshot["pinned_skill_bindings"] = json!(pins.bindings);
            self.session_store()?.update_metadata(
                id,
                Map::from_iter([
                    ("pinned_skills".into(), json!(pins.names)),
                    ("pinned_skill_bindings".into(), json!(pins.bindings)),
                    ("runtime_config".into(), snapshot),
                ]),
                expected.unwrap_or(page.revision),
            )?;
        } else {
            config::atomic_json(
                &self.project_data_dir.join("desktop/draft-skills.json"),
                &pins.saved(),
            )?;
        }
        Ok(())
    }
    pub(crate) fn skills_state(
        &mut self,
        session: Option<&str>,
        refresh: bool,
    ) -> Result<SkillsState> {
        let pins = self.skill_pins(session)?;
        let root = self.project_root.clone();
        let configuration = self.session_config(session, models::SelectionUse::State)?;
        let mode = configuration["mode"].as_str().unwrap_or("reverie");
        match self.skill_catalog_at(&root, mode, refresh) {
            Ok(catalog) => Ok(catalog.state_bound(mode, &pins)),
            Err(error) => {
                // Keep management available without caching a partial execution catalog.
                let mut state =
                    SkillCatalog::discover(&root, &self.app_root, mode)?.state_bound(mode, &pins);
                state.errors.push(SkillIssue {
                    name: "Extensions".into(),
                    path: self
                        .app_root
                        .join(".reverie/extensions/installations")
                        .to_string_lossy()
                        .into_owned(),
                    scope: "Plugin".into(),
                    root: ".reverie/extensions/installations".into(),
                    message: error.to_string(),
                });
                state.invalid_count = state.errors.len();
                Ok(state)
            }
        }
    }
    pub(crate) fn handle_skills(
        &mut self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        let session = if payload["draft"] == true {
            None
        } else {
            payload["sessionId"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| self.view_session.clone())
        };
        if action == "listSkills" || action == "refreshSkills" {
            return Ok((
                "skills",
                json!({"skills":self.skills_state(session.as_deref(), action=="refreshSkills")?}),
            ));
        }
        let pins = self.skill_pins(session.as_deref())?;
        let root = self.project_root.clone();
        let configuration = self.effective_config(session.as_deref())?;
        let mode = configuration["mode"].as_str().unwrap_or("reverie");
        let catalog = self.skill_catalog_at(&root, mode, action == "pinSkill")?;
        if action == "lookupSkill" {
            let request: SkillLookupRequest = serde_json::from_value(payload.clone())?;
            let catalog = if request.force_refresh == Some(true) {
                self.skill_catalog_at(&root, mode, true)?
            } else {
                catalog
            };
            return Ok((
                "skill.lookup",
                json!({"data":catalog.lookup_bound(&request, &pins)?}),
            ));
        }
        let identifier = payload["skill"]
            .as_str()
            .or_else(|| payload["name"].as_str())
            .or_else(|| payload["key"].as_str())
            .unwrap_or("")
            .trim();
        if action == "inspectSkill" {
            let record = if catalog.name(identifier).is_some() {
                catalog.inspect_bound(identifier, &pins)?
            } else {
                Value::Null
            };
            return Ok(("skill.inspect", json!({"record":record})));
        }
        if identifier.is_empty() && action != "clearPinnedSkills" {
            return Err("Skill name is required.".into());
        }
        let binding = if action == "pinSkill" {
            catalog.pin_binding(identifier)?
        } else {
            None
        };
        let expected = payload
            .get("expectedRevision")
            .map(|value| {
                value
                    .as_i64()
                    .ok_or("Skill pin revision must be an integer.")
            })
            .transpose()?;
        let mut next = pins.clone();
        let mut released = Vec::new();
        let name = catalog
            .name(identifier)
            .unwrap_or(identifier.trim_start_matches('$'))
            .to_owned();
        let key = normalize(&name);
        let status = match action {
            "clearPinnedSkills" => {
                released = std::mem::take(&mut next.names);
                next.bindings.clear();
                "cleared"
            }
            "pinSkill" if catalog.name(identifier).is_none() => "missing",
            "pinSkill"
                if next.names.iter().any(|name| normalize(name) == key)
                    && next.bindings.get(&key) == binding.as_ref() =>
            {
                "already"
            }
            "pinSkill"
                if !next.names.iter().any(|name| normalize(name) == key)
                    && next.names.len() >= MAX_PINNED =>
            {
                "full"
            }
            "pinSkill" => {
                if !next.names.iter().any(|name| normalize(name) == key) {
                    next.names.push(name.clone());
                }
                next.bindings.insert(
                    key.clone(),
                    binding.ok_or("Skill source binding was not found.")?,
                );
                "pinned"
            }
            "unpinSkill" => {
                let previous = next.names.len();
                next.names.retain(|name| normalize(name) != key);
                next.bindings.remove(&key);
                if next.names.len() == previous {
                    "missing"
                } else {
                    "unpinned"
                }
            }
            _ => return Err("Unknown skill action.".into()),
        };
        if next != pins {
            self.write_skill_pins(session.as_deref(), &next, expected)?;
        }
        Ok((
            "skill.pinned",
            json!({"status":status,"name":name,"released":released,"skills":self.skills_state(session.as_deref(), false)?}),
        ))
    }
}

#[cfg(test)]
#[path = "skill_actions/tests.rs"]
mod tests;
