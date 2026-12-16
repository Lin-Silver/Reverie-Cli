use super::*;
use serde_json::json;

#[test]
fn generic_video_without_format_keeps_the_openai_default() {
    let source = json!({"text_to_video":{"enabled":true,"base_url":"https://gateway.invalid/v1","api_key_env":"SYNTHETIC_VIDEO_KEY","default_model":"configured-video"}});
    let before = source.clone();
    let migration = migrate_legacy_media(&source);
    assert_eq!(
        serde_json::to_value(&migration.text_to_video).unwrap()["api_format"],
        "openai"
    );
    assert!(migration.text_to_video.enabled);
    assert!(migration.needs_attention.is_empty());
    assert_eq!(source, before);
}

#[test]
fn explicit_legacy_agnes_video_preserves_its_native_format_and_credential_source() {
    let source = json!({
        "agnes":{"api_url":"https://private-gateway.invalid/v1","api_key_env":"SYNTHETIC_AGNES_KEY"},
        "text_to_video":{"enabled":true,"active_source":"agnes","agnes":{
            "base_url":"","default_model":"agnes-video-2.5-flash","api_key":"ignored-nested-key"}}
    });
    let before = source.clone();
    let migration = migrate_legacy_media(&source);
    let video = serde_json::to_value(&migration.text_to_video).unwrap();
    assert!(migration.text_to_video.enabled);
    assert_eq!(video["api_format"], "agnes");
    assert_eq!(video["base_url"], "https://private-gateway.invalid/v1");
    assert_eq!(video["default_model"], "agnes-video-2.5-flash");
    assert_eq!(video["api_key"], "");
    assert_eq!(video["api_key_env"], "SYNTHETIC_AGNES_KEY");
    assert!(migration.needs_attention.is_empty());
    assert_eq!(source, before);
}

#[test]
fn an_agnes_video_format_does_not_enable_vendor_specific_image_generation() {
    let migration = migrate_legacy_media(&json!({"text_to_image":{
        "enabled":true,"api_format":"agnes","base_url":"https://gateway.invalid/v1",
        "api_key":"synthetic-key","default_model":"configured-image"}}));
    assert!(!migration.text_to_image.enabled);
    assert!(
        migration
            .needs_attention
            .iter()
            .any(|item| item.field == "text_to_image.api_format"
                && item.code == "unsupported_image_api_format")
    );
}

#[test]
fn invalid_video_formats_are_diagnosed_without_silently_switching_protocols() {
    for format in [json!("unknown"), json!(17), json!(null)] {
        let source = json!({"text_to_video":{
            "enabled":true,"api_format":format,"base_url":"https://gateway.invalid/v1",
            "api_key":"synthetic-key","default_model":"configured-video"}});
        let before = source.clone();
        let migration = migrate_legacy_media(&source);
        assert!(!migration.text_to_video.enabled);
        assert!(
            migration
                .needs_attention
                .iter()
                .any(|item| item.field == "text_to_video.api_format"
                    && item.code == "invalid_api_format")
        );
        assert_eq!(source, before);
    }
}

#[test]
fn legacy_video_defaults_and_missing_credentials_do_not_switch_accounts_or_models() {
    let source = json!({"text_to_video":{"active_source":"agnes","agnes":{"api_key":"ignored-nested-key"}},
        "sensenova":{"api_key":"unrelated-source-key"}});
    let migration = migrate_legacy_media(&source);
    let video = serde_json::to_value(&migration.text_to_video).unwrap();
    assert_eq!(video["api_format"], "agnes");
    assert_eq!(video["base_url"], "https://apihub.agnes-ai.com/v1");
    assert_eq!(video["default_model"], "agnes-video-v2.0");
    assert_eq!(video["api_key"], "");
    assert!(!migration.text_to_video.enabled);
    assert!(
        migration
            .needs_attention
            .iter()
            .any(|item| item.code == "legacy_key_reference_required")
    );
}

#[test]
fn typed_configuration_defaults_format_and_rejects_unknown_format_values() {
    let config: MediaConfig = serde_json::from_value(json!({"enabled":false})).unwrap();
    assert_eq!(
        serde_json::to_value(config).unwrap()["api_format"],
        "openai"
    );
    assert!(serde_json::from_value::<MediaConfig>(json!({"api_format":"unknown"})).is_err());
    assert!(serde_json::from_value::<MediaConfig>(json!({"api_format":null})).is_err());
}
