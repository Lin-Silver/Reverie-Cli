use super::*;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use serde_json::Map;
use std::{
    io::{Read, Write},
    path::Component,
};

pub(crate) fn directory(path: &Path) -> Result<Dir> {
    if !path.is_absolute() {
        return Err("Subagent storage requires an absolute owner path.".into());
    }
    let mut anchor = PathBuf::new();
    let mut opened = None;
    for part in path.components() {
        match part {
            Component::Prefix(_) => anchor.push(part.as_os_str()),
            Component::RootDir => {
                anchor.push(part.as_os_str());
                opened = Some(Dir::open_ambient_dir(
                    &anchor,
                    cap_std::ambient_authority(),
                )?);
            }
            Component::Normal(name) => {
                opened = Some(
                    opened
                        .ok_or("Subagent storage has no root anchor.")?
                        .open_dir_nofollow(name)?,
                )
            }
            _ => return Err("Subagent storage path contains traversal.".into()),
        }
    }
    opened.ok_or_else(|| "Subagent storage root is missing.".into())
}

fn child(parent: &Dir, name: &str) -> Result<Dir> {
    match parent.create_dir(name) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(error.into()),
        _ => {}
    }
    Ok(parent.open_dir_nofollow(name)?)
}

fn run_name(run: &str) -> Result<()> {
    if run.len() <= 128 {
        return super::config::safe_id(run);
    }
    if run.len() > 192
        || !run
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        || run.starts_with('.')
        || run.ends_with('.')
    {
        return Err("Subagent run identifier is not a portable name.".into());
    }
    Ok(())
}

fn read(parent: &Dir, name: &str) -> Result<Option<Value>> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    let mut file = match parent.open_with(name, &options) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !file.metadata()?.is_file() {
        return Err("Subagent record is not a regular file.".into());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn atomic(parent: &Dir, name: &str, value: &Value) -> Result<()> {
    let temporary = format!(".native-{}.tmp", uuid::Uuid::new_v4().simple());
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = parent.open_with(&temporary, &options)?;
    let outcome = (|| -> Result<()> {
        file.write_all(&serde_json::to_vec(value)?)?;
        file.sync_all()?;
        drop(file);
        parent.rename(&temporary, parent, name)?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = parent.remove_file(&temporary);
    }
    outcome
}

pub(crate) fn redact(value: &Value) -> Value {
    fn inner(value: &Value, key: &str, pattern: &regex::Regex) -> Value {
        let key = key.to_ascii_lowercase().replace('-', "_");
        if [
            "api_key",
            "apikey",
            "authorization",
            "cookie",
            "credentials",
            "custom_headers",
            "password",
            "refresh_token",
            "secret",
            "set_cookie",
            "token",
            "access_token",
        ]
        .contains(&key.as_str())
        {
            return json!("[REDACTED]");
        }
        match value {
            Value::Object(items) => Value::Object(
                items
                    .iter()
                    .map(|(key, value)| (key.clone(), inner(value, key, pattern)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|value| inner(value, "", pattern))
                    .collect(),
            ),
            Value::String(text) => json!(pattern.replace_all(text, "${1}[REDACTED]")),
            other => other.clone(),
        }
    }
    let pattern=regex::Regex::new(r"(?i)(\b(?:api[_-]?key|access[_-]?token|refresh[_-]?token|password|secret|authorization)\b\s*[:=]\s*)([^\s,;}]+)").unwrap();
    inner(value, "", &pattern)
}

#[derive(Clone)]
pub struct SubagentStore {
    scope: StoreScope,
}

#[derive(Clone)]
struct StoreScope {
    project_root: PathBuf,
    data_root: PathBuf,
    assistant_id: Option<String>,
}

impl StoreScope {
    fn matches(&self, owner: &SubagentOwner) -> bool {
        self.project_root == owner.project_root
            && self.data_root == owner.data_root
            && self.assistant_id == owner.assistant_id
    }
}

impl SubagentStore {
    pub fn new(owner: SubagentOwner) -> Result<Self> {
        Self::for_scope(
            &owner.project_root,
            &owner.data_root,
            owner.assistant_id.as_deref(),
        )
    }
    pub(crate) fn for_scope(project: &Path, data: &Path, assistant: Option<&str>) -> Result<Self> {
        if assistant.is_some_and(|id| id != "aio") {
            return Err("Subagent storage requires a known assistant scope.".into());
        }
        directory(project)?;
        directory(data)?;
        Ok(Self {
            scope: StoreScope {
                project_root: project.canonicalize()?,
                data_root: data.canonicalize()?,
                assistant_id: assistant.map(str::to_owned),
            },
        })
    }
    fn root(&self, create: bool) -> Result<Option<Dir>> {
        let parent = directory(&self.scope.data_root)?;
        if create {
            return child(&parent, "subagents").map(Some);
        }
        match parent.open_dir_nofollow("subagents") {
            Ok(root) => Ok(Some(root)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    fn agent(&self, id: &str, create: bool) -> Result<Option<Dir>> {
        super::config::safe_id(id)?;
        let Some(root) = self.root(create)? else {
            return Ok(None);
        };
        if create {
            return child(&root, id).map(Some);
        }
        match root.open_dir_nofollow(id) {
            Ok(dir) => Ok(Some(dir)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    pub fn context(&self, id: &str) -> Result<Map<String, Value>> {
        let Some(agent) = self.agent(id, false)? else {
            return Ok(Map::new());
        };
        let Some(context) = read(&agent, "context.json")? else {
            return Ok(Map::new());
        };
        context
            .as_object()
            .cloned()
            .ok_or_else(|| "Subagent context must be a JSON object.".into())
    }
    pub fn change_context(
        &self,
        id: &str,
        key: Option<&str>,
        value: Option<&Value>,
    ) -> Result<Map<String, Value>> {
        let agent = self.agent(id, true)?.unwrap();
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create(true)
            .follow(FollowSymlinks::No);
        let lock = agent
            .open_with(".native-context.lock", &options)?
            .into_std();
        lock.lock()?;
        let mut context = read(&agent, "context.json")?
            .unwrap_or_else(|| json!({}))
            .as_object()
            .cloned()
            .ok_or("Subagent context must be a JSON object.")?;
        match key {
            None => context.clear(),
            Some(key) if key.trim().is_empty() => return Err("context_key is required.".into()),
            Some(key) => {
                if let Some(value) = value {
                    context.insert(key.trim().into(), value.clone());
                } else {
                    context.remove(key.trim());
                }
            }
        }
        atomic(&agent, "context.json", &Value::Object(context.clone()))?;
        Ok(context)
    }
    pub(crate) fn save(&self, owner: &SubagentOwner, log: &Value) -> Result<String> {
        if !self.scope.matches(owner) {
            return Err("Subagent log belongs to another owner.".into());
        }
        let id = log["run"]["subagent_id"]
            .as_str()
            .ok_or("Subagent log identifier is missing.")?;
        let run = log["run"]["run_id"]
            .as_str()
            .ok_or("Subagent run identifier is missing.")?;
        run_name(run)?;
        let agent = self.agent(id, true)?.unwrap();
        let runs = child(&agent, "runs")?;
        let path = self
            .scope
            .data_root
            .join("subagents")
            .join(id)
            .join("runs")
            .join(format!("{run}.json"));
        let mut log = log.clone();
        log["schema"] = json!("reverie.subagent-run.v1");
        log["owner"] = serde_json::to_value(owner)?;
        log["run"]["log_path"] = json!(path);
        atomic(&runs, &format!("{run}.json"), &redact(&log))?;
        Ok(path.to_string_lossy().into_owned())
    }
    fn verified_log(&self, id: &str, run: &str, mut log: Value) -> Result<Value> {
        if log["run"]["run_id"] != run || log["run"]["subagent_id"] != id {
            return Err("Subagent persisted log identity is inconsistent.".into());
        }
        let native = log["schema"] == "reverie.subagent-run.v1";
        if log.get("schema").is_some() && !native {
            return Err("Unsupported Subagent run log schema.".into());
        }
        if native || log.get("owner").is_some() {
            let owner: SubagentOwner = serde_json::from_value(log["owner"].clone())?;
            if !self.scope.matches(&owner) {
                return Err("Subagent persisted log belongs to another owner.".into());
            }
        }
        if native {
            if ["queued", "running", "cancelling"]
                .iter()
                .any(|status| log["run"]["status"] == *status)
            {
                log["run"]["status"] = json!("interrupted");
                log["run"]["error"] = json!(
                    "The previous native process ended before this Subagent finished; no execution was replayed."
                );
            }
        } else {
            log["provenance"] = json!("legacy_database_scope");
        }
        log["run"]["log_path"] = json!(
            self.scope
                .data_root
                .join("subagents")
                .join(id)
                .join("runs")
                .join(format!("{run}.json"))
        );
        let model = &log["model"];
        log["model"] = json!({"model":model["model"].as_str().unwrap_or_default(),"display_name":model["display_name"].as_str().or(model["model_display_name"].as_str()).unwrap_or_default(),"provider":model["provider"].as_str().unwrap_or_default()});
        Ok(redact(&log))
    }
    pub fn run_log(&self, run: &str) -> Result<Option<Value>> {
        run_name(run)?;
        let Some(root) = self.root(false)? else {
            return Ok(None);
        };
        for entry in root.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str() else { continue };
            if super::config::safe_id(id).is_err() {
                continue;
            }
            let agent = root.open_dir_nofollow(&name)?;
            let runs = match agent.open_dir_nofollow("runs") {
                Ok(dir) => dir,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if let Some(log) = read(&runs, &format!("{run}.json"))? {
                return self.verified_log(id, run, log).map(Some);
            }
        }
        Ok(None)
    }
    pub fn recent_logs(&self) -> Result<Vec<Value>> {
        let Some(root) = self.root(false)? else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for entry in root.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str() else { continue };
            if super::config::safe_id(id).is_err() {
                continue;
            }
            let agent = root.open_dir_nofollow(&name)?;
            let runs = match agent.open_dir_nofollow("runs") {
                Ok(dir) => dir,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            for entry in runs.entries()? {
                let name = entry?.file_name();
                let Some(filename) = name.to_str() else {
                    continue;
                };
                let Some(run) = filename.strip_suffix(".json") else {
                    continue;
                };
                run_name(run)?;
                if let Some(log) = read(&runs, filename)? {
                    result.push(self.verified_log(id, run, log)?);
                }
            }
        }
        result.sort_by(|a, b| {
            b["run"]["started_at"]
                .as_str()
                .cmp(&a["run"]["started_at"].as_str())
                .then_with(|| {
                    a["run"]["run_id"]
                        .as_str()
                        .cmp(&b["run"]["run_id"].as_str())
                })
        });
        result.truncate(100);
        Ok(result)
    }
}
