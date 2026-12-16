use super::*;

#[test]
fn custom_provider_projection_normalizes_context_limits_and_headers_without_erasing_unknowns() {
    let raw = json!({
        "id":"relay", "future_provider":{"keep":[1]},
        "model_context_limits":{
            " Model-A ":"128k tokens", "Model-B":"1.2m", "Model-C":50000000,
            "too-small":999, "invalid":true, "empty":"", " ":128000
        },
        "custom_headers":{" X-Fixture ":" synthetic ", "":"invalid", "X-Blank":" \t "}
    });
    let before = raw.clone();
    let projected = project_record(&raw).unwrap();
    assert_eq!(
        projected["model_context_limits"],
        json!({"model-a":128000,"model-b":1200000,"model-c":10000000})
    );
    assert_eq!(
        projected["custom_headers"],
        json!({"X-Fixture":"synthetic"})
    );
    assert_eq!(projected["future_provider"], raw["future_provider"]);
    assert_eq!(raw, before);
}

#[test]
fn custom_provider_hydrate_inline_keeps_existing_catalog_inventory() {
    let root = tempfile::Builder::new()
        .prefix("inline-inventory-")
        .tempdir_in(env!("CARGO_MANIFEST_DIR"))
        .unwrap();
    let mut config = json!({"custom_providers":{"providers":[{
        "id":"relay", "models":[{"id":"flat-model","future_model":[1]}],
        "model_catalog":{"connection_key":"synthetic","models":[{"id":"catalog-model","future_model":[2]}],"future_catalog":[3]}
    }]}});
    let before = config["custom_providers"]["providers"][0]["model_catalog"].clone();
    hydrate(
        &root.path().join("config.json"),
        &root.path().join("legacy"),
        &mut config,
    )
    .unwrap();
    assert_eq!(
        config["custom_providers"]["providers"][0]["model_catalog"],
        before
    );
}

#[test]
fn custom_provider_hydrate_late_failure_keeps_entire_memory_value() {
    let root = tempfile::Builder::new()
        .prefix("atomic-memory-")
        .tempdir_in(env!("CARGO_MANIFEST_DIR"))
        .unwrap();
    let profiles = root.path().join("Providers");
    fs::create_dir_all(&profiles).unwrap();
    let profile = json!({"provider_id":"first","models":[{"id":"new","future_model":[1]}],"future_profile":[2]});
    fs::write(
        profiles.join("First.json"),
        serde_json::to_vec(&profile).unwrap(),
    )
    .unwrap();
    let mut config = json!({"custom_providers":{"providers":[
        {"id":"first","profile":"First.json","future_ref":[3]},
        {"id":"missing","profile":"Missing.json"}
    ]},"customProviders":{"future_alias":[4]},"future_root":[5]});
    let before = serde_json::to_vec(&config).unwrap();
    assert!(
        hydrate(
            &root.path().join("config.json"),
            &root.path().join("legacy"),
            &mut config
        )
        .is_err()
    );
    assert_eq!(serde_json::to_vec(&config).unwrap(), before);
}

#[test]
fn custom_provider_hydrate_no_section_is_a_noop_without_creating_paths() {
    let root = tempfile::Builder::new()
        .prefix("no-section-")
        .tempdir_in(env!("CARGO_MANIFEST_DIR"))
        .unwrap();
    let mut config = json!({"future_root":{"keep":[1]}});
    let before = config.clone();
    hydrate(
        &root.path().join("missing/config.json"),
        &root.path().join("missing/legacy"),
        &mut config,
    )
    .unwrap();
    assert_eq!(config, before);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn custom_provider_explicit_false_capabilities_win_over_feature_and_modality_guesses() {
    let catalog = json!([{"id":"gpt-5-fixture","capabilities":{"vision":false,"tools":false,"reasoning":false},
        "supported_features":["tools","reasoning"],"input_modalities":["image"],"reasoning_levels":["high"]}]);
    let model = parse_catalog(&catalog).unwrap().remove(0);
    assert_eq!(model["vision"], false);
    assert_eq!(model["tool_calling"], false);
    assert_eq!(model["reasoning"], false);
}

#[test]
#[ignore = "executed by the isolated independent-process verifier with synthetic fixture paths"]
fn custom_provider_hydrate_independent_process_probe() {
    let index = std::env::var_os("REVERIE_C0_TEST_INDEX").expect("probe fixture index is required");
    let legacy =
        std::env::var_os("REVERIE_C0_TEST_LEGACY").expect("probe explicit legacy root is required");
    let expect_error = std::env::var("REVERIE_C0_TEST_EXPECT_ERROR").unwrap_or_default() == "1";
    let bytes = fs::read(&index).unwrap();
    let raw: Value =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)).unwrap();
    let mut effective = raw.clone();
    let result = hydrate(Path::new(&index), Path::new(&legacy), &mut effective);
    assert_eq!(result.is_err(), expect_error);
    if expect_error {
        assert_eq!(effective, raw);
    }
    println!(
        "C0_PROBE_JSON={}",
        json!({"pid":std::process::id(),"ok":result.is_ok(),
        "error_kind":result.err().map(|error|format!("{:?}",error.kind())),"effective":effective})
    );
}

#[test]
fn tagged_custom_catalog_is_bound_to_current_connection_without_erasing_raw_evidence() {
    let mut raw = json!({"id":"identity-catalog", "base_url":"https://identity.invalid/root", "api_key":"SYNTHETIC_CATALOG_KEY", "format":"openai-chat", "models":[{"id":"legacy-flat","unknown":[1]}]});
    let key = "acc9f097e5999145b740d240ad967d5ce674c6609f1bb047e3b995bafd3224ff";
    for snapshot in [
        json!({}),
        json!({"models":[{"id":"stale"}]}),
        json!({"connection_key":"","models":[]}),
        json!({"connection_key":"different","models":[{"id":"stale"}]}),
        json!({"connection_key":7,"models":[]}),
        json!({"connection_key":"", "key":key, "models":[{"id":"stale"}]}),
        json!({"connection_key":null, "key":key, "models":[{"id":"stale"}]}),
        json!({"connection_key":key,"models":"invalid"}),
    ] {
        raw["model_catalog"] = snapshot;
        let before = serde_json::to_vec(&raw).unwrap();
        let projected = project_record(&raw).unwrap();
        assert_eq!(projected["models"], json!([]));
        assert_eq!(projected["model_catalog"], raw["model_catalog"]);
        assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
    }
    for field in ["connection_key", "key"] {
        raw["model_catalog"] =
            json!({"models":[{"id":"current","future":[2]}],"future_catalog":[3]});
        raw["model_catalog"][field] = json!(key);
        let projected = project_record(&raw).unwrap();
        assert_eq!(projected["models"], raw["model_catalog"]["models"]);
        assert_eq!(projected["model_catalog"], raw["model_catalog"]);
    }
    raw["model_catalog"] = json!({"connection_key":key,"models":[]});
    assert_eq!(project_record(&raw).unwrap()["models"], json!([]));
    raw["model_catalog"]["models"] = json!([{"id":"current"}]);
    for (field, value) in [
        ("base_url", "https://another.invalid"),
        ("api_key", "DIFFERENT_SYNTHETIC_KEY"),
        ("format", "anthropic"),
    ] {
        let mut changed = raw.clone();
        changed[field] = json!(value);
        assert_eq!(project_record(&changed).unwrap()["models"], json!([]));
        assert_eq!(changed["model_catalog"], raw["model_catalog"]);
    }
}

#[test]
fn only_non_dictionary_custom_catalogs_keep_the_legacy_flat_inventory() {
    let raw = json!({"id":"legacy-catalog", "models":[{"id":"flat","future_model":[1]}]});
    assert_eq!(project_record(&raw).unwrap()["models"], raw["models"]);
    for value in [json!(null), json!([]), json!("unknown")] {
        let mut legacy = raw.clone();
        legacy["model_catalog"] = value;
        assert_eq!(project_record(&legacy).unwrap()["models"], raw["models"]);
    }
}

#[test]
fn tagged_catalog_mismatch_never_executes_the_stale_selected_model() {
    let raw = json!({"id":"identity-runtime", "base_url":"https://identity.invalid/root", "api_key":"SYNTHETIC_CATALOG_KEY", "format":"openai-chat", "selected_model_id":"legacy-flat", "models":[{"id":"legacy-flat","display_name":"original"}]});
    let mut config = json!({"active_model_source":"custom", "custom_providers":{"active_provider_id":"identity-runtime","providers":[raw]}});
    assert!(
        crate::models::active_for_execution(&config)
            .unwrap()
            .is_some()
    );
    config["custom_providers"]["providers"][0]["model_catalog"] =
        json!({"connection_key":"a-different-account", "models":[{"id":"legacy-flat"}]});
    let before = serde_json::to_vec(&config).unwrap();
    let result = crate::models::active_for_execution(&config);
    assert!(
        result.is_err(),
        "stale inventory became an executable model: {result:?}"
    );
    assert_eq!(serde_json::to_vec(&config).unwrap(), before);
}
