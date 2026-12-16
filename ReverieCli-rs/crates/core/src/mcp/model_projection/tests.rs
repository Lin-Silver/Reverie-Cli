use super::*;
use serde_json::json;

fn saved(content: Value, is_error: bool) -> Value {
    let formatted =
        super::super::result::format_call_result(&json!({"content":content,"isError":is_error}));
    json!({
        "success":!is_error,"status":"completed","output":formatted.output,
        "error":if is_error {Some(formatted.output.clone())} else {None},
        "data":{"mcp":formatted.history_result,"server_id":"manual:fixture",
            "generation":"fixed-generation","delivery":"completed","unknown_business":{"keep":true}},
        "unknown_report":{"retain":true}
    })
}

#[test]
fn no_projection_reinterprets_non_mcp_or_changes_unrestricted_saved_strings() {
    for report in [
        Value::Null,
        json!({"output":"ordinary tool","data":{}}),
        json!({"data":{"mcp":{"structuredContent":{"audience":["user"]}}}}),
        saved(json!([{"type":"text","text":"public"}]), false),
        saved(
            json!([{"type":"resource","resource":{"uri":"fixture://binary","blob":"Ymlu"}}]),
            false,
        ),
    ] {
        let before = report.clone();
        assert!(project_saved_tool_result(&report).is_none());
        assert_eq!(report, before);
    }
}

#[test]
fn mixed_content_removes_user_text_links_resources_and_media_from_all_model_fields() {
    let report = saved(
        json!([
            {"type":"text","text":"public observation"},
            {"type":"text","text":"user-only-text","annotations":{"audience":["user"]}},
            {"type":"resource_link","uri":"fixture://user-only-link","annotations":{"audience":["user"]}},
            {"type":"resource","resource":{"uri":"fixture://user-only-resource","text":"user-only-resource-text"},"annotations":{"audience":["user"]}},
            {"type":"image","mimeType":"image/png","data":"cG5n","annotations":{"audience":["user"]}},
            {"type":"audio","mimeType":"audio/wav","data":"YXVkaW8=","annotations":{"audience":[]}},
            {"type":"text","text":"shared observation","annotations":{"audience":["user","assistant"]}}
        ]),
        false,
    );
    let original_bytes = report.to_string();
    let projected = project_saved_tool_result(&report).unwrap();
    assert_eq!(
        projected["output"],
        "public observation\n\nshared observation"
    );
    assert_eq!(
        projected["data"]["mcp"]["content"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(!projected.to_string().contains("user-only"));
    assert!(!projected.to_string().contains("MCP image"));
    assert_eq!(projected["data"]["delivery"], report["data"]["delivery"]);
    assert_eq!(
        projected["data"]["unknown_business"],
        report["data"]["unknown_business"]
    );
    assert_eq!(projected["unknown_report"], report["unknown_report"]);
    assert_eq!(report.to_string(), original_bytes);
    assert!(original_bytes.contains("user-only-text"));
}

#[test]
fn error_output_and_error_field_use_only_assistant_visible_content() {
    let report = saved(
        json!([
            {"type":"text","text":"Public refusal"},
            {"type":"text","text":"user-only-error-details","annotations":{"audience":["user"]}}
        ]),
        true,
    );
    assert!(report["error"].as_str().unwrap().contains("user-only"));
    let projected = project_saved_tool_result(&report).unwrap();
    assert_eq!(projected["success"], false);
    assert_eq!(projected["status"], "completed");
    assert_eq!(projected["output"], "Public refusal");
    assert_eq!(projected["error"], "Public refusal");
    assert_eq!(projected["data"]["mcp"]["isError"], true);
    assert!(!projected.to_string().contains("user-only"));
}

#[test]
fn entirely_user_only_results_use_explicit_model_safe_success_or_error_text() {
    for is_error in [false, true] {
        let report = saved(
            json!([
                {"type":"text","text":"user-only-result","annotations":{"audience":["user"]}}
            ]),
            is_error,
        );
        let projected = project_saved_tool_result(&report).unwrap();
        assert_eq!(projected["data"]["mcp"]["content"], json!([]));
        assert_eq!(
            projected["output"],
            if is_error {
                "MCP tool reported an error."
            } else {
                "MCP tool completed without model-visible content."
            }
        );
        assert!(!projected.to_string().contains("user-only-result"));
        assert_eq!(projected["success"], !is_error);
    }
}

#[test]
fn structured_business_annotations_are_preserved_without_reinterpreting_their_keys() {
    let mut report = saved(
        json!([
            {"type":"text","text":"user-only-block","annotations":{"audience":["user"]}}
        ]),
        false,
    );
    let business = json!({"annotations":{"audience":["user"]},"output":"business output","error":"business error","nested":{"retain":"中文😀"}});
    report["data"]["mcp"]["structuredContent"] = business.clone();
    let projected = project_saved_tool_result(&report).unwrap();
    assert_eq!(projected["data"]["mcp"]["structuredContent"], business);
    assert!(
        projected["output"]
            .as_str()
            .unwrap()
            .contains("business output")
    );
    assert!(!projected.to_string().contains("user-only-block"));
}

#[test]
fn existing_audience_rules_are_reused_and_unknown_visible_fields_are_preserved() {
    let report = saved(
        json!([
            {"type":"text","text":"default-visible"},
            {"type":"text","text":"explicit-assistant","annotations":{"audience":["assistant"]}},
            {"type":"text","text":"no-audience-field","annotations":{"priority":0.5}},
            {"type":"future","business":"keep-unknown-type","annotations":{"audience":["assistant"]}},
            {"type":"text","text":"invalid-audience-string","annotations":{"audience":"assistant"}},
            {"type":"text","text":"invalid-audience-null","annotations":{"audience":null}},
            {"type":"text","text":"empty-audience","annotations":{"audience":[]}}
        ]),
        false,
    );
    let projected = project_saved_tool_result(&report).unwrap();
    assert_eq!(
        projected["data"]["mcp"]["content"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let text = projected.to_string();
    assert!(text.contains("keep-unknown-type"));
    assert!(!text.contains("invalid-audience"));
    assert!(!text.contains("empty-audience"));
}

#[test]
fn serialized_reopen_and_repeated_request_projection_do_not_mutate_saved_history() {
    let report = saved(
        json!([
            {"type":"resource_link","uri":"file:///does-not-exist","name":"public-reference"},
            {"type":"text","text":"private-history-content","annotations":{"audience":["user"]}}
        ]),
        false,
    );
    let bytes = serde_json::to_vec(&report).unwrap();
    let first = project_saved_tool_result(&report).unwrap();
    let reopened: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(project_saved_tool_result(&reopened), Some(first.clone()));
    assert_eq!(
        project_saved_tool_result(&first).unwrap_or_else(|| first.clone()),
        first
    );
    assert_eq!(serde_json::to_vec(&report).unwrap(), bytes);
    assert!(
        first["output"]
            .as_str()
            .unwrap()
            .contains("file:///does-not-exist")
    );
    assert!(!first.to_string().contains("private-history-content"));
}
