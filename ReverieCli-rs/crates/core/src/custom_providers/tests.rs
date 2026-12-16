use super::*;
use serde_json::{Value, json};

fn record_fixture() -> Value {
    json!({
        "id": "relay-east",
        "name": "Relay East",
        "base_url": "https://relay.invalid/prefix",
        "api_key": "fixture-stored",
        "api_key_env": "REVERIE_C0_EXPLICIT_KEY",
        "format": "openai-chat",
        "enabled": true,
        "selected_model_id": "model-a",
        "selected_model_display_name": "Model A",
        "max_context_tokens": 128000,
        "max_tokens": 16384,
        "timeout": 60,
        "supports_vision": false,
        "thinking": true,
        "reasoning_effort": "max",
        "model_context_limits": {"model-a": 64000},
        "custom_headers": {"X-Fixture": "synthetic-header"},
        "models": [{"id": "model-a", "future_model": {"keep": [1, 2]}}],
        "models_synced_at": 12.5,
        "model_catalog": {"connection_key": "synthetic-identity", "future_catalog": ["keep"]},
        "future_provider": {"keep": {"nested": true}}
    })
}

fn create_payload() -> Value {
    json!({
        "name": "New Relay",
        "base_url": "https://new.invalid/prefix",
        "api_key": "fixture-new-key",
        "format": "openai-chat"
    })
}

#[test]
fn custom_header_edits_are_explicit_validated_and_hidden_from_public_views() {
    let mut record = record_fixture();
    let old = record["custom_headers"].clone();
    patch(&mut record, &json!({"patch":{"name":"Renamed"}})).unwrap();
    assert_eq!(record["custom_headers"], old);
    for value in [
        json!(null),
        json!([]),
        json!({"X-Test":7}),
        json!({"bad name":"x"}),
        json!({"X-Test":"line\r\ninjection"}),
        json!({"X-Test":"a","x-test":"b"}),
    ] {
        let before = record.clone();
        assert!(patch(&mut record, &json!({"patch":{"custom_headers":value}})).is_err());
        assert_eq!(record, before);
    }
    let headers = json!({"Authorization":"Bearer explicit-custom","X-Test":"  exact value  "});
    assert!(patch(&mut record, &json!({"patch":{"custom_headers":headers}})).unwrap());
    assert_eq!(record["custom_headers"], headers);
    assert!(
        crate::models::public_view(&record)
            .get("custom_headers")
            .is_none()
    );
    assert!(
        patch(
            &mut record,
            &json!({"patch":{},"clearFields":["custom_headers"]})
        )
        .unwrap()
    );
    assert_eq!(record["custom_headers"], json!({}));
    assert_eq!(record["api_key"], "fixture-stored");
}

#[test]
fn custom_provider_formats_normalize_canonical_names_aliases_and_persisted_fallback() {
    let cases = [
        ("openai-chat", "openai-chat"),
        ("openai-responses", "openai-responses"),
        ("anthropic", "anthropic"),
        ("gemini", "gemini"),
        ("openai", "openai-chat"),
        ("openai-sdk", "openai-chat"),
        ("openai-compatible", "openai-chat"),
        ("chat", "openai-chat"),
        ("chat-completions", "openai-chat"),
        ("chat.completions", "openai-chat"),
        ("completions", "openai-chat"),
        ("responses", "openai-responses"),
        ("openai-response", "openai-responses"),
        ("openai-res", "openai-responses"),
        ("claude", "anthropic"),
        ("messages", "anthropic"),
        ("anthropic-messages", "anthropic"),
        ("  OPENAI_RESPONSES  ", "openai-responses"),
        ("", "openai-chat"),
        ("future-persisted-format", "openai-chat"),
    ];
    for (raw, expected) in cases {
        assert_eq!(normalize_format(raw), expected, "format {raw:?}");
    }
}

#[test]
fn custom_provider_base_url_trims_repeated_endpoints_without_inventing_a_version() {
    let cases = [
        ("", ""),
        ("  \t  ", ""),
        ("relay.invalid", "https://relay.invalid"),
        ("relay.invalid/Tenant", "https://relay.invalid/Tenant"),
        (
            "  http://127.0.0.1:8123/custom///  ",
            "http://127.0.0.1:8123/custom",
        ),
        (
            "https://relay.invalid/v1/chat/completions/",
            "https://relay.invalid/v1",
        ),
        (
            "https://relay.invalid/Tenant/Responses/MESSAGES/models///",
            "https://relay.invalid/Tenant",
        ),
        (
            "https://relay.invalid/custom/completions",
            "https://relay.invalid/custom",
        ),
        (
            "https://relay.invalid/custom/chat",
            "https://relay.invalid/custom/chat",
        ),
    ];
    for (raw, expected) in cases {
        assert_eq!(base_url(raw), expected, "base URL {raw:?}");
    }
}

#[test]
fn custom_provider_models_url_preserves_prefixes_and_gemini_versions() {
    let cases = [
        (
            json!({"base_url": "relay.invalid/Tenant", "format": "openai-chat"}),
            "https://relay.invalid/Tenant/models",
        ),
        (
            json!({"base_url": "https://relay.invalid/v2/responses", "format": "openai-responses"}),
            "https://relay.invalid/v2/models",
        ),
        (
            json!({"base_url": "https://relay.invalid/v1/messages", "format": "anthropic"}),
            "https://relay.invalid/v1/models",
        ),
        (
            json!({"base_url": "https://relay.invalid/prefix", "format": "gemini"}),
            "https://relay.invalid/prefix/v1beta/models",
        ),
        (
            json!({"base_url": "https://relay.invalid/prefix/v1beta2/models", "format": "gemini"}),
            "https://relay.invalid/prefix/v1beta2/models",
        ),
        (
            json!({"base_url": "https://relay.invalid/prefix/v2alpha3", "format": "gemini"}),
            "https://relay.invalid/prefix/v2alpha3/models",
        ),
        (json!({"base_url": "", "format": "openai-chat"}), ""),
    ];
    for (record, expected) in cases {
        assert_eq!(models_url(&record).unwrap(), expected);
    }
}

#[test]
fn custom_provider_record_projection_overlays_defaults_without_changing_raw_input() {
    let raw = json!({"id": "  Relay One  ", "future_provider": {"keep": [1, 2]}});
    let before = serde_json::to_vec(&raw).unwrap();
    let projected = project_record(&raw).unwrap();
    let defaults = json!({
        "id": "relay-one",
        "name": "relay-one",
        "base_url": "",
        "api_key": "",
        "api_key_env": "",
        "format": "openai-chat",
        "enabled": true,
        "selected_model_id": "",
        "selected_model_display_name": "",
        "max_context_tokens": 128000,
        "max_tokens": 16384,
        "timeout": 60,
        "supports_vision": false,
        "thinking": true,
        "reasoning_effort": "max",
        "model_context_limits": {},
        "custom_headers": {},
        "models": []
    });
    for (field, expected) in defaults.as_object().unwrap() {
        assert_eq!(&projected[field], expected, "default field {field}");
    }
    assert_eq!(projected["models_synced_at"].as_f64(), Some(0.0));
    assert_eq!(projected["future_provider"], json!({"keep": [1, 2]}));
    assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
}

#[test]
fn custom_provider_record_projection_normalizes_effective_values_and_retains_nested_unknowns() {
    let mut raw = json!({
        "id": "relay-east",
        "name": "  Relay East  ",
        "base_url": "relay.invalid/tenant/responses/",
        "api_key": "  fixture-stored  ",
        "api_key_env": " REVERIE_C0_EXPLICIT_KEY ",
        "format": "future-persisted-format",
        "thinking": "off",
        "reasoning_effort": "high",
        "max_context_tokens": 0,
        "max_tokens": -4,
        "timeout": "not-a-number",
        "models": [{"id": "model-a", "future_model": {"deep": [3]}}],
        "model_catalog": {"future_catalog": {"deep": [4]}},
        "future_provider": {"deep": [5]}
    });
    raw["model_catalog"]["connection_key"] = json!(catalog::connection_key(&raw).unwrap());
    raw["model_catalog"]["models"] = raw["models"].clone();
    let before = serde_json::to_vec(&raw).unwrap();
    let projected = project_record(&raw).unwrap();
    assert_eq!(projected["name"], "Relay East");
    assert_eq!(projected["base_url"], "https://relay.invalid/tenant");
    assert_eq!(projected["api_key"], "fixture-stored");
    assert_eq!(projected["api_key_env"], "REVERIE_C0_EXPLICIT_KEY");
    assert_eq!(projected["format"], "openai-chat");
    assert_eq!(projected["thinking"], false);
    assert_eq!(projected["reasoning_effort"], "off");
    assert_eq!(projected["max_context_tokens"], 128000);
    assert_eq!(projected["max_tokens"], 16384);
    assert_eq!(projected["timeout"], 60);
    assert_eq!(projected["models"][0]["future_model"], json!({"deep": [3]}));
    assert_eq!(
        projected["model_catalog"]["future_catalog"],
        json!({"deep": [4]})
    );
    assert_eq!(projected["future_provider"], json!({"deep": [5]}));
    assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
}

#[test]
fn custom_provider_section_projection_accepts_mapping_ids_and_preserves_section_fields() {
    assert_eq!(
        project_section(&json!({})).unwrap(),
        json!({"active_provider_id": "", "providers": []})
    );
    let raw = json!({
        "active_provider_id": "stable-id",
        "providers": {
            "alpha": {"name": "Alpha", "future_provider": [1]},
            "map-key": {"id": "Stable ID", "name": "Beta", "future_provider": [2]}
        },
        "future_section": {"deep": [3]}
    });
    let before = serde_json::to_vec(&raw).unwrap();
    let projected = project_section(&raw).unwrap();
    let providers = projected["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 2);
    let alpha = providers.iter().find(|row| row["id"] == "alpha").unwrap();
    let beta = providers
        .iter()
        .find(|row| row["id"] == "stable-id")
        .unwrap();
    assert_eq!(alpha["name"], "Alpha");
    assert_eq!(alpha["future_provider"], json!([1]));
    assert_eq!(beta["name"], "Beta");
    assert_eq!(beta["future_provider"], json!([2]));
    assert_eq!(projected["active_provider_id"], "stable-id");
    assert_eq!(projected["future_section"], json!({"deep": [3]}));
    assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
}

#[test]
fn custom_provider_projection_rejects_malformed_or_duplicate_records_without_repairing_input() {
    for raw in [json!(null), json!([]), json!({}), json!({"name": "中文"})] {
        let before = serde_json::to_vec(&raw).unwrap();
        assert!(project_record(&raw).is_err());
        assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
    }
    for raw in [
        json!({"providers": "not-a-list"}),
        json!({"providers": [null]}),
        json!({"providers": {"alpha": "not-a-record"}}),
        json!({"providers": [{"id": "Relay East"}, {"id": "relay-east"}]}),
        json!({"providers": {"alpha": {"id": "same"}, "beta": {"id": "Same"}}}),
    ] {
        let before = serde_json::to_vec(&raw).unwrap();
        assert!(project_section(&raw).is_err());
        assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
    }
}

#[test]
fn custom_provider_projection_keeps_all_historic_records_above_the_creation_cap() {
    let providers: Vec<Value> = (0..65)
        .map(|index| json!({"id": format!("p{index}"), "future_provider": index}))
        .collect();
    let raw = json!({"providers": providers, "future_section": "keep"});
    let before = serde_json::to_vec(&raw).unwrap();
    let projected = project_section(&raw).unwrap();
    assert_eq!(projected["providers"].as_array().unwrap().len(), 65);
    assert_eq!(projected["providers"][64]["id"], "p64");
    assert_eq!(projected["providers"][64]["future_provider"], 64);
    assert_eq!(projected["future_section"], "keep");
    assert_eq!(serde_json::to_vec(&raw).unwrap(), before);
}

#[test]
fn custom_provider_find_prefers_exact_matches_and_rejects_ambiguous_prefixes() {
    let section = json!({"providers": [
        {"id": "alpha", "name": "Alpha Gateway"},
        {"id": "alpine", "name": "Alpine Gateway"},
        {"id": "beta", "name": "Quiet Harbor"}
    ]});
    let before = serde_json::to_vec(&section).unwrap();
    for (reference, expected_id) in [
        ("alpha", "alpha"),
        ("  ALPHA GATEWAY  ", "alpha"),
        ("alpIN", "alpine"),
        ("harbor", "beta"),
    ] {
        assert_eq!(find(&section, reference).unwrap()["id"], expected_id);
    }
    for reference in ["", "al", "missing"] {
        assert!(find(&section, reference).is_err());
    }
    assert_eq!(serde_json::to_vec(&section).unwrap(), before);
}

#[test]
fn custom_provider_create_derives_ascii_slug_and_caps_it_at_48_characters() {
    for (name, expected_id) in [
        ("  North Gateway / 2  ", "north-gateway-2"),
        (
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            "abcdefghijklmnopqrstuvwxyz-abcdefghijklmnopqrstu",
        ),
    ] {
        let section = json!({"providers": [], "future_section": "keep"});
        let before = serde_json::to_vec(&section).unwrap();
        let mut payload = create_payload();
        payload["name"] = json!(name);
        let created = create(&section, &payload).unwrap();
        assert_eq!(created["id"], expected_id);
        assert_eq!(created["name"], name.trim());
        assert_eq!(created["selected_model_id"], "");
        assert_eq!(created["models"], json!([]));
        assert_eq!(serde_json::to_vec(&section).unwrap(), before);
    }
}

#[test]
fn custom_provider_create_rejects_missing_inputs_and_invalid_env_names() {
    for (field, value) in [
        ("name", json!("  ")),
        ("name", json!("中文")),
        ("name", json!("---")),
        ("base_url", json!(" \t ")),
        ("api_key", json!(" \t ")),
        ("api_key_env", json!("BAD-NAME")),
        ("api_key_env", json!("1TOKEN")),
        ("api_key_env", json!("env:TOKEN")),
    ] {
        let section = json!({"providers": [], "future_section": "keep"});
        let before = serde_json::to_vec(&section).unwrap();
        let mut payload = create_payload();
        payload[field] = value;
        assert!(create(&section, &payload).is_err(), "invalid field {field}");
        assert_eq!(serde_json::to_vec(&section).unwrap(), before);
    }
}

#[test]
fn custom_provider_create_rejects_reserved_names_and_normalized_duplicate_ids() {
    for name in [
        "standard",
        "custom",
        "codex",
        "aihubmix",
        "agnes",
        "sensenova",
        "nvidia",
        "modelscope",
        "gemini",
        "opencode",
    ] {
        let mut payload = create_payload();
        payload["name"] = json!(name.to_uppercase());
        assert!(create(&json!({"providers": []}), &payload).is_err());
    }
    let section = json!({"providers": [{"id": "New Relay", "name": "Old Display Name"}]});
    let before = serde_json::to_vec(&section).unwrap();
    assert!(create(&section, &create_payload()).is_err());
    assert_eq!(serde_json::to_vec(&section).unwrap(), before);
}

#[test]
fn custom_provider_create_allows_the_64th_record_and_rejects_the_65th() {
    let providers: Vec<Value> = (0..64)
        .map(|index| json!({"id": format!("p{index}")}))
        .collect();
    let below_limit = json!({"providers": &providers[..63]});
    assert_eq!(
        create(&below_limit, &create_payload()).unwrap()["id"],
        "new-relay"
    );
    let at_limit = json!({"providers": providers});
    let before = serde_json::to_vec(&at_limit).unwrap();
    assert!(create(&at_limit, &create_payload()).is_err());
    assert_eq!(serde_json::to_vec(&at_limit).unwrap(), before);
}

#[test]
fn custom_provider_create_explicit_env_clears_literal_key_and_accepts_format_aliases() {
    let created = create(
        &json!({"providers": []}),
        &json!({
            "name": "  New Relay  ",
            "base_url": "new.invalid/custom/responses/",
            "api_key": "fixture-ignored-literal",
            "api_key_env": "  _REVERIE_C0_KEY_2  ",
            "provider_format": "RESPONSES"
        }),
    )
    .unwrap();
    assert_eq!(created["id"], "new-relay");
    assert_eq!(created["name"], "New Relay");
    assert_eq!(created["base_url"], "https://new.invalid/custom");
    assert_eq!(created["api_key"], "");
    assert_eq!(created["api_key_env"], "_REVERIE_C0_KEY_2");
    assert_eq!(created["format"], "openai-responses");

    let fallback = create(
        &json!({"providers": []}),
        &json!({
            "name": "Env Only Relay",
            "base_url": "new.invalid/custom",
            "api_key_env": "REVERIE_C0_EXPLICIT_KEY",
            "format": "future-mutation-format"
        }),
    )
    .unwrap();
    assert_eq!(fallback["api_key"], "");
    assert_eq!(fallback["api_key_env"], "REVERIE_C0_EXPLICIT_KEY");
    assert_eq!(fallback["format"], "openai-chat");
}

#[test]
fn custom_provider_key_stored_value_wins_without_querying_environment() {
    let record = json!({
        "id": "relay-east",
        "api_key": " \tfixture-stored\n ",
        "api_key_env": "REVERIE_C0_EXPLICIT_KEY"
    });
    let resolved = api_key_with(&record, |_| {
        panic!("stored key must avoid environment lookup")
    });
    assert_eq!(
        resolved,
        ("config".to_owned(), Some("fixture-stored".to_owned()))
    );
}

#[test]
fn custom_provider_key_explicit_env_wins_and_trims_its_name_and_value() {
    let record = json!({
        "id": "relay-east",
        "api_key": " \t ",
        "api_key_env": " REVERIE_C0_EXPLICIT_KEY "
    });
    let resolved = api_key_with(&record, |name| match name {
        "REVERIE_C0_EXPLICIT_KEY" => Some(" \tfixture-explicit\n ".to_owned()),
        _ => panic!("resolved explicit key must avoid fallback lookup"),
    });
    assert_eq!(
        resolved,
        ("env".to_owned(), Some("fixture-explicit".to_owned()))
    );
}

#[test]
fn custom_provider_key_falls_back_to_derived_name_or_reports_none_when_unset() {
    for explicit in [None, Some(" \t ".to_owned())] {
        let record = json!({
            "id": "relay.east--2",
            "api_key_env": "REVERIE_C0_EXPLICIT_KEY"
        });
        let resolved = api_key_with(&record, |name| match name {
            "REVERIE_C0_EXPLICIT_KEY" => explicit.clone(),
            "REVERIE_RELAY_EAST_2_API_KEY" => Some(" fixture-derived ".to_owned()),
            _ => panic!("unexpected synthetic key reference"),
        });
        assert_eq!(
            resolved,
            ("env".to_owned(), Some("fixture-derived".to_owned()))
        );
    }
    let derived_only = api_key_with(&json!({"id": "relay-east"}), |name| match name {
        "REVERIE_RELAY_EAST_API_KEY" => Some("fixture-derived".to_owned()),
        _ => panic!("unexpected synthetic key reference"),
    });
    assert_eq!(
        derived_only,
        ("env".to_owned(), Some("fixture-derived".to_owned()))
    );
    for record in [
        json!({}),
        json!({"id": "relay-east", "api_key": " ", "api_key_env": "REVERIE_C0_EXPLICIT_KEY"}),
    ] {
        assert_eq!(
            api_key_with(&record, |_| Some(" \t ".to_owned())),
            ("none".to_owned(), None)
        );
    }
}

#[test]
fn custom_provider_catalog_accepts_list_envelopes_and_authoritative_empty_lists() {
    for payload in [
        json!(["model-a"]),
        json!({"data": ["model-a"]}),
        json!({"models": ["model-a"]}),
        json!({"results": ["model-a"]}),
        json!({"data": "not-a-list", "models": ["model-a"]}),
    ] {
        let rows = parse_catalog(&payload).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "model-a");
    }
    for payload in [json!([]), json!({"data": [], "models": ["ignored"]})] {
        assert!(parse_catalog(&payload).unwrap().is_empty());
    }
    for payload in [
        json!(null),
        json!({}),
        json!({"data": {"id": "not-a-list"}}),
    ] {
        assert!(parse_catalog(&payload).is_err());
    }
}

#[test]
fn custom_provider_catalog_normalizes_identity_fields_and_retains_unknown_metadata() {
    let payload = json!({"data": [
        {
            "id": "  z-model  ", "model": "ignored-model", "name": "Ignored Name",
            "display_name": "  Published Z  ", "description": "  Description  ",
            "owned_by": "  Fixture Owner  ", "catalog_source": "  synthetic  ",
            "future_catalog": {"deep": [1, {"keep": true}]}
        },
        {"id": "", "model": "  b-model  ", "name": "  Model B  "},
        {"name": "  a-model  "}
    ]});
    let before = serde_json::to_vec(&payload).unwrap();
    let rows = parse_catalog(&payload).unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["a-model", "b-model", "z-model"]
    );
    assert_eq!(rows[0]["display_name"], "a-model");
    assert_eq!(rows[1]["display_name"], "Model B");
    assert_eq!(rows[2]["display_name"], "Published Z");
    assert_eq!(rows[2]["description"], "Description");
    assert_eq!(rows[2]["owned_by"], "Fixture Owner");
    assert_eq!(rows[2]["catalog_source"], "synthetic");
    assert_eq!(
        rows[2]["future_catalog"],
        json!({"deep": [1, {"keep": true}]})
    );
    assert_eq!(serde_json::to_vec(&payload).unwrap(), before);
}

#[test]
fn custom_provider_catalog_deduplicates_case_insensitively_keeps_first_and_skips_bad_rows() {
    let rows = parse_catalog(&json!([
        {"id": "Zulu", "display_name": "First Z", "future": 1},
        "beta",
        {"id": "zulu", "display_name": "Second Z", "future": 2},
        "ALPHA",
        123,
        null,
        {},
        {"id": " \t "}
    ]))
    .unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["ALPHA", "beta", "Zulu"]
    );
    assert_eq!(rows[2]["display_name"], "First Z");
    assert_eq!(rows[2]["future"], 1);
}

#[test]
fn custom_provider_catalog_resolves_token_aliases_and_keeps_absent_limits_null() {
    let rows = parse_catalog(&json!([
        {"id": "a", "context_length": 11000, "context_window": 99999, "max_output_tokens": 1100, "max_tokens": 9999},
        {"id": "b", "context_window": 22000, "max_output_length": 2200},
        {"id": "c", "max_context_tokens": "33000", "max_tokens": "3300"},
        {"id": "d", "max_input_tokens": 44000},
        {"id": "e", "context_length": -1, "max_output_tokens": "invalid"},
        {"id": "f"}
    ])).unwrap();
    for (index, context, output) in [
        (0, json!(11000), json!(1100)),
        (1, json!(22000), json!(2200)),
        (2, json!(33000), json!(3300)),
        (3, json!(44000), Value::Null),
        (4, Value::Null, Value::Null),
        (5, Value::Null, Value::Null),
    ] {
        assert_eq!(rows[index]["context_length"], context);
        assert_eq!(rows[index]["max_output_tokens"], output);
    }
}

#[test]
fn custom_provider_catalog_distinguishes_capability_silence_false_and_name_inference() {
    let rows = parse_catalog(&json!([
        {"id": "a-gpt-5", "vision": true, "capabilities": {"vision": false, "reasoning": false, "tools": false}},
        {"id": "b-gpt-5"},
        {"id": "c-plain", "architecture": {"input_modalities": ["text", "image"]}},
        {"id": "d-image-output", "output_modalities": ["image"]},
        {"id": "e-depth", "reasoning_efforts": {"levels": ["high", "low", "HIGH"], "default": "low"}}
    ])).unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["vision"], false);
    assert_eq!(rows[0]["reasoning"], false);
    assert_eq!(rows[0]["tool_calling"], false);
    assert_eq!(rows[1]["vision"], true);
    assert!(rows[1]["reasoning"].is_null());
    assert_eq!(rows[1]["tool_calling"], true);
    assert_eq!(rows[1]["catalog_source"], "api");
    assert_eq!(rows[2]["vision"], true);
    assert_eq!(rows[3]["id"], "d-image-output");
    assert_eq!(rows[4]["reasoning"], true);
    assert_eq!(rows[4]["reasoning_levels"], json!(["low", "high"]));
    assert_eq!(rows[4]["reasoning_default"], "low");
}

#[test]
fn custom_provider_patch_rename_preserves_stable_id_and_unrelated_raw_fields() {
    let mut record = record_fixture();
    let mut expected = record.clone();
    expected["name"] = json!("Renamed Relay");
    assert!(
        !patch(
            &mut record,
            &json!({"patch": {"name": "  Renamed Relay  "}})
        )
        .unwrap()
    );
    assert_eq!(record, expected);
    assert_eq!(record["id"], "relay-east");
}

#[test]
fn custom_provider_patch_omitted_or_whitespace_key_preserves_the_stored_value() {
    for payload in [
        json!({"patch": {}}),
        json!({"patch": {"api_key": " \t\n "}}),
    ] {
        let mut record = record_fixture();
        let before = serde_json::to_vec(&record).unwrap();
        assert!(!patch(&mut record, &payload).unwrap());
        assert_eq!(serde_json::to_vec(&record).unwrap(), before);
    }
}

#[test]
fn custom_provider_patch_literal_key_update_retains_the_existing_env_reference() {
    let mut record = record_fixture();
    let mut expected = record.clone();
    expected["api_key"] = json!("fixture-replacement");
    assert!(
        patch(
            &mut record,
            &json!({"patch": {"api_key": " fixture-replacement "}})
        )
        .unwrap()
    );
    assert_eq!(record, expected);
    assert_eq!(record["api_key_env"], "REVERIE_C0_EXPLICIT_KEY");
}

#[test]
fn custom_provider_patch_explicit_env_clears_literal_key_and_empty_env_removes_reference() {
    let mut record = record_fixture();
    let mut expected = record.clone();
    expected["api_key"] = json!("");
    expected["api_key_env"] = json!("_REVERIE_C0_REPLACEMENT_2");
    assert!(
        patch(
            &mut record,
            &json!({"patch": {"api_key_env": " _REVERIE_C0_REPLACEMENT_2 "}})
        )
        .unwrap()
    );
    assert_eq!(record, expected);

    expected["api_key_env"] = json!("");
    assert!(patch(&mut record, &json!({"patch": {"api_key_env": " \t "}})).unwrap());
    assert_eq!(record, expected);
}

#[test]
fn custom_provider_patch_explicit_clear_removes_only_the_literal_key() {
    let mut record = record_fixture();
    let mut expected = record.clone();
    expected["api_key"] = json!("");
    let sync_required = patch(
        &mut record,
        &json!({"patch": {}, "clearFields": ["api_key"]}),
    )
    .unwrap();
    assert!(!sync_required);
    assert_eq!(record, expected);
    assert_eq!(record["api_key_env"], "REVERIE_C0_EXPLICIT_KEY");
}

#[test]
fn custom_provider_patch_key_clear_preserves_a_simultaneous_connection_refresh() {
    let mut record = record_fixture();
    let mut expected = record.clone();
    expected["base_url"] = json!("https://new.invalid/prefix");
    expected["api_key"] = json!("");
    assert!(
        patch(
            &mut record,
            &json!({"patch": {"base_url": "new.invalid/prefix"}, "clearFields": ["api_key"]})
        )
        .unwrap()
    );
    assert_eq!(record, expected);
}

#[test]
fn custom_provider_patch_rejects_unsupported_or_invalid_edits_atomically() {
    for payload in [
        json!({"patch": {"name": "Changed", "custom_headers": {"bad name": "blocked"}}}),
        json!({"patch": {"name": "Changed", "unknown_field": {"X-New": "blocked"}}}),
        json!({"patch": {"name": "Changed", "id": "replacement-id"}}),
        json!({"patch": {"name": " \t "}}),
        json!({"patch": {"name": "Changed", "base_url": " "}}),
        json!({"patch": {"name": "Changed", "api_key_env": "BAD-NAME"}}),
        json!({"patch": {"name": "Changed", "api_key_env": "1TOKEN"}}),
        json!({"patch": {"name": "Changed", "reasoning_effort": "unrecognized-depth"}}),
        json!({"patch": {"name": "Changed"}, "clearFields": ["base_url"]}),
        json!({"patch": {"name": "Changed"}, "clearFields": ["api_key", "name"]}),
    ] {
        let mut record = record_fixture();
        let before = serde_json::to_vec(&record).unwrap();
        assert!(patch(&mut record, &payload).is_err());
        assert_eq!(serde_json::to_vec(&record).unwrap(), before);
    }
}

#[test]
fn custom_provider_patch_connection_change_flag_uses_normalized_identity() {
    for (payload, expected_changed, field, expected_value) in [
        (
            json!({"patch": {"base_url": "relay.invalid/prefix/chat/completions/"}}),
            false,
            "base_url",
            json!("https://relay.invalid/prefix"),
        ),
        (
            json!({"patch": {"format": "OPENAI"}}),
            false,
            "format",
            json!("openai-chat"),
        ),
        (
            json!({"patch": {"api_key": " fixture-stored "}}),
            false,
            "api_key",
            json!("fixture-stored"),
        ),
        (
            json!({"patch": {"enabled": false}}),
            false,
            "enabled",
            json!(false),
        ),
        (
            json!({"patch": {"base_url": "new.invalid/tenant"}}),
            true,
            "base_url",
            json!("https://new.invalid/tenant"),
        ),
        (
            json!({"patch": {"api_key": "fixture-rotated"}}),
            true,
            "api_key",
            json!("fixture-rotated"),
        ),
        (
            json!({"patch": {"api_key_env": "REVERIE_C0_CHANGED_KEY"}}),
            true,
            "api_key_env",
            json!("REVERIE_C0_CHANGED_KEY"),
        ),
        (
            json!({"patch": {"format": "responses"}}),
            true,
            "format",
            json!("openai-responses"),
        ),
    ] {
        let mut record = record_fixture();
        assert_eq!(patch(&mut record, &payload).unwrap(), expected_changed);
        assert_eq!(record[field], expected_value);
    }

    let mut record = record_fixture();
    record["format"] = json!("anthropic");
    assert!(
        patch(
            &mut record,
            &json!({"patch": {"format": "future-mutation-format"}})
        )
        .unwrap()
    );
    assert_eq!(record["format"], "openai-chat");
}

#[test]
fn custom_provider_patch_keeps_thinking_and_reasoning_depth_coherent() {
    let mut record = record_fixture();
    assert!(!patch(&mut record, &json!({"patch": {"thinking": false}})).unwrap());
    assert_eq!(record["thinking"], false);
    assert_eq!(record["reasoning_effort"], "off");
    assert!(!patch(&mut record, &json!({"patch": {"thinking": true}})).unwrap());
    assert_eq!(record["thinking"], true);
    assert_eq!(record["reasoning_effort"], "max");
    assert!(!patch(&mut record, &json!({"patch": {"reasoning_effort": "off"}})).unwrap());
    assert_eq!(record["thinking"], false);
    assert_eq!(record["reasoning_effort"], "off");
    assert!(!patch(&mut record, &json!({"patch": {"reasoning_effort": "high"}})).unwrap());
    assert_eq!(record["thinking"], true);
    assert_eq!(record["reasoning_effort"], "high");
}
