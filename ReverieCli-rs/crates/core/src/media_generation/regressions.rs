use super::*;
use serde_json::json;

#[test]
fn migration_preserves_same_source_private_gateway_with_its_credential() {
    for source in ["aihubmix", "agnes", "sensenova"] {
        let mut original = json!({"text_to_image":{"active_source":source}});
        original["text_to_image"][source] =
            json!({"base_url":"","default_model":"configured-image"});
        original[source] =
            json!({"api_url":"https://private-gateway.test/v1","api_key":"synthetic-private-key"});
        let before = original.clone();
        let result = migrate_legacy_media(&original);
        assert_eq!(
            result.text_to_image.base_url, "https://private-gateway.test/v1",
            "{source}"
        );
        assert_eq!(result.text_to_image.api_key, "synthetic-private-key");
        assert_eq!(original, before);
    }
}

#[test]
fn agnes_and_sensenova_keep_their_actual_top_level_credential_source() {
    for source in ["agnes", "sensenova"] {
        let mut original = json!({"text_to_image":{"active_source":source}});
        original["text_to_image"][source] = json!({"api_key":"ignored-nested-key","api_key_env":"IGNORED_NESTED_ENV","default_model":"configured-image"});
        original[source] = json!({"api_key_env":"ACTUAL_TOP_LEVEL_REFERENCE"});
        let result = migrate_legacy_media(&original);
        assert_eq!(result.text_to_image.api_key, "", "{source}");
        assert_eq!(
            result.text_to_image.api_key_env, "ACTUAL_TOP_LEVEL_REFERENCE",
            "{source}"
        );
    }
}

#[test]
fn pollinations_does_not_borrow_a_nonexistent_chat_provider_identity() {
    let original = json!({"text_to_image":{"active_source":"pollinations","pollinations":{"default_model":"flux"}},
        "pollinations":{"api_url":"https://unrelated.test/v1","api_key":"unrelated-key"}});
    let result = migrate_legacy_media(&original);
    assert!(result.text_to_image.api_key.is_empty());
    assert!(result.text_to_image.api_key_env.is_empty());
    assert!(!result.text_to_image.enabled);
}

#[test]
fn missing_legacy_model_uses_the_exact_frozen_default_for_each_source() {
    for (source, expected) in [
        ("aihubmix", "gpt-image-2-free"),
        ("pollinations", "flux"),
        ("agnes", "agnes-image-2.1-flash"),
        ("sensenova", "sensenova-u1-fast"),
    ] {
        let mut original = json!({"text_to_image":{"active_source":source}});
        original["text_to_image"][source] = json!({"api_key":"synthetic-media-key"});
        original[source] = json!({"api_key":"synthetic-chat-key"});
        let result = migrate_legacy_media(&original);
        assert_eq!(result.text_to_image.default_model, expected);
        assert!(result.text_to_image.enabled);
        assert!(
            !result
                .needs_attention
                .iter()
                .any(|item| item.code == "model_required")
        );
    }
}

#[test]
fn only_the_legacy_sources_that_used_media_api_url_inherit_it() {
    for (source, expected) in [
        ("aihubmix", "https://media-gateway.test/v1"),
        ("agnes", "https://media-gateway.test/v1"),
        ("sensenova", "https://chat-gateway.test/v1"),
        ("pollinations", "https://gen.pollinations.ai/v1"),
    ] {
        let mut original = json!({"text_to_image":{"active_source":source}});
        original["text_to_image"][source] = json!({"base_url":"","api_url":"https://media-gateway.test/v1","api_key":"synthetic-media-key"});
        original[source] =
            json!({"api_url":"https://chat-gateway.test/v1","api_key":"synthetic-chat-key"});
        assert_eq!(
            migrate_legacy_media(&original).text_to_image.base_url,
            expected
        );
    }
}
