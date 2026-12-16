use super::{PluginLease, Result, RuntimeCallResult};
use crate::plugins::manifest::Component;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};

pub(super) fn identifier(value: &str) -> String {
    let mut output = String::new();
    let mut separator = false;
    for byte in value.trim().bytes() {
        if byte.is_ascii_alphanumeric() {
            if separator && !output.is_empty() {
                output.push('_');
            }
            output.push(byte.to_ascii_lowercase() as char);
            separator = false;
        } else {
            separator = true;
        }
    }
    if output.is_empty() {
        "plugin".into()
    } else {
        output
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().into()
}

#[derive(Default)]
pub(super) struct Modes {
    pub include: BTreeSet<String>,
    pub exclude: BTreeSet<String>,
}
impl Modes {
    pub fn parse(raw: &Value) -> Result<Self> {
        fn list(raw: &Value) -> Result<BTreeSet<String>> {
            if raw.is_null() {
                return Ok(BTreeSet::new());
            }
            raw.as_array()
                .ok_or("Runtime mode filters must be arrays.")?
                .iter()
                .map(|value| {
                    let value = value
                        .as_str()
                        .ok_or("Runtime mode filters must contain strings.")?;
                    Ok(crate::modes::normalize(value)?.to_owned())
                })
                .collect()
        }
        Ok(Self {
            include: list(
                raw.get("include_modes")
                    .or_else(|| raw.get("includeModes"))
                    .unwrap_or(&Value::Null),
            )?,
            exclude: list(
                raw.get("exclude_modes")
                    .or_else(|| raw.get("excludeModes"))
                    .unwrap_or(&Value::Null),
            )?,
        })
    }
    pub fn allows(&self, mode: &str) -> bool {
        (self.include.is_empty() || self.include.contains(mode)) && !self.exclude.contains(mode)
    }
    pub fn combined(layers: &[&Self]) -> Self {
        let mut include: Option<BTreeSet<String>> = None;
        let mut exclude = BTreeSet::new();
        for layer in layers {
            exclude.extend(layer.exclude.iter().cloned());
            if !layer.include.is_empty() {
                include = Some(match include {
                    None => layer.include.clone(),
                    Some(current) => current.intersection(&layer.include).cloned().collect(),
                });
            }
        }
        Self {
            include: include.unwrap_or_default(),
            exclude,
        }
    }
}

pub(super) struct Command {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub validator: jsonschema::Validator,
    pub expose: bool,
    pub modes: Modes,
    pub guidance: String,
    pub example: String,
}
pub(super) struct Skill {
    pub definition: Value,
    pub modes: Modes,
}
pub(super) struct Mcp {
    pub name: String,
    pub configuration: Value,
    pub description: String,
    pub modes: Modes,
}
pub(super) struct Handshake {
    pub plugin_id: String,
    pub display_name: String,
    pub version: String,
    pub family: String,
    pub description: String,
    pub system_prompt: String,
    pub tool_call_hint: String,
    pub modes: Modes,
    pub component_modes: Modes,
    pub commands: Vec<Command>,
    pub skills: Vec<Skill>,
    pub servers: Vec<Mcp>,
    pub registration: Value,
}

fn schema(raw: &Value) -> Result<(Value, jsonschema::Validator)> {
    let mut value = if raw.is_object() {
        raw.clone()
    } else {
        json!({})
    };
    value["type"] = json!("object");
    if !value["properties"].is_object() {
        value["properties"] = json!({});
    }
    if !value["required"].is_array() {
        value["required"] = json!([]);
    }
    if !crate::tool_schema::local_references(&value) {
        return Err("Runtime command schema may only reference its own document; external retrieval is disabled.".into());
    }
    let validator = jsonschema::options()
        .offline()
        .build(&value)
        .map_err(|_| "Runtime command schema could not be validated offline.")?;
    Ok((value, validator))
}

fn items<'a>(raw: &'a Value, key: &str) -> Result<&'a [Value]> {
    match raw.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) if items.len() <= 256 => Ok(items),
        _ => Err("Runtime component definitions must be bounded arrays.".into()),
    }
}

pub(super) fn object_output(raw: &str) -> Option<Value> {
    let raw = raw.trim();
    if let Ok(value) = serde_json::from_str::<Value>(raw) {
        return value.is_object().then_some(value);
    }
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    let value: Value = serde_json::from_str(raw.get(start..=end)?).ok()?;
    value.is_object().then_some(value)
}

fn sensitive(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('-', "_");
    matches!(
        name.as_str(),
        "env"
            | "headers"
            | "authorization"
            | "password"
            | "token"
            | "access_token"
            | "refresh_token"
            | "api_key"
            | "apikey"
            | "secret"
            | "client_secret"
    ) || name.ends_with("_password")
        || name.ends_with("_secret")
        || name.ends_with("_token")
        || name.ends_with("_api_key")
}

fn public_fields(raw: &Value) -> Result<()> {
    match raw {
        Value::Object(values) => {
            for (name, value) in values {
                if sensitive(name) && !value.is_null() {
                    return Err("Runtime public metadata may not contain credentials or private environment/header fields.".into());
                }
                public_fields(value)?;
            }
        }
        Value::Array(values) => {
            for value in values {
                public_fields(value)?;
            }
        }
        Value::String(value) => {
            if value.contains('\0') {
                return Err("Runtime public metadata must not contain NUL.".into());
            }
            if let Ok(url) = reqwest::Url::parse(value)
                && (!url.username().is_empty()
                    || url.password().is_some()
                    || url.query_pairs().any(|(name, _)| sensitive(&name)))
            {
                return Err("Runtime public metadata may not contain credential URLs.".into());
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn handshake(
    owner: &PluginLease,
    component: &Component,
    stdout: &str,
    data: &super::data::ManagedData,
) -> Result<Handshake> {
    let raw =
        object_output(stdout).ok_or("The -RC handshake did not return a valid JSON object.")?;
    for field in [
        "protocol_version",
        "plugin_id",
        "id",
        "version",
        "runtime_family",
        "kind",
        "display_name",
        "name",
        "description",
        "system_prompt",
        "tool_call_hint",
    ] {
        if raw
            .get(field)
            .is_some_and(|value| !value.is_null() && !value.is_string())
        {
            return Err("Runtime handshake string fields must be JSON strings.".into());
        }
    }
    let protocol = raw["protocol_version"].as_str().unwrap_or("1.0");
    if protocol != "1.0" {
        return Err("The runtime handshake requires an unsupported RC protocol version.".into());
    }
    let expected_id = identifier(&owner.metadata().name);
    let declared_id = raw["plugin_id"]
        .as_str()
        .or_else(|| raw["id"].as_str())
        .unwrap_or(&owner.metadata().name);
    let plugin_id = identifier(declared_id);
    if plugin_id != expected_id {
        return Err(
            "Runtime handshake plugin identity does not match the approved package.".into(),
        );
    }
    let version = text(&raw["version"]);
    if !owner.metadata().version.is_empty() && version != owner.metadata().version {
        return Err("Runtime handshake version does not match the approved package.".into());
    }
    let family = raw["runtime_family"]
        .as_str()
        .or_else(|| raw["kind"].as_str())
        .unwrap_or(&owner.metadata().family)
        .trim()
        .to_owned();
    if owner.metadata().family != "extension" && family != owner.metadata().family {
        return Err("Runtime handshake family does not match the approved package.".into());
    }
    let display_name = raw["display_name"]
        .as_str()
        .or_else(|| raw["name"].as_str())
        .unwrap_or(&owner.metadata().display_name)
        .trim()
        .to_owned();
    let mut commands = Vec::new();
    let mut names = BTreeSet::new();
    for item in items(&raw, "commands")? {
        if !item.is_object() {
            return Err("Runtime command definition must be an object.".into());
        }
        let name = item["name"]
            .as_str()
            .or_else(|| item["id"].as_str())
            .filter(|name| !name.trim().is_empty())
            .ok_or("Runtime command requires a name.")?;
        let name = identifier(name);
        if !names.insert(name.clone()) {
            return Err("Runtime commands collide after identifier normalization.".into());
        }
        let (parameters, validator) = schema(&item["parameters"])?;
        let expose = match &item["expose_as_tool"] {
            Value::Null => true,
            Value::Bool(value) => *value,
            Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
            Value::String(value) => !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "no" | "off" | "disabled"
            ),
            _ => return Err("Runtime expose_as_tool must be a protocol boolean.".into()),
        };
        let description = text(&item["description"]);
        commands.push(Command {
            description: if description.is_empty() {
                format!("Runtime plugin command `{name}` from `{plugin_id}`.")
            } else {
                description
            },
            name,
            parameters,
            validator,
            expose,
            modes: Modes::parse(item)?,
            guidance: text(&item["guidance"]),
            example: text(&item["example"]),
        });
    }
    let mut skills = Vec::new();
    let mut names = BTreeSet::new();
    for item in items(&raw, "skills")? {
        let name = item["name"]
            .as_str()
            .or_else(|| item["id"].as_str())
            .filter(|value| !value.trim().is_empty())
            .ok_or("Runtime Skill requires a name.")?
            .trim();
        let body = item["body"]
            .as_str()
            .or_else(|| item["instructions"].as_str())
            .filter(|value| !value.trim().is_empty())
            .ok_or("Runtime Skill requires a body.")?
            .trim();
        if !names.insert(name.to_owned()) {
            return Err("Runtime declares duplicate Skill names.".into());
        }
        let mut metadata = if item["metadata"].is_object() {
            item["metadata"].clone()
        } else {
            json!({})
        };
        public_fields(&metadata)?;
        if let Some(directory) = metadata["resource_dir"].as_str() {
            let checked = data.resource_directory(directory)?;
            metadata["resource_dir"] = json!(checked);
        }
        let modes = Modes::parse(item)?;
        let description = item["description"].as_str().unwrap_or("").trim();
        let definition = json!({"name":name,"description":if description.is_empty(){format!("Instructions supplied by the {display_name} plugin.")}else{description.into()},"body":body,"metadata":metadata,"include_modes":modes.include,"exclude_modes":modes.exclude});
        skills.push(Skill { definition, modes });
    }
    let server_items = raw
        .get("mcp_servers")
        .or_else(|| raw.get("mcpServers"))
        .unwrap_or(&Value::Null);
    let server_items = match server_items {
        Value::Null => Vec::new(),
        Value::Array(items) if items.len() <= 256 => items.clone(),
        Value::Object(items) if items.len() <= 256 => items
            .iter()
            .map(|(name, value)| {
                let mut value = value.clone();
                if value.is_object() && value["name"].is_null() {
                    value["name"] = json!(name);
                }
                value
            })
            .collect(),
        _ => return Err("Runtime MCP definitions must be a bounded array or mapping.".into()),
    };
    let mut servers = Vec::new();
    let mut names = BTreeSet::new();
    for item in &server_items {
        let name = item["name"]
            .as_str()
            .or_else(|| item["id"].as_str())
            .filter(|name| !name.trim().is_empty())
            .ok_or("Runtime MCP server needs a name.")?;
        let name = identifier(name);
        let name = if name.starts_with(&format!("{plugin_id}_")) {
            name
        } else {
            format!("{plugin_id}_{name}")
        };
        if !names.insert(name.clone()) {
            return Err("Runtime MCP names collide after normalization.".into());
        }
        let mut configuration = item.get("config").unwrap_or(item).clone();
        let configuration_object = configuration
            .as_object_mut()
            .ok_or("Runtime MCP config must be an object.")?;
        for name in [
            "name",
            "id",
            "description",
            "include_modes",
            "exclude_modes",
            "includeModes",
            "excludeModes",
            "trust",
            "trusted",
        ] {
            configuration_object.remove(name);
        }
        crate::mcp::ServerConfig::parse(&name, "runtime-plugin", &configuration)?;
        servers.push(Mcp {
            name,
            configuration,
            description: text(&item["description"]),
            modes: Modes::parse(item)?,
        });
    }
    let mut handshake = Handshake {
        plugin_id,
        display_name,
        version,
        family,
        description: text(&raw["description"]),
        system_prompt: text(&raw["system_prompt"]),
        tool_call_hint: text(&raw["tool_call_hint"]),
        modes: Modes::parse(&raw)?,
        component_modes: Modes::parse(&component.configuration)?,
        commands,
        skills,
        servers,
        registration: Value::Null,
    };
    handshake.registration =
        super::profile::registration(owner, component, &raw, &handshake, &server_items, data);
    Ok(handshake)
}

#[derive(Clone, Default)]
pub(super) struct Secrets(Vec<String>);
impl Secrets {
    pub fn capture(&mut self, raw: &Value) {
        match raw {
            Value::Object(values) => {
                for (name, value) in values {
                    if sensitive(name) {
                        if let Some(value) = value.as_str() {
                            self.add(value);
                        }
                        if let Some(values) = value.as_object() {
                            for (key, value) in values {
                                if let Some(value) = value.as_str() {
                                    self.add(value);
                                    if name.eq_ignore_ascii_case("headers")
                                        && key.eq_ignore_ascii_case("authorization")
                                        && let Some((_, credential)) = value.split_once(' ')
                                    {
                                        self.add(credential.trim());
                                    }
                                }
                            }
                        }
                    } else {
                        self.capture(value);
                    }
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.capture(value);
                }
            }
            Value::String(value) => {
                if let Ok(url) = reqwest::Url::parse(value) {
                    for (_, value) in url.query_pairs() {
                        self.add(&value);
                    }
                }
            }
            _ => {}
        }
    }
    fn add(&mut self, value: &str) {
        if !value.is_empty() && !self.0.iter().any(|item| item == value) {
            self.0.push(value.into());
            self.0.sort_by_key(|value| std::cmp::Reverse(value.len()));
        }
    }
    pub fn text(&self, value: &str) -> String {
        self.0.iter().fold(value.to_owned(), |text, value| {
            text.replace(value, "[redacted]")
        })
    }
    pub fn value(&self, value: &Value) -> Value {
        match value {
            Value::String(value) => json!(self.text(value)),
            Value::Array(values) => {
                Value::Array(values.iter().map(|value| self.value(value)).collect())
            }
            Value::Object(values) => Value::Object(
                values
                    .iter()
                    .filter(|(name, _)| name.as_str() != "_meta")
                    .map(|(name, value)| (self.text(name), self.value(value)))
                    .collect(),
            ),
            _ => value.clone(),
        }
    }
}

pub(super) fn call_result(
    output: &super::process::Output,
    secrets: &Secrets,
) -> Result<RuntimeCallResult> {
    let stdout = output.stdout.trim();
    let stderr = output.stderr.trim();
    let result = if let Some(parsed) = object_output(stdout) {
        let success = match parsed.get("success") {
            None | Some(Value::Null) => output.success,
            Some(Value::Bool(value)) => *value,
            _ => return Err("Runtime result success must be a JSON boolean.".into()),
        };
        let text = parsed["output"]
            .as_str()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                parsed["message"]
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
            })
            .unwrap_or(stdout)
            .trim();
        let error = parsed["error"].as_str().unwrap_or("").trim();
        RuntimeCallResult {
            success,
            output: secrets.text(text),
            error: secrets.text(if !success && error.is_empty() {
                stderr
            } else {
                error
            }),
            data: if parsed["data"].is_object() {
                secrets.value(&parsed["data"])
            } else {
                json!({})
            },
        }
    } else {
        if stdout.starts_with(['{', '[']) {
            return Err("Runtime command returned malformed JSON.".into());
        }
        let text = if stdout.is_empty() { stderr } else { stdout };
        RuntimeCallResult {
            success: output.success,
            output: secrets.text(text),
            error: if output.success {
                String::new()
            } else {
                secrets.text(if stderr.is_empty() {
                    if stdout.is_empty() {
                        "Runtime plugin command failed."
                    } else {
                        stdout
                    }
                } else {
                    stderr
                })
            },
            data: json!({}),
        }
    };
    Ok(result)
}

pub(super) fn server_public(owner: &Arc<PluginLease>, name: &str, configuration: &Value) -> Value {
    let mut url = configuration["url"]
        .as_str()
        .or_else(|| configuration["httpUrl"].as_str())
        .and_then(|value| reqwest::Url::parse(value).ok());
    if let Some(url) = &mut url {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_query(None);
        url.set_fragment(None);
    }
    json!({"name":name,"plugin_id":owner.id,"plugin_name":owner.metadata().name,"plugin_sha256":owner.sha256(),"origin":"runtime-plugin","type":configuration["type"],"command":configuration["command"],"url":url.map(|url|url.to_string()),"env_names":configuration["env"].as_object().map(|values|values.keys().collect::<Vec<_>>()).unwrap_or_default(),"header_names":configuration["headers"].as_object().map(|values|values.keys().collect::<Vec<_>>()).unwrap_or_default()})
}

#[cfg(test)]
mod schema_tests {
    use super::*;
    use crate::schema_context_tests::{assert_instances, schema_context_cases};

    #[test]
    fn schema_context_contract() {
        schema_context_cases(
            |s, yes, no| {
                let (_, v) = schema(s).unwrap();
                assert_instances(&v, yes, no);
            },
            |s| {
                assert_eq!(
                    schema(s).err().unwrap().to_string(),
                    "Runtime command schema may only reference its own document; external retrieval is disabled."
                )
            },
            |s| {
                assert_eq!(
                    schema(s).err().unwrap().to_string(),
                    "Runtime command schema could not be validated offline."
                )
            },
        );
    }

    #[test]
    fn normalization_precedes_schema_inspection() {
        let raw = json!({
            "type": {"$ref": "https://discard.invalid/type"},
            "properties": [{"$ref": "https://discard.invalid/properties"}],
            "required": {"$ref": "https://discard.invalid/required"},
            "additionalProperties": false
        });
        let before = raw.clone();
        let (normalized, v) = schema(&raw).unwrap();
        assert_eq!(raw, before);
        assert_eq!(
            normalized,
            json!({
                "type": "object",
                "properties": {},
                "required": [],
                "additionalProperties": false
            })
        );
        assert_instances(&v, &[json!({})], &[json!({"unexpected": 1}), json!([])]);

        for raw in [
            json!(false),
            json!([{"$ref": "https://discard.invalid/nonobject"}]),
            json!({"type": "unknown"}),
        ] {
            let (normalized, v) = schema(&raw).unwrap();
            assert_eq!(
                normalized,
                json!({
                    "type": "object", "properties": {}, "required": []
                })
            );
            assert_instances(&v, &[json!({})], &[json!([]), json!(7)]);
        }

        // Real retained schema children must still be inspected after normalization.
        assert_eq!(
            schema(&json!({
                "type": "array",
                "properties": {"value": {"$ref": "https://retained.invalid/schema"}}
            }))
            .err()
            .unwrap()
            .to_string(),
            "Runtime command schema may only reference its own document; external retrieval is disabled."
        );
    }
}
