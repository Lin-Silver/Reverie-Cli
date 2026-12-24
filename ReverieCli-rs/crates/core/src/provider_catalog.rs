use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default().trim()
}

pub(crate) async fn fetch(
    name: &str,
    base: &str,
    token: &str,
    proxy: &str,
    builtin: &[Value],
) -> crate::Result<Vec<Value>> {
    fetch_catalog(name, base, token, proxy, builtin, false).await
}

pub(crate) async fn fetch_with_tool_declarations(
    name: &str,
    base: &str,
    token: &str,
    proxy: &str,
    builtin: &[Value],
) -> crate::Result<Vec<Value>> {
    fetch_catalog(name, base, token, proxy, builtin, true).await
}

async fn fetch_catalog(
    name: &str,
    base: &str,
    token: &str,
    proxy: &str,
    builtin: &[Value],
    include_tool_declarations: bool,
) -> crate::Result<Vec<Value>> {
    let mut client = reqwest::Client::builder().timeout(Duration::from_secs(10));
    if !proxy.trim().is_empty() {
        client = client.proxy(reqwest::Proxy::all(proxy)?);
    }
    let mut response = client
        .build()?
        .get(format!("{base}/models"))
        .bearer_auth(token)
        .header("accept", "application/json")
        .send()
        .await
        .map_err(|e| e.without_url())?
        .error_for_status()
        .map_err(|e| e.without_url())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
        if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
            return Err(format!("{name} catalog response is too large.").into());
        }
        bytes.extend_from_slice(&chunk);
    }
    parse(
        &serde_json::from_slice(&bytes)?,
        builtin,
        name,
        include_tool_declarations,
    )
}

fn integer(row: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|k| {
        row[*k]
            .as_u64()
            .or_else(|| row[*k].as_str()?.parse().ok())
            .filter(|n| *n > 0)
    })
}

fn flag(row: &Value, names: &[&str]) -> Option<bool> {
    [&row["capabilities"], row]
        .into_iter()
        .find_map(|fields| names.iter().find_map(|name| fields[*name].as_bool()))
}

// This is presentation metadata only; it must not change the effective flag below.
fn tool_calling_declaration(row: &Value) -> Option<bool> {
    let names = ["tools", "tool_calling", "function_calling"];
    let mut support = row["supported_features"]
        .as_array()
        .is_some_and(|features| {
            features
                .iter()
                .any(|feature| names.iter().any(|name| feature == *name))
        });
    let mut deny = false;
    for fields in [&row["capabilities"], row] {
        for name in names {
            match fields[name].as_bool() {
                Some(true) => support = true,
                Some(false) => deny = true,
                None => {}
            }
        }
    }
    match (support, deny) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

fn parse(
    payload: &Value,
    builtin: &[Value],
    name: &str,
    include_tool_declarations: bool,
) -> crate::Result<Vec<Value>> {
    let rows = payload
        .as_array()
        .or_else(|| {
            ["data", "models", "results"]
                .iter()
                .find_map(|k| payload[*k].as_array())
        })
        .ok_or_else(|| format!("{name} response has no model list."))?;
    let mut models = BTreeMap::new();
    for raw in rows {
        let Some(id) = raw
            .as_str()
            .or_else(|| {
                ["id", "model", "name"]
                    .iter()
                    .find_map(|k| raw[*k].as_str().filter(|s| !s.trim().is_empty()))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if raw["output_modalities"]
            .as_array()
            .is_some_and(|m| !m.is_empty() && !m.iter().any(|v| v == "text"))
        {
            continue;
        }
        let mut row = builtin
            .iter()
            .find(|row| text(row, "id").eq_ignore_ascii_case(id))
            .cloned()
            .unwrap_or_else(|| json!({"id":id,"tool_calling":true}));
        row["id"] = json!(id);
        row["display_name"] = json!(
            raw["display_name"]
                .as_str()
                .or(raw["name"].as_str())
                .filter(|v| !v.trim().is_empty())
                .or(row["display_name"].as_str())
                .unwrap_or(id)
        );
        if let Some(desc) = raw["description"].as_str() {
            row["description"] = json!(desc);
        }
        if let Some(n) = integer(
            raw,
            &[
                "context_length",
                "context_window",
                "max_context_tokens",
                "max_input_tokens",
            ],
        ) {
            row["context_length"] = json!(n);
        }
        if let Some(n) = integer(
            raw,
            &["max_output_tokens", "max_output_length", "max_tokens"],
        ) {
            row["max_output_tokens"] = json!(n);
        }
        let mut modalities: Vec<String> = row["vision_modalities"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|value| matches!(*value, "image" | "video"))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_else(|| {
                if row["vision"] == true {
                    vec!["image".into()]
                } else {
                    vec![]
                }
            });
        if let Some(values) = [
            &raw["input_modalities"],
            &raw["modalities"],
            &raw["supported_input_modalities"],
            &raw["architecture"]["input_modalities"],
        ]
        .into_iter()
        .filter_map(Value::as_array)
        .find(|values| !values.is_empty())
        {
            modalities = ["image", "video"]
                .into_iter()
                .filter(|kind| {
                    values
                        .iter()
                        .any(|value| value == kind || (*kind == "image" && value == "vision"))
                })
                .map(str::to_owned)
                .collect();
        }
        for (kind, names) in [
            ("image", &["vision", "image", "images"][..]),
            ("video", &["video", "videos"][..]),
        ] {
            if let Some(enabled) = flag(raw, names) {
                modalities.retain(|value| value != kind);
                if enabled {
                    modalities.push(kind.into());
                }
            }
        }
        modalities.sort();
        row["vision"] = json!(!modalities.is_empty());
        row["vision_modalities"] = json!(modalities);
        if let Some(v) = raw["supported_features"]
            .as_array()
            .map(|m| {
                m.iter()
                    .any(|v| v == "tools" || v == "tool_calling" || v == "function_calling")
            })
            .or_else(|| flag(raw, &["tools", "tool_calling", "function_calling"]))
        {
            row["tool_calling"] = json!(v);
        }
        if include_tool_declarations && let Some(fields) = row.as_object_mut() {
            fields.remove("tool_calling_declaration");
            if let Some(supported) = tool_calling_declaration(raw) {
                fields.insert(
                    "tool_calling_declaration".into(),
                    json!({"source":"provider_catalog","supported":supported}),
                );
            }
        }
        let thinking = raw["supported_features"]
            .as_array()
            .map(|m| m.iter().any(|v| v == "reasoning" || v == "thinking"))
            .or_else(|| flag(raw, &["reasoning", "thinking"]));
        if let Some(v) = thinking {
            row["thinking"] = json!(v);
            if !v {
                row["thinking_control"] = json!("none");
                row["thinking_options"] = json!([]);
            }
        }
        if thinking != Some(false) {
            if let Some(mode) = raw["thinking_control"]
                .as_str()
                .filter(|m| matches!(*m, "none" | "fixed" | "effort" | "toggle"))
            {
                row["thinking_control"] = json!(mode);
            }
            if let Some(opts) = raw["thinking_options"].as_array() {
                let options = opts
                    .iter()
                    .filter_map(|option| {
                        let id = option["id"].as_str()?;
                        let label = option["label"].as_str().unwrap_or(id);
                        let description = text(option, "description");
                        Some(json!({"id":id, "label":label, "description":description}))
                    })
                    .collect::<Vec<_>>();
                row["thinking_options"] = json!(options);
            }
            if let Some(choice) = raw["default_thinking_choice"].as_str() {
                row["default_thinking_choice"] = json!(choice);
            }
        }
        models.entry(id.to_lowercase()).or_insert(row);
    }
    Ok(models.into_values().collect())
}

// In-memory model catalogue fixtures. These tests never send provider requests.
#[cfg(test)]
mod tool_calling_declaration_contract_tests {
    use super::*;
    use std::collections::BTreeMap;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("tool-calling-declaration-fixture.json")).unwrap()
    }

    fn assert_contract(row: &Value, expected: &Value) {
        assert_eq!(
            row["tool_calling"], expected["tool_calling"],
            "legacy tool_calling changed: {}",
            row["id"]
        );
        assert_eq!(
            row.get("tool_calling_declaration"),
            expected.get("tool_calling_declaration"),
            "declaration mismatch: {}",
            row["id"]
        );
    }

    #[test]
    fn p04_preserves_legacy_tool_flag_and_distinguishes_explicit_catalog_declaration() {
        let f = fixture();
        let parsed = parse(
            &f["raw"],
            f["builtin"].as_array().unwrap(),
            "synthetic offline",
            true,
        )
        .unwrap();
        let rows = parsed
            .iter()
            .map(|row| (text(row, "id"), row))
            .collect::<BTreeMap<_, _>>();
        let expected = f["expected"].as_object().unwrap();
        assert_eq!(rows.len(), expected.len());
        for (id, entry) in expected {
            assert_contract(rows[id.as_str()], entry);
        }
    }

    #[test]
    fn p04_exposes_only_typed_declaration_on_nvidia_public_catalog() {
        let f = fixture();
        let mut parsed = parse(
            &f["raw"],
            f["builtin"].as_array().unwrap(),
            "synthetic offline",
            true,
        )
        .unwrap();
        parsed.extend([f["legacyCache"].clone(), f["badCache"].clone()]);
        let mut config = json!({
            "active_model_source":"nvidia",
            "nvidia":{"api_url":"http://127.0.0.1:9/v1","api_key":"local-stub"}
        });
        config["nvidia"]["model_catalog"] = json!({
            "connection_key": crate::nvidia::connection_key(&config["nvidia"]),
            "models":parsed,
        });
        let source = crate::nvidia::source(&config);
        assert_eq!(source["catalog_live"], true);
        let rows = source["models"].as_array().unwrap();
        for row in rows {
            let id = text(row, "id");
            match f["expected"].get(id) {
                Some(expected) => assert_contract(row, expected),
                None => {
                    assert!(matches!(id, "old-cache-no-source" | "unrecognized-cache"));
                    assert_contract(row, &json!({"tool_calling":true}));
                }
            }
        }
        assert_eq!(rows.len(), f["expected"].as_object().unwrap().len() + 2);
        assert!(!source.to_string().contains("local-stub"));
    }

    #[test]
    fn p04_modelscope_default_parser_does_not_persist_tool_declarations() {
        let f = fixture();
        let parsed = parse(
            &f["raw"],
            f["builtin"].as_array().unwrap(),
            "ModelScope",
            false,
        )
        .unwrap();
        assert_eq!(parsed.len(), f["expected"].as_object().unwrap().len());
        for row in &parsed {
            let id = text(row, "id");
            let expected = &f["expected"][id];
            assert_eq!(row["tool_calling"], expected["tool_calling"]);
            assert!(
                row.get("tool_calling_declaration").is_none(),
                "ModelScope default cache must omit declaration: {id}"
            );
        }
    }
}
