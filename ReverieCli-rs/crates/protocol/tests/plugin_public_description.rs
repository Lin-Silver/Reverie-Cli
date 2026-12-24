use reverie_protocol::{PluginRecord, PluginsState, typescript_types};
use serde_json::{Value, json};

/// A complete pre-description record, with inert synthetic metadata only.
fn legacy_record() -> Value {
    json!({
        "id": "synthetic-example",
        "name": "Synthetic example",
        "family": "example",
        "version": "1.0.0",
        "status": "disabled",
        "status_label": "disabled",
        "enabled": false,
        "trusted": false,
        "protocol_status": "compatible",
        "protocol_label": "compatible",
        "tool_count": 0,
        "command_count": 0,
        "skill_count": 0,
        "entry_path": "",
        "install_dir": "",
        "active_sha256": "",
        "approval_profile_sha256": "",
        "hooks_enabled": false,
        "auto_update": false,
        "previous_sha256": "",
        "source": {},
        "candidates": []
    })
}

#[test]
fn old_plugin_record_decodes_and_serializes_without_description() {
    let legacy = legacy_record();
    let record: PluginRecord = serde_json::from_value(legacy.clone()).unwrap();
    assert!(record.description.is_none());
    let encoded = serde_json::to_value(record).unwrap();
    assert!(encoded.get("description").is_none());
    assert_eq!(encoded, legacy);
}

#[test]
fn declared_description_round_trips_in_the_shared_public_record() {
    let declared = "  Package declaration \u{63cf}\u{8ff0} \u{1f680}\r\nsecond line  ";
    let mut current = legacy_record();
    current["description"] = json!(declared);
    let record: PluginRecord = serde_json::from_value(current.clone()).unwrap();
    assert_eq!(record.description.as_deref(), Some(declared));
    assert!(!record.trusted);
    assert!(!record.enabled);

    // Inspection wraps a PluginRecord; the inventory serializes the same record
    // type inside PluginsState. These are synthetic envelopes, not Host calls.
    let inspection = json!({"record": &record, "active": null});
    assert_eq!(inspection["record"], current);
    assert!(inspection.get("description").is_none());
    assert!(inspection["active"].is_null());
    let inventory = serde_json::to_value(PluginsState {
        revision: 0,
        summary: json!({}),
        records: vec![record],
    })
    .unwrap();
    assert_eq!(inventory["records"][0], current);
}

#[test]
fn string_zero_is_not_absence_or_a_numeric_coercion() {
    let mut data = legacy_record();
    data["description"] = json!("0");
    let record: PluginRecord = serde_json::from_value(data).unwrap();
    assert_eq!(record.description.as_deref(), Some("0"));
    assert_eq!(serde_json::to_value(record).unwrap()["description"], "0");

    let mut numeric = legacy_record();
    numeric["description"] = json!(0);
    assert!(serde_json::from_value::<PluginRecord>(numeric).is_err());
}

#[test]
fn legacy_null_is_not_reemitted_as_public_description() {
    let mut data = legacy_record();
    data["description"] = Value::Null;
    let record: PluginRecord = serde_json::from_value(data).unwrap();
    assert!(record.description.is_none());
    assert_eq!(serde_json::to_value(record).unwrap(), legacy_record());
}

#[test]
fn ts_rs_emits_an_optional_nonnullable_description_only_on_plugin_record() {
    let output = typescript_types();
    let inventory_record = output
        .lines()
        .find(|line| line.starts_with("export type PluginRecord = "))
        .expect("PluginRecord declaration");
    let candidate = output
        .lines()
        .find(|line| line.starts_with("export type PluginCandidate = "))
        .expect("PluginCandidate declaration");

    let expected = concat!(
        "export type PluginRecord = { id: string, name: string, description?: string, ",
        "family: string, version: string, status: string, status_label: string, ",
        "enabled: boolean, trusted: boolean, protocol_status: string, protocol_label: string, ",
        "tool_count: number, command_count: number, skill_count: number, entry_path: string, ",
        "install_dir: string, active_sha256: string, approval_profile_sha256: string, ",
        "hooks_enabled: boolean, auto_update: boolean, previous_sha256: string, source: JsonValue, ",
        "candidates: Array<PluginCandidate>, };"
    );
    assert_eq!(inventory_record, expected);
    assert!(!candidate.contains("description?") && !candidate.contains("description:"));
}
