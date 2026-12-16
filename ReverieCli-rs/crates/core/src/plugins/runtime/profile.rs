use super::{PluginLease, Result, protocol};
use crate::plugins::manifest::Component;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn without(value: &Value, fields: &[&str]) -> Value {
    Value::Object(
        value
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, _)| !fields.contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    )
}

fn spelling(value: &str) -> String {
    if !cfg!(windows) {
        return value.to_owned();
    }
    let value = value.replace('\\', "/");
    if let Some(value) = value.strip_prefix("//?/UNC/") {
        format!("//{value}")
    } else {
        value.strip_prefix("//?/").unwrap_or(&value).to_owned()
    }
}

fn relative(value: &str, root: &str) -> Option<String> {
    let value = spelling(value);
    let root = spelling(root);
    let root = root.trim_end_matches('/');
    let prefix = value.get(..root.len())?;
    if !(prefix == root || cfg!(windows) && prefix.eq_ignore_ascii_case(root)) {
        return None;
    }
    let suffix = value.get(root.len()..)?;
    if !suffix.is_empty() && !suffix.starts_with('/') {
        return None;
    }
    let parts = suffix
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".");
    let mut relative = Vec::new();
    for part in parts {
        if part == ".." {
            return None;
        }
        relative.push(part);
    }
    Some(relative.join("/"))
}

// Every value is typed, so a literal marker or object cannot imitate a package path.
fn typed(value: &Value, root: Option<&str>) -> Value {
    match value {
        Value::String(value) => match root.and_then(|root| relative(value, root)) {
            Some(relative) => json!(["package-path", relative]),
            None => json!(["string", value]),
        },
        Value::Object(values) => {
            let sorted = values.iter().collect::<BTreeMap<_, _>>();
            json!([
                "object",
                sorted
                    .into_iter()
                    .map(|(name, value)| json!([name, typed(value, root)]))
                    .collect::<Vec<_>>()
            ])
        }
        Value::Array(values) => {
            json!([
                "array",
                values
                    .iter()
                    .map(|value| typed(value, root))
                    .collect::<Vec<_>>()
            ])
        }
        Value::Null => json!(["null"]),
        Value::Bool(value) => json!(["boolean", value]),
        Value::Number(value) => json!(["number", value]),
    }
}

fn configuration(value: &Value, root: &str, paths: &[&str], root_names: &[String]) -> Value {
    let fields = value
        .as_object()
        .into_iter()
        .flatten()
        .collect::<BTreeMap<_, _>>();
    json!([
        "object",
        fields
            .into_iter()
            .map(|(name, value)| {
                let value = if paths.contains(&name.as_str()) {
                    typed(value, Some(root))
                } else if name == "env" && value.is_object() {
                    configuration(
                        value,
                        root,
                        &root_names.iter().map(String::as_str).collect::<Vec<_>>(),
                        &[],
                    )
                } else {
                    typed(value, None)
                };
                json!([name, value])
            })
            .collect::<Vec<_>>()
    ])
}

fn skill_metadata(value: &Value, root: &str, data: &super::data::ManagedData) -> Value {
    let mut encoded = configuration(value, root, &["resource_dir"], &[]);
    if let Some(relative) = value["resource_dir"]
        .as_str()
        .and_then(|value| relative(value, &data.root.to_string_lossy()))
        && let Some(fields) = encoded[1].as_array_mut()
        && let Some(field) = fields.iter_mut().find(|field| field[0] == "resource_dir")
    {
        field[1] = json!(["runtime-data-path", relative]);
    }
    encoded
}

fn schema(value: &Value) -> Value {
    if let Some(values) = value.as_array() {
        return Value::Array(values.iter().map(schema).collect());
    }
    let mut value = value.clone();
    let Some(fields) = value.as_object_mut() else {
        return value;
    };
    fields.remove("description");
    for name in [
        "properties",
        "patternProperties",
        "$defs",
        "definitions",
        "dependentSchemas",
        "dependencies",
    ] {
        if let Some(values) = fields.get_mut(name).and_then(Value::as_object_mut) {
            for value in values.values_mut() {
                *value = schema(value);
            }
        }
    }
    for name in ["allOf", "anyOf", "oneOf", "prefixItems"] {
        if let Some(values) = fields.get_mut(name).and_then(Value::as_array_mut) {
            for value in values {
                *value = schema(value);
            }
        }
    }
    for name in [
        "not",
        "if",
        "then",
        "else",
        "items",
        "additionalItems",
        "contains",
        "additionalProperties",
        "unevaluatedProperties",
        "propertyNames",
        "unevaluatedItems",
        "contentSchema",
    ] {
        if let Some(value) = fields.get_mut(name) {
            *value = schema(value);
        }
    }
    value
}

fn modes(value: &protocol::Modes) -> Value {
    json!({"include":value.include,"exclude":value.exclude})
}

pub(super) fn registration(
    owner: &PluginLease,
    component: &Component,
    raw: &Value,
    handshake: &protocol::Handshake,
    server_items: &[Value],
    data: &super::data::ManagedData,
) -> Value {
    let root = owner.root.to_string_lossy();
    let root_names = [
        "REVERIE_PLUGIN_ROOT".to_owned(),
        format!(
            "REVERIE_{}_PLUGIN_ROOT",
            protocol::identifier(&owner.metadata().name).to_ascii_uppercase()
        ),
    ];
    let mode_fields = [
        "include_modes",
        "exclude_modes",
        "includeModes",
        "excludeModes",
    ];
    let mut commands = BTreeMap::new();
    for (raw, command) in raw["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(&handshake.commands)
    {
        let extra = without(
            raw,
            &[
                mode_fields.as_slice(),
                &[
                    "description",
                    "parameters",
                    "expose_as_tool",
                    "guidance",
                    "example",
                ],
            ]
            .concat(),
        );
        commands.insert(&command.name, json!({"declaration":typed(&extra,None),"parameters":typed(&schema(&command.parameters),None),"expose":command.expose,"modes":modes(&command.modes)}));
    }
    let mut skills = BTreeMap::new();
    for (raw, skill) in raw["skills"]
        .as_array()
        .into_iter()
        .flatten()
        .zip(&handshake.skills)
    {
        let extra = without(
            raw,
            &[
                mode_fields.as_slice(),
                &["description", "body", "instructions", "metadata"],
            ]
            .concat(),
        );
        skills.insert(skill.definition["name"].as_str().unwrap_or_default(), json!({"declaration":typed(&extra,None),"metadata":skill_metadata(&skill.definition["metadata"],&root,data),"modes":modes(&skill.modes)}));
    }
    let mut servers = BTreeMap::new();
    for (raw, server) in server_items.iter().zip(&handshake.servers) {
        let extra = if raw.get("config").is_some() {
            without(
                raw,
                &[mode_fields.as_slice(), &["description", "config"]].concat(),
            )
        } else {
            json!({"name":raw["name"],"id":raw["id"]})
        };
        servers.insert(&server.name, json!({"declaration":typed(&extra,None),"configuration":configuration(&server.configuration,&root,&["command","cwd","args"],&root_names),"modes":modes(&server.modes)}));
    }
    let extra = without(
        raw,
        &[
            mode_fields.as_slice(),
            &[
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
                "commands",
                "skills",
                "mcp_servers",
                "mcpServers",
            ],
        ]
        .concat(),
    );
    let component_configuration = without(
        &component.configuration,
        &[mode_fields.as_slice(), &["description"]].concat(),
    );
    json!({"domain":"reverie-rc-registration-profile-v1","plugin_name":owner.metadata().name,"plugin_id":handshake.plugin_id,"family":handshake.family,"component":{"kind":component.kind,"name":component.name,"path":typed(&json!(component.path),Some(&root)),"configuration":configuration(&component_configuration,&root,&["path","cwd","interpreter","command","args"],&root_names)},"component_modes":modes(&handshake.component_modes),"modes":modes(&handshake.modes),"commands":commands,"skills":skills,"servers":servers,"unknown":typed(&extra,None)})
}

pub(super) fn sha256(registration: &Value) -> Result<String> {
    let bytes = serde_json::to_vec(&typed(registration, None))
        .map_err(|_| "Runtime registration profile could not be encoded.")?;
    Ok(crate::plugins::package::digest(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_root_normalization_has_boundaries_and_cannot_alias_literal_markers() {
        let root = "G:/plugins/fixed";
        let normal = typed(&json!("G:/plugins/fixed/entry.cjs"), Some(root));
        let verbatim = typed(&json!(r"\\?\G:\plugins\fixed\entry.cjs"), Some(root));
        assert_eq!(normal == verbatim, cfg!(windows));
        for path in [
            "G:/plugins/fixed-other/entry.cjs",
            "G:/plugins/fixed/../entry.cjs",
            "--entry=G:/plugins/fixed/entry.cjs",
        ] {
            assert_eq!(typed(&json!(path), Some(root)), typed(&json!(path), None));
        }
        assert_ne!(
            typed(&json!("G:/plugins/fixed/entry.cjs"), Some(root)),
            typed(&json!(["package-path", "entry.cjs"]), None)
        );
        assert_eq!(
            sha256(&json!({"a":1,"b":2})).unwrap(),
            sha256(&json!({"b":2,"a":1})).unwrap()
        );
    }
}
