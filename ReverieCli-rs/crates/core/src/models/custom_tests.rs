use super::*;
use crate::config::ConfigStore;

fn custom_configuration() -> Value {
    json!({"active_model_source":"custom","max_context_tokens":128000,"models":[],
        "custom_providers":{"active_provider_id":"relay-a","providers":[
        {"id":"relay-a","name":"Relay A","base_url":"https://synthetic.invalid/v1/chat/completions",
        "api_key":"fixture-key","format":"openai-responses","selected_model_id":"model-a",
        "max_tokens":8000,"timeout":73,"custom_headers":{"X-Fixture":"synthetic"},
        "model_context_limits":{"model-a":96000},"models":[{"id":"model-a","context_length":200000,
        "max_output_tokens":6000,"vision":true,"tool_calling":false,"reasoning":false}]}]}})
}

#[test]
fn custom_c2_runtime_resolves_exact_selection_and_limits() {
    let model = active(&custom_configuration()).expect("native custom runtime");
    assert_eq!(model["model"], "model-a");
    assert_eq!(model["model_source"], "custom");
    assert_eq!(model["custom_provider_id"], "relay-a");
    assert_eq!(model["provider"], "openai-responses");
    assert_eq!(model["base_url"], "https://synthetic.invalid/v1");
    assert_eq!(model["api_key"], "fixture-key");
    assert_eq!(model["max_tokens"], 6000);
    assert_eq!(model["request_timeout"], 73);
    assert_eq!(model["max_context_tokens"], 96000);
    assert_eq!(model["supports_vision"], true);
    assert_eq!(model["tool_calling"], false);
}

#[test]
fn custom_c2_capture_keeps_selection_only_and_resolves_current_credentials() {
    let defaults = custom_configuration();
    let snapshot = capture(&defaults);
    assert_eq!(
        snapshot["model_ref"],
        json!({"source":"custom","provider_id":"relay-a","model":"model-a","profile_id":""})
    );
    assert_eq!(
        snapshot["provider_settings"],
        json!({"max_tokens":8000,"timeout":73,"model_context_limits":{"model-a":96000}})
    );
    assert!(!snapshot.to_string().contains("fixture-key"));
    assert!(!snapshot.to_string().contains("synthetic.invalid"));
    let mut updated = defaults.clone();
    updated["custom_providers"]["providers"][0]["api_key"] = json!("fresh-key");
    let resolved = resolve(&updated, &snapshot).unwrap();
    assert_eq!(active(&resolved).unwrap()["api_key"], "fresh-key");
}

#[test]
fn custom_native_context_budget_uses_saved_model_capacity_without_raising_lower_limits() {
    let defaults = custom_configuration();
    let snapshot = capture(&defaults);
    let resolved = resolve(&defaults, &snapshot).unwrap();
    assert_eq!(resolved["max_context_tokens"], 96000);
    assert_eq!(
        crate::host::describe_context_usage(&[], &resolved)["max_tokens"],
        96000
    );

    let mut lower = snapshot.clone();
    lower["settings"]["max_context_tokens"] = json!(32000);
    assert_eq!(
        resolve(&defaults, &lower).unwrap()["max_context_tokens"],
        32000
    );

    let mut changed = defaults.clone();
    changed["custom_providers"]["providers"][0]["model_context_limits"]["model-a"] = json!(200000);
    assert_eq!(
        resolve(&changed, &snapshot).unwrap()["max_context_tokens"],
        96000
    );
}

#[test]
fn custom_c2_saved_missing_selection_is_repairable_without_replacement() {
    let defaults = custom_configuration();
    let mut snapshot = capture(&defaults);
    snapshot["model_ref"]["provider_id"] = json!("deleted-provider");
    snapshot["model_ref"]["model"] = json!("missing-model");
    assert!(resolve(&defaults, &snapshot).is_err());
    for purpose in [SelectionUse::State, SelectionUse::Catalog] {
        let state = resolve_selection(&defaults, &snapshot, purpose).unwrap();
        assert!(active(&state).is_none());
        assert_eq!(
            state["custom_providers"]["active_provider_id"],
            "deleted-provider"
        );
    }
}

#[test]
fn custom_c2_fresh_scope_read_and_first_add_preserve_original_absence() {
    let root = tempfile::Builder::new()
        .prefix("c2-fresh-red-")
        .tempdir_in(env!("CARGO_MANIFEST_DIR"))
        .unwrap();
    for scope in [
        "app/.reverie/config.json",
        "workspace/config.json",
        "aio/config.json",
    ] {
        let store = ConfigStore::at(root.path().join(scope));
        let legacy = root.path().join("app/.reverie/profiles");
        let before = store.load().unwrap();
        let snapshot = store
            .custom_snapshot(&legacy)
            .expect("pure custom read must accept original absence");
        assert!(!store.path.exists());
        assert!(!store.path.parent().unwrap().exists());
        let written = store.custom_add(&snapshot, &json!({"name":"Fresh Relay","base_url":"https://synthetic.invalid/v1","api_key":"fixture-key"})).unwrap();
        assert!(store.path.is_file());
        assert_eq!(written.effective["models"], before["models"]);
        let receipt: Value =
            serde_json::from_slice(&std::fs::read(&written.manifest).unwrap()).unwrap();
        assert_eq!(receipt["originals"][0]["before_sha256"], Value::Null);
        assert!(receipt["backups"].as_array().unwrap().is_empty());
        store.custom_restore(&legacy, &written.manifest).unwrap();
        assert!(!store.path.exists());
        assert_eq!(
            store.custom_snapshot(&legacy).unwrap().effective["models"],
            before["models"]
        );
    }
}
