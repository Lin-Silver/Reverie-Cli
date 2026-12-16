use reverie_context::bounded_output;
use serde_json::{Value, json};

fn evidence(path: &str, content: &str) -> Value {
    json!({"file_path":path,"start_line":1,"end_line":2,"content":content,
        "content_hash":"a".repeat(64),"revision":7,"sources":["lexical"]})
}

fn check(output: &reverie_context::BoundedOutput, budget: usize) -> Option<Value> {
    assert_eq!(output.characters, output.output.chars().count());
    assert_eq!(output.estimated_tokens, output.characters / 4);
    assert!(
        output.estimated_tokens <= budget,
        "{} > {budget}",
        output.estimated_tokens
    );
    if output.output.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(&output.output).unwrap();
    assert_eq!(value["estimated_tokens"], output.estimated_tokens);
    assert_eq!(value["output_characters"], output.characters);
    assert_eq!(value["budget_scope"], "complete_output");
    Some(value)
}

#[test]
fn whole_output_budget_includes_metadata_and_keeps_complete_ordered_evidence() {
    let first = evidence("第一😀.md", "# First\n完整的原始正文。\n");
    let second = evidence("second.md", "# Second\nA durable source.\n");
    let third = evidence(
        "large.md",
        &"too large without truncating a fragment".repeat(1000),
    );
    let output = bounded_output(
        json!({"query_type":"task","revision":7,
        "query":"原文😀","estimated_tokens":2,"evidence":[first.clone(),second.clone(),third],
        "symbols":[{"documentation":"oversized metadata".repeat(2000)}]}),
        512,
    )
    .unwrap();
    let value = check(&output, 512).unwrap();
    assert_eq!(value["evidence"], json!([first, second]));
    assert!(output.truncated);
    assert_eq!(value["budget_truncated"], true);
}

#[test]
fn unicode_estimator_counts_the_actual_serialized_string_including_headers() {
    let output = bounded_output(
        json!({"query_type":"task","revision":3,
        "evidence":[evidence("原文.md", &"飞船😀".repeat(40))]}),
        12000,
    )
    .unwrap();
    let value = check(&output, 12000).unwrap();
    assert!(!output.truncated);
    assert!(output.output.len() > output.characters);
    assert!(value["estimated_tokens"].as_u64().unwrap() > 30);
}

#[test]
fn zero_and_tiny_budgets_never_emit_an_oversized_fallback() {
    for budget in 0..100 {
        let output = bounded_output(
            json!({"query_type":"task","query":"Q".repeat(10000),
            "evidence":[evidence("story.txt", "original")]}),
            budget,
        )
        .unwrap();
        check(&output, budget);
        assert!(output.truncated);
        if budget == 0 {
            assert!(output.output.is_empty());
        }
    }
}

#[test]
fn exact_duplicate_fragments_are_removed_without_reordering_distinct_sources() {
    let first = evidence("first.rs", "fn first() {}\n");
    let second = evidence("second.rs", "fn first() {}\n");
    let output = bounded_output(
        json!({"query_type":"task","evidence":[
        first.clone(),first.clone(),second.clone()]}),
        12000,
    )
    .unwrap();
    let value = check(&output, 12000).unwrap();
    assert_eq!(value["evidence"], json!([first, second]));
}
