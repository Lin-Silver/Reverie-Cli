use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn json_configuration_keys_have_exact_nested_source_ranges_and_parents() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "{\n  \"render\": {\n    \"enabled\": true,\n    \"标记😀\": \"literal } and \\\"quoted\\\"\"\n  },\n  \"audio\": {\n    \"enabled\": false\n  },\n  \"assets\": [\n    {\"uri\": \"portrait.svg\"},\n    {\"uri\": \"map.tmx\"}\n  ]\n}\n";
    fs::write(project.join("settings.json"), body).unwrap();
    let database = directory.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    let render = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.render"}))
        .unwrap();
    assert_eq!(render["symbol"]["kind"], "CLASS");
    assert_eq!(render["symbol"]["start_line"], 2);
    assert_eq!(render["symbol"]["end_line"], 5);
    assert!(
        render["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("literal }")
    );
    for (symbol, line) in [
        ("settings.render.enabled", 3),
        ("settings.audio.enabled", 7),
    ] {
        let result = engine
            .lookup(&json!({"query_type":"symbol","query":symbol}))
            .unwrap();
        assert_eq!(result["symbol"]["start_line"], line);
        assert_eq!(result["symbol"]["end_line"], line);
        assert_eq!(result["symbol"]["kind"], "CONSTANT");
        assert_eq!(result["symbol"]["language"], "json");
        assert_eq!(
            result["symbol"]["parent"],
            symbol.rsplit_once('.').unwrap().0
        );
    }
    let assets = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.assets"}))
        .unwrap();
    assert_eq!(assets["symbol"]["kind"], "VARIABLE");
    assert_eq!(assets["symbol"]["start_line"], 9);
    assert_eq!(assets["symbol"]["end_line"], 12);
    drop(engine);
    let engine = ContextEngine::from_database(&database).unwrap();
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.render.标记😀"}))
            .is_ok()
    );
}

#[test]
fn malformed_json_stays_searchable_as_text_and_reports_syntax_failure() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(
        project.join("invalid.json"),
        "{\n  \"enabled\": invalid_value\n}\n",
    )
    .unwrap();
    let mut engine =
        ContextEngine::open(&project, &directory.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let file = engine
        .lookup(&json!({"query_type":"file","query":"invalid.json"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "syntax_error");
    assert!(
        file["structural_parse"]["error"]
            .as_str()
            .unwrap()
            .contains("line 2")
    );
    assert!(
        file["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("invalid_value")
    );
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"invalid.enabled"}))
            .is_err()
    );
}
