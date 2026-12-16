use super::*;

#[test]
fn original_assistant_frequency_settings_validate_without_changing_token_defaults() {
    assert!(validate_setting("compaction_message_mode", &json!(true)).is_ok());
    assert!(validate_setting("compaction_message_threshold", &json!(95)).is_ok());
    assert!(validate_setting("compaction_message_threshold", &json!(0)).is_err());
    assert!(validate_setting("compaction_message_mode", &json!("true")).is_err());
}

#[test]
fn opencode_is_the_existing_source_and_starts_with_no_invented_inventory() {
    let config = json!({"active_model_source":"opencode","opencode":{}});
    let state = sources(&config);
    let source = state["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["id"] == "opencode")
        .expect("the existing OpenCode source must be available in Rust");
    assert_eq!(source["models"], json!([]));
    assert_eq!(source["catalog_live"], false);
    assert_eq!(source["config"]["values"]["client_preset"], "opencode");
    assert!(active(&config).is_none());
}

#[test]
fn opencode_unavailable_selection_remains_visible_without_replacement() {
    let config = json!({"active_model_source":"opencode",
        "opencode":{"selected_model_id":"removed-model"}});
    assert_eq!(capture(&config)["model_ref"]["model"], "removed-model");
    let state = sources(&config);
    let source = state["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["id"] == "opencode")
        .unwrap();
    assert_eq!(source["selected_model_id"], "removed-model");
    assert!(active(&config).is_none());
}
