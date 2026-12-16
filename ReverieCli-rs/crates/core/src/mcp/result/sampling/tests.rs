use super::*;

#[test]
fn text_keeps_exact_bytes_in_single_and_array_content() {
    for text in ["  中文🙂\n\t", "\n  ", ""] {
        let content = json!({"type":"text","text":text,"_meta":{"private":"hidden"}});
        let expected = vec![json!({"type":"text","text":text})];
        assert_eq!(sampling_content(&content, "anthropic").unwrap(), expected);
        assert_eq!(
            sampling_content(&json!([content]), "openai-responses").unwrap(),
            expected
        );
    }
}

#[test]
fn audience_uses_the_existing_rule_without_returning_metadata() {
    let content = json!([
        {"type":"text","text":"user-secret","annotations":{"audience":["user"]}},
        {"type":"text","text":"first","annotations":{"audience":["assistant"]},"_meta":{"secret":"private"}},
        {"type":"text","text":"second","annotations":{"audience":["user","assistant"]}},
        {"type":"text","text":"empty-secret","annotations":{"audience":[]}},
        {"type":"text","text":"invalid-secret","annotations":{"audience":"assistant"}},
        {"type":"text","text":"third"}
    ]);
    let original = content.clone();
    assert_eq!(
        sampling_content(&content, "openai-chat").unwrap(),
        vec![
            json!({"type":"text","text":"first"}),
            json!({"type":"text","text":"second"}),
            json!({"type":"text","text":"third"}),
        ]
    );
    assert_eq!(content, original);
    assert!(
        sampling_content(&content[0], "openai-chat")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn media_reuses_the_actual_tool_result_mapper_and_order() {
    for (kind, mime) in [("image", "image/png"), ("audio", "audio/wav")] {
        let item =
            json!({"type":kind,"mimeType":mime,"data":"YmluYXJ5","_meta":{"secret":"private"}});
        let expected = format_call_result(&json!({"content":[item.clone()]})).message_content;
        let mut ordered = vec![json!({"type":"text","text":"  before "})];
        ordered.extend(expected.clone());
        ordered.push(json!({"type":"text","text":" after\n"}));
        assert_eq!(sampling_content(&item, "openai-chat").unwrap(), expected);
        assert_eq!(
            sampling_content(
                &json!([
                    {"type":"text","text":"  before "}, item,
                    {"type":"text","text":" after\n"}
                ]),
                "openai-chat"
            )
            .unwrap(),
            ordered
        );
    }
}

#[test]
fn unsupported_audio_is_an_error_instead_of_a_text_substitute() {
    let audio = json!({"type":"audio","mimeType":"audio/wav","data":"YmluYXJ5"});
    for transport in ["anthropic", "openai-responses", "unknown"] {
        let error = sampling_content(&audio, transport).unwrap_err().to_string();
        assert!(error.contains("does not accept sampling audio"), "{error}");
        assert!(!error.contains("YmluYXJ5"));
    }
}

#[test]
fn invalid_media_and_non_sampling_content_are_rejected_without_echoing_payloads() {
    for content in [
        json!({"type":"image","mimeType":"image/png","data":"not-base64-secret"}),
        json!({"type":"image","mimeType":"image/svg+xml","data":"c2VjcmV0"}),
        json!({"type":"audio","mimeType":"audio/ogg","data":"c2VjcmV0"}),
        json!({"type":"resource_link","uri":"file:///secret"}),
        json!({"type":"text"}),
        json!(null),
        json!(7),
        json!([null]),
    ] {
        let error = sampling_content(&content, "openai-chat")
            .unwrap_err()
            .to_string();
        for private in ["not-base64-secret", "c2VjcmV0", "file:///secret"] {
            assert!(!error.contains(private), "{error}");
        }
    }
    let oversized =
        json!({"type":"image","mimeType":"image/png","data":"A".repeat(12*1024*1024+4)});
    assert!(sampling_content(&oversized, "openai-chat").is_err());
}

#[test]
fn user_only_media_is_not_forwarded_or_replaced_with_a_notice() {
    let content = json!({"type":"audio","mimeType":"audio/wav","data":"YmluYXJ5","annotations":{"audience":["user"]}});
    assert!(sampling_content(&content, "anthropic").unwrap().is_empty());
}
