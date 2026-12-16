use super::*;

#[test]
fn old_image_snapshot_uses_current_matching_generic_key_and_its_saved_model() {
    let saved = json!({"active_source":"aihubmix","aihubmix":{"base_url":"https://media.invalid/v1","default_model":"saved-image"}});
    let original = saved.clone();
    let current = json!({"enabled":true,"api_format":"openai","base_url":"https://media.invalid/v1","api_key":"current-key","default_model":"new-default"});
    let restored = resolve_media_credentials(&current, &saved, "text_to_image");
    assert_eq!(restored["api_key"], "current-key");
    assert_eq!(restored["default_model"], "saved-image");
    assert_eq!(saved, original);
}

#[test]
fn old_video_snapshot_never_restores_from_a_changed_connection_or_removed_key() {
    let saved = json!({"active_source":"agnes","agnes":{"base_url":"https://media.invalid/v1","default_model":"saved-video"}});
    let mut current = json!({"enabled":true,"api_format":"agnes","base_url":"https://media.invalid/v1","api_key":"current-key","default_model":"new-default"});
    let restored = resolve_media_credentials(&current, &saved, "text_to_video");
    assert_eq!(restored["api_key"], "current-key");
    assert_eq!(restored["api_format"], "agnes");
    assert_eq!(restored["default_model"], "saved-video");
    current["base_url"] = json!("https://changed.invalid/v1");
    assert!(
        resolve_media_credentials(&current, &saved, "text_to_video")["api_key"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );
    current["base_url"] = json!("https://media.invalid/v1");
    current["api_format"] = json!("openai");
    assert!(
        resolve_media_credentials(&current, &saved, "text_to_video")["api_key"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );
    current["api_format"] = json!("agnes");
    current["api_key"] = json!("");
    current["legacy_configuration"] =
        json!({"active_source":"agnes","agnes":{"api_key":"obsolete-key"}});
    assert!(
        resolve_media_credentials(&current, &saved, "text_to_video")["api_key"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );
}

#[test]
fn generic_snapshot_still_uses_only_its_matching_current_connection() {
    let current = json!({"enabled":true,"base_url":"https://media.invalid/v1","api_key":"current-key","default_model":"new-default"});
    let mut saved =
        json!({"enabled":true,"base_url":"https://media.invalid/v1","default_model":"saved-model"});
    assert_eq!(
        resolve_media_credentials(&current, &saved, "text_to_image")["api_key"],
        "current-key"
    );
    saved["base_url"] = json!("https://changed.invalid/v1");
    assert!(resolve_media_credentials(&current, &saved, "text_to_image")["api_key"].is_null());
}
