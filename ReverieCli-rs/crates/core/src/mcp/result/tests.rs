use super::*;

#[test]
fn text_resources_and_structured_content_keep_the_frozen_order() {
    let result = format_call_result(&json!({"content":[
        {"type":"text","text":"  First observation.  "},
        {"type":"resource_link","uri":" fixture://link ","mimeType":"text/plain"},
        {"type":"resource","resource":{"uri":"fixture://embedded","text":"embedded text","blob":"YmluYXJ5"}},
        {"type":"future"}
    ],"structuredContent":{"answer":"中文🙂"}}));
    assert_eq!(
        result.output,
        "First observation.\n\nfixture://link (text/plain)\n\nfixture://embedded\n\nembedded text\n\nEmbedded binary resource; read its URI with read_mcp_resource.\n\nMCP content: future"
    );
    assert_eq!(
        result.message_content,
        vec![
            json!({"type":"text","text":"First observation."}),
            json!({"type":"text","text":"fixture://link (text/plain)"}),
            json!({"type":"text","text":"fixture://embedded"}),
            json!({"type":"text","text":"embedded text"}),
            json!({"type":"text","text":"{\"answer\":\"中文🙂\"}"}),
        ]
    );
    assert!(!result.is_error);
}

#[test]
fn image_mime_types_become_request_only_image_parts() {
    for mime in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
        let result = format_call_result(
            &json!({"content":[{"type":"image","mimeType":mime,"data":"cG5n"}]}),
        );
        assert_eq!(result.output, format!("MCP image ({mime})"));
        assert_eq!(
            result.message_content,
            vec![
                json!({"type":"image_url","image_url":{"url":format!("data:{mime};base64,cG5n")}})
            ]
        );
        assert!(result.history_result["content"][0].get("data").is_none());
        assert_eq!(result.history_result["content"][0]["mimeType"], mime);
    }
}

#[test]
fn base64_validation_matches_python_for_unused_trailing_bits() {
    let result = format_call_result(
        &json!({"content":[{"type":"image","mimeType":"image/png","data":"Zh=="}]}),
    );
    assert_eq!(result.message_content[0]["type"], "image_url");
}

#[test]
fn audio_mime_types_keep_the_frozen_wav_or_mp3_format() {
    for (mime, format) in [
        ("audio/wav", "wav"),
        ("audio/x-wav", "wav"),
        ("audio/mpeg", "mp3"),
        ("audio/mp3", "mp3"),
    ] {
        let result = format_call_result(
            &json!({"content":[{"type":"audio","mimeType":mime,"data":"YXVkaW8="}]}),
        );
        assert_eq!(
            result.message_content,
            vec![json!({"type":"input_audio","input_audio":{"data":"YXVkaW8=","format":format}})]
        );
        assert!(result.history_result["content"][0].get("data").is_none());
    }
}

#[test]
fn user_only_text_and_media_are_not_relayed_to_the_model() {
    let result = format_call_result(&json!({"content":[
        {"type":"text","text":"user text","annotations":{"audience":["user"]}},
        {"type":"image","mimeType":"image/png","data":"cG5n","annotations":{"audience":["user"]}},
        {"type":"audio","mimeType":"audio/wav","data":"invalid","annotations":{"audience":[]}},
        {"type":"text","text":"shared text","annotations":{"audience":["user","assistant"]}}
    ]}));
    assert_eq!(
        result.message_content,
        vec![json!({"type":"text","text":"shared text"})]
    );
    assert!(result.output.contains("user text"));
    assert!(result.output.contains("MCP image (image/png)"));
}

#[test]
fn user_only_resources_and_resource_links_are_not_relayed_to_the_model() {
    let result = format_call_result(&json!({"content":[
        {"type":"resource_link","uri":"fixture://user-only-link","mimeType":"text/plain","annotations":{"audience":["user"]}},
        {"type":"resource","resource":{"uri":"fixture://user-only-resource","text":"private resource text"},"annotations":{"audience":["user"]}}
    ]}));

    // Keep the existing user-facing output projection, while omitting audience-restricted
    // resource details from the request-only model content.
    assert!(result.output.contains("fixture://user-only-link"));
    assert!(result.output.contains("fixture://user-only-resource"));
    assert!(result.output.contains("private resource text"));
    assert!(result.message_content.is_empty());
}

#[test]
fn invalid_empty_and_unsupported_media_produce_explicit_text() {
    for (kind, mime, data) in [
        ("image", "image/png", json!("not-base64")),
        ("image", "image/png", json!("cG5n\n")),
        ("image", "image/png", json!("")),
        ("image", "image/png", Value::Null),
        ("image", "image/svg+xml", json!("cG5n")),
        ("image", "IMAGE/PNG", json!("cG5n")),
        ("audio", "audio/ogg", json!("YXVkaW8=")),
    ] {
        let result =
            format_call_result(&json!({"content":[{"type":kind,"mimeType":mime,"data":data}]}));
        assert_eq!(
            result.message_content,
            vec![
                json!({"type":"text","text":format!("MCP {kind} ({mime}): invalid, oversized or unsupported media payload.")})
            ]
        );
    }
}

#[test]
fn encoded_media_limit_is_inclusive_and_oversized_data_is_not_relayed() {
    let data = "A".repeat(MEDIA_ENCODED_LIMIT);
    let result = format_call_result(
        &json!({"content":[{"type":"image","mimeType":"image/png","data":data}]}),
    );
    assert_eq!(result.message_content[0]["type"], "image_url");
    drop(result);
    let result = format_call_result(
        &json!({"content":[{"type":"image","mimeType":"image/png","data":format!("{data}AAAA")}]}),
    );
    assert_eq!(result.message_content[0]["type"], "text");
    assert!(
        result.message_content[0]["text"]
            .as_str()
            .unwrap()
            .contains("oversized")
    );
    assert!(!result.history_result.to_string().contains(&data));
}

#[test]
fn private_metadata_is_absent_from_relay_and_history() {
    let business = json!({"ok":true,"_meta":{"secret":"structured-private","business":true},"nested":{"_meta":7}});
    let result = format_call_result(&json!({
        "_meta":{"secret":"top-level-private"},
        "content":[{"type":"text","text":"public","_meta":{"secret":"block-private"},
            "nested":{"structuredContent":{"_meta":{"secret":"nested-block-private"}}}}],
        "structuredContent":business,
        "future":{"structuredContent":{"_meta":{"secret":"nested-future-private"}},"keep":true}
    }));
    for marker in [
        "top-level-private",
        "block-private",
        "nested-block-private",
        "nested-future-private",
    ] {
        assert!(!result.output.contains(marker));
        assert!(!json!(result.message_content).to_string().contains(marker));
        assert!(!result.history_result.to_string().contains(marker));
    }
    assert!(result.history_result.get("_meta").is_none());
    assert!(result.history_result["content"][0].get("_meta").is_none());
    assert_eq!(
        result.history_result["content"][0]["nested"]["structuredContent"],
        json!({})
    );
    assert_eq!(
        result.history_result["future"],
        json!({"structuredContent":{},"keep":true})
    );
    assert_eq!(result.history_result["structuredContent"], business);
    assert_eq!(
        result.history_result["structuredContent"]["_meta"]["secret"],
        "structured-private"
    );
    assert_eq!(
        serde_json::from_str::<Value>(result.message_content[1]["text"].as_str().unwrap()).unwrap(),
        business
    );
}

#[test]
fn compact_history_omits_binary_resources_but_keeps_other_public_fields() {
    let result = format_call_result(&json!({"content":[
        {"type":"resource","resource":{"uri":"fixture://blob","mimeType":"application/octet-stream","blob":"YmluYXJ5"}},
        {"type":"image","data":"cG5n","mimeType":"image/png","annotations":{"audience":["assistant"]}},
        {"type":"audio","data":"YXVkaW8=","mimeType":"audio/wav"}
    ],"structuredContent":{"data":"ordinary text","blob":"ordinary field","example":{"type":"image","data":"example field","uri":"example://text","blob":"kept field"}},"future":{"flag":true}}));
    assert!(
        result.history_result["content"][0]["resource"]
            .get("blob")
            .is_none()
    );
    assert_eq!(
        result.history_result["content"][0]["resource"]["uri"],
        "fixture://blob"
    );
    assert!(result.history_result["content"][1].get("data").is_none());
    assert!(result.history_result["content"][2].get("data").is_none());
    assert_eq!(
        result.history_result["structuredContent"],
        json!({"data":"ordinary text","blob":"ordinary field","example":{"type":"image","data":"example field","uri":"example://text","blob":"kept field"}})
    );
    assert_eq!(result.history_result["future"], json!({"flag":true}));
    assert_eq!(
        result
            .message_content
            .iter()
            .filter(|part| part["type"] != "text")
            .count(),
        2
    );
}

#[test]
fn structured_only_results_have_readable_output_and_a_model_text_part() {
    let result = format_call_result(&json!({"structuredContent":{"answer":42},"isError":true}));
    assert_eq!(result.output, "{\n  \"answer\": 42\n}");
    assert_eq!(
        result.message_content,
        vec![json!({"type":"text","text":"{\"answer\":42}"})]
    );
    assert!(result.is_error);
}

#[test]
fn empty_and_error_results_use_the_frozen_fallback_text() {
    let result = format_call_result(&json!({"content":[],"structuredContent":null}));
    assert_eq!(
        result.output,
        "MCP tool completed without model-visible content."
    );
    assert!(result.message_content.is_empty());
    assert!(!result.is_error);
    let result = format_call_result(&json!({"content":[],"isError":true}));
    assert_eq!(result.output, "MCP tool reported an error.");
    assert!(result.is_error);
}

#[test]
fn malformed_content_blocks_do_not_create_media_parts() {
    let result = format_call_result(&json!({"content":[null,"text",7,{},
        {"type":"resource","resource":"invalid"},
        {"type":"text","text":"  "}
    ]}));
    assert_eq!(result.output, "MCP content: unknown");
    assert!(result.message_content.is_empty());
    let result = format_call_result(&json!({"content":"invalid"}));
    assert_eq!(
        result.output,
        "MCP tool completed without model-visible content."
    );
}

#[test]
fn nonobject_results_keep_the_readable_legacy_fallback() {
    let result = format_call_result(&json!(" raw reply "));
    assert_eq!(result.output, "raw reply");
    assert_eq!(result.history_result, json!(" raw reply "));
    assert!(result.message_content.is_empty());
    assert!(!result.is_error);
}
