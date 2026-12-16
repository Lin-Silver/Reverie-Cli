use super::*;
use serde_json::{Value, json};

fn has(result: &MediaMigration, field: &str, code: &str) -> bool {
    result
        .needs_attention
        .iter()
        .any(|item| item.field == field && item.code == code)
}

#[test]
fn migration_only_reads_active_image_subconfig_and_never_mutates_input() {
    let original = json!({
        "text_to_image":{"enabled":true,"active_source":"aihubmix",
            "aihubmix":{"base_url":"https://images.example/v1","api_url":"https://wrong.example/v1","api_key":"media-key","default_model":"image-model"},
            "agnes":{"api_key":"inactive-image-secret","base_url":"https://inactive.example/v1"}},
        "aihubmix":{"api_key":"chat-key","api_url":"https://chat-wrong.example/v1"},
        "agnes":{"api_key":"video-chat-key"},
        "text_to_video":{"active_source":"agnes","agnes":{"base_url":"https://old-video.example/v1","api_key":"old-video-secret","default_model":"agnes-video"}}
    });
    let before = serde_json::to_vec(&original).unwrap();
    let migrated = migrate_legacy_media(&original);
    assert!(migrated.text_to_image.enabled);
    assert_eq!(migrated.text_to_image.base_url, "https://images.example/v1");
    assert_eq!(migrated.text_to_image.api_key, "media-key");
    assert_eq!(migrated.text_to_image.default_model, "image-model");
    assert!(migrated.text_to_video.enabled);
    assert_eq!(
        migrated.text_to_video.base_url,
        "https://old-video.example/v1"
    );
    assert_eq!(migrated.text_to_video.api_key, "video-chat-key");
    assert_eq!(
        serde_json::to_value(migrated.text_to_video.api_format).unwrap(),
        "agnes"
    );
    let candidate = serde_json::to_string(&migrated).unwrap();
    assert!(!candidate.contains("inactive-image-secret"));
    assert!(
        !serde_json::to_string(&migrated.text_to_image)
            .unwrap()
            .contains("video-chat-key")
    );
    assert!(!candidate.contains("old-video-secret"));
    assert_eq!(serde_json::to_vec(&original).unwrap(), before);
}

#[test]
fn migration_preserves_frozen_defaults_when_media_urls_are_missing() {
    for (source, url) in [
        ("aihubmix", "https://aihubmix.com/v1"),
        ("pollinations", "https://gen.pollinations.ai/v1"),
        ("agnes", "https://apihub.agnes-ai.com/v1"),
        ("sensenova", "https://token.sensenova.cn/v1"),
    ] {
        let mut original = json!({"text_to_image":{"enabled":true,"active_source":source}});
        original["text_to_image"][source] = json!({"default_model":"configured-model"});
        original[source] =
            json!({"api_url":"https://wrong-chat.example/v1","api_key":"same-source-chat-key"});
        let migrated = migrate_legacy_media(&original);
        assert_eq!(migrated.text_to_image.base_url, url, "source={source}");
        assert_eq!(
            migrated.text_to_image.api_key,
            if source == "pollinations" {
                ""
            } else {
                "same-source-chat-key"
            }
        );
        assert_eq!(migrated.text_to_image.default_model, "configured-model");
    }
}

#[test]
fn migration_preserves_explicit_environment_references_and_media_priority() {
    for (media, chat, expected_key, expected_env) in [
        (
            json!({"api_key_env":"MEDIA_IMAGE_KEY"}),
            json!({"api_key":"chat-value","api_key_env":"CHAT_KEY"}),
            "",
            "MEDIA_IMAGE_KEY",
        ),
        (
            json!({"api_key":"media-value","api_key_env":"MEDIA_IMAGE_KEY"}),
            json!({"api_key":"chat-value"}),
            "media-value",
            "MEDIA_IMAGE_KEY",
        ),
        (json!({}), json!({"api_key_env":"CHAT_KEY"}), "", "CHAT_KEY"),
    ] {
        let mut original = json!({"text_to_image":{"enabled":true,"active_source":"aihubmix"}});
        original["text_to_image"]["aihubmix"] = media;
        original["aihubmix"] = chat;
        let migrated = migrate_legacy_media(&original);
        assert_eq!(migrated.text_to_image.api_key, expected_key);
        assert_eq!(migrated.text_to_image.api_key_env, expected_env);
    }
}

#[test]
fn migration_does_not_guess_sources_or_resolve_implicit_secret_fallbacks() {
    for section in [
        json!({}),
        json!({"active_source":"local","models":["local-asset"]}),
        json!({"active_source":"unknown"}),
    ] {
        let migrated = migrate_legacy_media(
            &json!({"text_to_image":section,"agnes":{"api_key":"secret-remnant"}}),
        );
        assert!(!migrated.text_to_image.enabled);
        assert!(migrated.text_to_image.api_key.is_empty());
        assert!(migrated.text_to_image.base_url.is_empty());
        assert!(!migrated.needs_attention.is_empty());
    }
    let migrated = migrate_legacy_media(
        &json!({"text_to_image":{"active_source":"pollinations","pollinations":{"default_model":"flux"}}}),
    );
    assert!(has(
        &migrated,
        "text_to_image.api_key",
        "legacy_key_reference_required"
    ));
    let diagnostics = serde_json::to_string(&migrated.needs_attention).unwrap();
    assert!(!diagnostics.contains("secret"));
}

#[test]
fn migration_keeps_independent_generic_configs_and_marks_invalid_fields() {
    let original = json!({
        "text_to_image":{"enabled":true,"api_format":"openai","base_url":"https://img.example/v2","api_key":"image-key","api_key_env":"","default_model":"image"},
        "text_to_video":{"enabled":false,"api_format":"openai","base_url":"https://vid.example/api","api_key":"","api_key_env":"VIDEO_KEY","default_model":"video"}
    });
    let migrated = migrate_legacy_media(&original);
    assert_eq!(
        serde_json::to_value(&migrated.text_to_image).unwrap(),
        original["text_to_image"]
    );
    assert_eq!(
        serde_json::to_value(&migrated.text_to_video).unwrap(),
        original["text_to_video"]
    );
    assert!(migrated.needs_attention.is_empty());
    let bad = migrate_legacy_media(
        &json!({"text_to_image":{"enabled":true,"base_url":"https://user:secret@example/v1?key=secret","api_key_env":"BAD=NAME","default_model":""}}),
    );
    assert!(has(&bad, "text_to_image.base_url", "invalid_base_url"));
    assert!(has(
        &bad,
        "text_to_image.api_key_env",
        "invalid_environment_name"
    ));
    assert!(has(&bad, "text_to_image.default_model", "model_required"));
    let diagnostics = serde_json::to_string(&bad.needs_attention).unwrap();
    assert!(!diagnostics.contains("user:"));
    assert!(!diagnostics.contains("secret"));
}

#[test]
fn disabled_legacy_settings_stay_disabled_and_api_url_is_second_choice() {
    let migrated = migrate_legacy_media(
        &json!({"text_to_image":{"enabled":false,"active_source":"agnes","agnes":{"enabled":true,"base_url":"","api_url":"https://media.example/custom","default_model":"chosen"}},"agnes":{"api_key":"key"}}),
    );
    assert!(!migrated.text_to_image.enabled);
    assert_eq!(
        migrated.text_to_image.base_url,
        "https://media.example/custom"
    );
    let data: Value = serde_json::to_value(&migrated).unwrap();
    assert_eq!(data["text_to_image"]["default_model"], "chosen");
}

#[test]
fn malformed_legacy_enabled_values_never_enable_generation() {
    for (outer, inner) in [(json!("false"), json!(true)), (json!(true), json!("false"))] {
        let migrated = migrate_legacy_media(
            &json!({"text_to_image":{"enabled":outer,"active_source":"agnes","agnes":{"enabled":inner,"api_key":"synthetic-key","default_model":"image"}}}),
        );
        assert!(!migrated.text_to_image.enabled);
        assert!(
            migrated
                .needs_attention
                .iter()
                .any(|item| item.code == "invalid_field_type")
        );
    }
}
