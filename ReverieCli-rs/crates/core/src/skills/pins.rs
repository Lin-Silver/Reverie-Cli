use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum SkillPinBinding {
    Local {
        scope: String,
        path: String,
    },
    Plugin {
        plugin_id: String,
        component: String,
        path: String,
    },
    /// Only the host may derive this per-run identity from a verified task checkout.
    #[serde(skip)]
    Checkout {
        path: PathBuf,
        hash: String,
        archive_hash: Option<String>,
        allow_implicit: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SkillPins {
    #[serde(rename = "pinned_skills", default)]
    pub names: Vec<String>,
    #[serde(rename = "pinned_skill_bindings", default)]
    pub bindings: BTreeMap<String, SkillPinBinding>,
}

impl SkillPins {
    /// Legacy name arrays have no source evidence and remain unresolved until reselected.
    pub fn from_saved(value: &Value) -> Result<Self> {
        if value.is_array() {
            return Self::from_parts(value, None);
        }
        let object = value
            .as_object()
            .ok_or("Saved Skill pins must be an object or name array.")?;
        Self::from_parts(
            object.get("pinned_skills").unwrap_or(&json!([])),
            object.get("pinned_skill_bindings"),
        )
    }

    pub fn from_parts(names: &Value, bindings: Option<&Value>) -> Result<Self> {
        let names = names
            .as_array()
            .ok_or("Saved Skill pins must be an array of names.")?;
        if names.len() > MAX_PINNED {
            return Err("A conversation can pin at most four Skills.".into());
        }
        let mut pins = Self::default();
        for name in names {
            let name = name
                .as_str()
                .ok_or("Saved Skill pin must be a name.")?
                .trim();
            let key = normalize(name);
            if key.is_empty() {
                return Err("Saved Skill pins must contain nonempty names.".into());
            }
            if !pins.names.iter().any(|existing| normalize(existing) == key) {
                pins.names.push(name.to_owned());
            }
        }
        if let Some(bindings) = bindings.filter(|value| !value.is_null()) {
            let bindings = bindings
                .as_object()
                .ok_or("Saved Skill source bindings must be an object.")?;
            for name in &pins.names {
                let key = normalize(name);
                if let Some(binding) = bindings.get(&key) {
                    pins.bindings
                        .insert(key, serde_json::from_value(binding.clone())?);
                }
            }
        }
        Ok(pins)
    }

    pub fn saved(&self) -> Value {
        json!(self)
    }

    pub fn has_workspace_pin(&self) -> bool {
        self.bindings.values().any(|binding| {
            matches!(binding, SkillPinBinding::Local { scope, .. } if scope == "Workspace")
        })
    }

    /// Keep the original package identity and bytes across explicit catalog refreshes.
    /// A missing or displaced source must not fall back to a same-name checkout entry.
    pub fn bind_checkout(&mut self, source: &SkillCatalog, repo: &Path, tree: &Path) {
        for name in &self.names {
            let key = normalize(name);
            if !matches!(self.bindings.get(&key), Some(SkillPinBinding::Local { scope, .. }) if scope == "Workspace")
            {
                continue;
            }
            let binding = self.bindings.remove(&key);
            if let Some(original) = source.resolve(name)
                && !original.row.shadowed
                && binding.as_ref() == Some(&original.source_identity)
                && let Ok(relative) = original.path.strip_prefix(repo)
            {
                self.bindings.insert(
                    key,
                    SkillPinBinding::Checkout {
                        path: tree.join(relative),
                        hash: original.hash.clone(),
                        archive_hash: original.archive.as_ref().map(|(zip, _)| zip.hash.clone()),
                        allow_implicit: original.row.allow_implicit_invocation,
                    },
                );
            }
        }
    }

    fn resolved(&self, catalog: &SkillCatalog, name: &str) -> bool {
        catalog.resolve(name).is_some_and(|skill| {
            if skill.row.shadowed {
                return false;
            }
            let key = normalize(name);
            match self.bindings.get(&key) {
                Some(SkillPinBinding::Checkout {
                    path,
                    hash,
                    archive_hash,
                    allow_implicit,
                }) => {
                    skill.row.scope == "Workspace"
                        && skill.row.key == key
                        && skill.path == *path
                        && skill.hash == *hash
                        && skill.row.allow_implicit_invocation == *allow_implicit
                        && skill.archive.as_ref().map(|(zip, _)| &zip.hash) == archive_hash.as_ref()
                }
                binding => binding == Some(&skill.source_identity),
            }
        })
    }

    fn resolved_names(&self, catalog: &SkillCatalog) -> Vec<String> {
        self.names
            .iter()
            .filter(|name| self.resolved(catalog, name))
            .cloned()
            .collect()
    }

    fn required_names(&self, catalog: &SkillCatalog) -> Result<Vec<String>> {
        if let Some(name) = self.names.iter().find(|name| !self.resolved(catalog, name)) {
            return Err(format!("Required Skill '{name}' is unavailable: no matching source binding. Restore that source, explicitly reselect it, or unpin it before running.").into());
        }
        Ok(self.names.clone())
    }
}

impl SkillCatalog {
    pub fn pin_binding(&self, identifier: &str) -> Result<Option<SkillPinBinding>> {
        self.pin_name(identifier)?;
        Ok(self
            .resolve(identifier)
            .map(|skill| skill.source_identity.clone()))
    }

    pub fn state_bound(&self, mode: &str, pins: &SkillPins) -> SkillsState {
        let mut state = self.state(mode, &pins.resolved_names(self));
        state.pinned.names = pins.names.clone();
        state.pinned.keys = pins.names.iter().map(|name| normalize(name)).collect();
        state.pinned.unresolved = pins
            .names
            .iter()
            .filter(|name| !pins.resolved(self, name))
            .cloned()
            .collect();
        state
    }

    pub fn inspect_bound(&self, identifier: &str, pins: &SkillPins) -> Result<Value> {
        let mut detail = self.inspect(identifier, &pins.resolved_names(self))?;
        detail["source_binding"] = json!(self.resolve(identifier).unwrap().source_identity);
        Ok(detail)
    }

    pub fn lookup_bound(&self, request: &SkillLookupRequest, pins: &SkillPins) -> Result<Value> {
        self.lookup(request, &pins.resolved_names(self))
    }

    pub fn guidance_bound(&self, pins: &SkillPins, prompt: &str) -> Result<(String, Vec<Value>)> {
        self.guidance(&pins.required_names(self)?, prompt)
    }

    pub fn model_lookup_bound(
        &self,
        request: &SkillLookupRequest,
        pins: &SkillPins,
        prompt: &str,
    ) -> Result<Value> {
        self.model_lookup(request, &pins.required_names(self)?, prompt)
    }
}

#[cfg(test)]
#[path = "pins/tests.rs"]
mod tests;
