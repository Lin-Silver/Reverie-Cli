use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn ini_sections_and_casefolded_options_keep_own_multiline_source() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "; Original configuration\r\n[DEFAULT]\r\nMode = safe\r\n[Render]\r\nEnabled = true\r\n说明 = 第一行😀\r\n  literal = continuation\r\n[Audio]\r\nEnabled: false\r\n";
    fs::write(project.join("settings.cfg"), body).unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    for (name, start, end) in [
        ("settings.Render.enabled", 5, 5),
        ("settings.Audio.enabled", 9, 9),
        ("settings.Render.说明", 6, 7),
    ] {
        let result = engine
            .lookup(&json!({"query_type":"symbol","query":name}))
            .unwrap();
        assert_eq!(result["symbol"]["start_line"], start);
        assert_eq!(result["symbol"]["end_line"], end);
        assert_eq!(result["symbol"]["parent"], name.rsplit_once('.').unwrap().0);
        assert_eq!(result["symbol"]["language"], "ini");
    }
    let section = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.Render"}))
        .unwrap();
    assert_eq!(section["symbol"]["kind"], "CLASS");
    assert!(
        section["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("literal = continuation")
    );
    let file = engine
        .lookup(&json!({"query_type":"file","query":"settings.cfg"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "ready");
    assert_eq!(
        file["structural_parse"]["default_inheritance"],
        "DEFAULT options retain their original source scope"
    );
    drop(engine);
    let engine = ContextEngine::from_database(&database).unwrap();
    assert_eq!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.DEFAULT.mode"}))
            .unwrap()["symbol"]["start_line"],
        3
    );
}

#[test]
fn invalid_ini_reports_failure_without_publishing_partial_structures() {
    for body in [
        "key=value\n",
        "[Section]\nKEY=one\nkey=two\n",
        "[Section]\nvalid=one\ninvalid option\n",
        "[Section]\na=one\n[Section]\nb=two\n",
    ] {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("invalid.ini"), body).unwrap();
        let mut engine =
            ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
        engine.index(false).unwrap();
        let result = engine
            .lookup(&json!({"query_type":"file","query":"invalid.ini"}))
            .unwrap();
        assert_eq!(result["structural_parse"]["status"], "syntax_error");
        assert!(
            result["structural_parse"]["error"]
                .as_str()
                .unwrap()
                .contains("line")
        );
        assert!(result["symbols"].as_array().unwrap().is_empty());
        assert!(!result["evidence"].as_array().unwrap().is_empty());
    }
}

#[test]
fn ini_closing_brackets_inside_section_names_preserve_frozen_configparser_identity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let text = "[Alpha]Beta]\nLabel=first\n[Alpha]Gamma]\nLabel=second\n[[Nested]]\nLabel=third\n";
    fs::write(root.join("brackets.ini"), text).unwrap();
    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    engine.index(false).unwrap();
    let file = engine
        .lookup(&json!({"query_type":"file","query":"brackets.ini"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "ready");
    for (i, name) in ["Alpha]Beta", "Alpha]Gamma", "[Nested]"]
        .into_iter()
        .enumerate()
    {
        let symbol = format!("brackets.{name}.label");
        let result = engine
            .lookup(&json!({"query_type":"symbol","query":symbol}))
            .unwrap();
        assert_eq!(result["symbol"]["qualified_name"], symbol);
        assert_eq!(result["symbol"]["parent"], format!("brackets.{name}"));
        assert_eq!(result["evidence"][0]["start_line"], i * 2 + 2);
        assert_eq!(
            result["evidence"][0]["content"],
            format!("Label={}", ["first", "second", "third"][i])
        );
    }
}
