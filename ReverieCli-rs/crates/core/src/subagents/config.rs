use super::*;
use sha1::{Digest, Sha1};
use std::collections::HashSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubagentSpec {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub color: String,
    pub mode: String,
    pub created_at: String,
    pub updated_at: String,
    pub model_ref: Value,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default().trim()
}

fn mode(value: &str) -> Result<&str> {
    match value {
        "" | "reverie" | "computer-controller" => Ok("reverie"),
        "reverie-gamer" | "reverie-atlas" | "writer" => Ok(value),
        "gamer" | "game" => Ok("reverie-gamer"),
        "atlas" => Ok("reverie-atlas"),
        _ => Err("Unsupported Subagent child workflow mode.".into()),
    }
}

pub fn mode_available(value: &str) -> bool {
    matches!(value, "reverie" | "computer-controller" | "aio")
}

fn color(id: &str) -> String {
    let palette = [
        "#ff8a80", "#82b1ff", "#b9f6ca", "#ffd180", "#ea80fc", "#80deea", "#ffff8d", "#cf93d9",
    ];
    let hash = Sha1::digest(id.as_bytes());
    let index = u32::from_be_bytes(hash[..4].try_into().unwrap()) as usize % palette.len();
    palette[index].into()
}

pub(crate) fn safe_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || id.starts_with('.')
        || id.ends_with(['.', ' '])
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err("Subagent identifier must be a portable name within 128 bytes.".into());
    }
    let stem = id.split('.').next().unwrap().to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    {
        return Err("Subagent identifier is a reserved filesystem name.".into());
    }
    Ok(())
}

fn model_ref(raw: &Value) -> Value {
    json!({"source":raw["source"].as_str().filter(|s|!s.is_empty()).unwrap_or("standard"),
        "index":raw["index"].as_i64().unwrap_or(0).max(0),"model":text(raw,"model"),"display_name":text(raw,"display_name"),
        "profile_id":text(raw,"profile_id"),"provider_id":text(raw,"provider_id")})
}

impl SubagentSpec {
    pub fn from_value(raw: &Value, fallback: &str) -> Result<Self> {
        let id = text(raw, "id");
        let id = if id.is_empty() { text(raw, "name") } else { id };
        let id = if id.is_empty() { fallback } else { id };
        Ok(Self {
            id: id.into(),
            name: raw["name"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(id)
                .trim()
                .into(),
            enabled: raw["enabled"].as_bool().unwrap_or(true),
            color: raw["color"]
                .as_str()
                .filter(|color| !color.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| color(id)),
            mode: mode(text(raw, "mode"))?.into(),
            created_at: text(raw, "created_at").into(),
            updated_at: text(raw, "updated_at").into(),
            model_ref: model_ref(&raw["model_ref"]),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Roster {
    pub enabled: bool,
    agents: Vec<SubagentSpec>,
    sources: std::collections::BTreeMap<String, Value>,
}

impl Roster {
    pub fn from_config(configuration: &Value) -> Result<Self> {
        let raw = configuration.get("subagents").unwrap_or(configuration);
        let mut rows = Vec::new();
        match &raw["agents"] {
            Value::Array(items) => {
                rows.extend(items.iter().filter(|item| item.is_object()).cloned())
            }
            Value::Object(items) => {
                for (id, item) in items {
                    let mut item = item.as_object().cloned().unwrap_or_default();
                    item.entry("id").or_insert_with(|| json!(id));
                    rows.push(Value::Object(item));
                }
            }
            _ => {}
        }
        let mut agents = Vec::new();
        let mut used = HashSet::new();
        for (index, row) in rows.iter().enumerate() {
            let mut spec = SubagentSpec::from_value(row, &format!("subagent-{:03}", index + 1))?;
            let base = spec.id.clone();
            let mut suffix = 2;
            while !used.insert(spec.id.to_lowercase()) {
                spec.id = format!("{base}-{suffix}");
                suffix += 1;
            }
            agents.push(spec);
        }
        Ok(Self {
            enabled: raw["enabled"].as_bool().unwrap_or(true),
            agents,
            sources: Default::default(),
        })
    }
    pub fn section(&self) -> Value {
        let agents: Vec<_> = self
            .agents
            .iter()
            .filter(|spec| !self.sources.contains_key(&spec.id))
            .collect();
        json!({"schema_version":2,"enabled":self.enabled,"agents":agents})
    }
    pub fn specs(&self) -> Vec<SubagentSpec> {
        self.agents.clone()
    }
    pub fn get(&self, id: &str) -> Option<SubagentSpec> {
        self.agents.iter().find(|spec| spec.id == id).cloned()
    }
    pub fn definition_source(&self, id: &str) -> Value {
        self.sources
            .get(id)
            .cloned()
            .unwrap_or_else(|| json!({"kind":"configuration"}))
    }
    pub fn create(
        &mut self,
        id: &str,
        reference: &Value,
        child_mode: &str,
    ) -> Result<SubagentSpec> {
        let id = if id.trim().is_empty() {
            let mut i = 1;
            loop {
                let candidate = format!("subagent-{i:03}");
                if self.agents.iter().all(|spec| spec.id != candidate) {
                    break candidate;
                }
                i += 1;
            }
        } else {
            let mut result = String::new();
            for ch in id.trim().chars() {
                if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                    result.push(ch);
                } else if !result.ends_with('-') {
                    result.push('-');
                }
            }
            result.trim_matches(['.', '_', '-']).to_owned()
        };
        safe_id(&id)?;
        if self
            .agents
            .iter()
            .any(|spec| spec.id.eq_ignore_ascii_case(&id))
        {
            return Err("Subagent already exists.".into());
        }
        if !reference.is_object() || reference.as_object().unwrap().is_empty() {
            return Err("A host-resolved Subagent model reference is required.".into());
        }
        let time = now();
        let spec = SubagentSpec::from_value(
            &json!({"id":id,"mode":child_mode,"model_ref":reference,"created_at":time,"updated_at":time}),
            &id,
        )?;
        self.agents.push(spec.clone());
        Ok(spec)
    }
    pub fn delete(&mut self, id: &str) -> bool {
        if self.sources.contains_key(id) {
            return false;
        }
        let before = self.agents.len();
        self.agents.retain(|spec| spec.id != id);
        self.sources.remove(id);
        before != self.agents.len()
    }
    pub fn set_model(&mut self, id: &str, reference: &Value) -> Result<SubagentSpec> {
        if self.sources.contains_key(id) {
            return Err("Plugin agent definitions are managed by their fixed package.".into());
        }
        if !reference.is_object() || reference.as_object().unwrap().is_empty() {
            return Err("A host-resolved Subagent model reference is required.".into());
        }
        let spec = self
            .agents
            .iter_mut()
            .find(|spec| spec.id == id)
            .ok_or("Unknown Subagent.")?;
        spec.model_ref = model_ref(reference);
        spec.updated_at = now();
        Ok(spec.clone())
    }
    pub fn add_definitions(
        &mut self,
        adapter: &dyn AgentDefinitions,
        owner: &SubagentOwner,
    ) -> Result<()> {
        self.add_captured_definitions(adapter.definitions(owner)?)
    }

    pub(crate) fn add_captured_definitions(
        &mut self,
        mut definitions: Vec<SubagentDefinition>,
    ) -> Result<()> {
        for definition in &mut definitions {
            definition.spec = SubagentSpec::from_value(
                &serde_json::to_value(&definition.spec)?,
                &definition.spec.id,
            )?;
        }
        let mut ids: HashSet<String> = self.agents.iter().map(|s| s.id.to_lowercase()).collect();
        for definition in &definitions {
            safe_id(&definition.spec.id)?;
            if !ids.insert(definition.spec.id.to_lowercase()) {
                return Err(
                    "Extension Subagent identifier conflicts with an existing definition.".into(),
                );
            }
        }
        for definition in definitions {
            self.sources
                .insert(definition.spec.id.clone(), definition.source);
            self.agents.push(definition.spec);
        }
        Ok(())
    }
}
