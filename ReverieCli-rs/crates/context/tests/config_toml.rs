use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn self_developed_toml_preserves_quoted_keys_scopes_and_multiline_value_source() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "title = \"中文😀\"\n\"engine.mode\" = 'literal'\n[renderer]\nname = \"Vulkan\"\nscript = \"\"\"\nline one\n[fake_table]\nline three\"\"\"\n[renderer.options]\nsize = { width = 1280, height = 720 }\ncolors = [\n  \"red\", # source comment\n  \"blue\",\n]\n";
    fs::write(project.join("settings.toml"), body).unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    for (symbol, first, last, parent) in [
        ("settings.\"engine.mode\"", 2, 2, None),
        ("settings.renderer.name", 4, 4, Some("settings.renderer")),
        ("settings.renderer.script", 5, 8, Some("settings.renderer")),
        (
            "settings.renderer.options.size.width",
            10,
            10,
            Some("settings.renderer.options.size"),
        ),
        (
            "settings.renderer.options.colors",
            11,
            14,
            Some("settings.renderer.options"),
        ),
    ] {
        let value = engine
            .lookup(&json!({"query_type":"symbol","query":symbol}))
            .unwrap();
        assert_eq!(value["symbol"]["start_line"], first, "{symbol}");
        assert_eq!(value["symbol"]["end_line"], last, "{symbol}");
        assert_eq!(value["symbol"]["parent"], json!(parent), "{symbol}");
        assert_eq!(
            value["evidence"][0]["content_hash"].as_str().unwrap().len(),
            64
        );
    }
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.fake_table"}))
            .is_err()
    );
    let file = engine
        .lookup(&json!({"query_type":"file","query":"settings.toml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["backend"], "reverie_toml");
    assert_eq!(file["structural_parse"]["status"], "ready");
    drop(engine);
    let engine = ContextEngine::from_database(&database).unwrap();
    assert_eq!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.renderer.options.size.height"}))
            .unwrap()["symbol"]["start_line"],
        10
    );
}

#[test]
fn self_developed_toml_arrays_of_tables_and_implicit_parents_keep_distinct_source_identity() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("assets.toml"),"[[fruits]]\nname = 'apple'\n[fruits.physical]\ncolor = 'red'\n[[fruits]]\nname = 'banana'\n[fruits.physical]\ncolor = 'yellow'\n[engine.graphics]\nmode = 'safe'\n[engine]\nlabel = 'game'\n").unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (symbol, line) in [
        ("assets.fruits.name", 2),
        ("assets.fruits[2].name", 6),
        ("assets.fruits.physical.color", 4),
        ("assets.fruits[2].physical.color", 8),
        ("assets.engine.label", 12),
    ] {
        assert_eq!(
            engine
                .lookup(&json!({"query_type":"symbol","query":symbol}))
                .unwrap()["symbol"]["start_line"],
            line
        );
    }
}

#[test]
fn self_developed_toml_implicit_table_nodes_and_original_encoding_status_are_explicit() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(
        project.join("dotted.toml"),
        "engine.graphics.backend='Vulkan'\nengine.audio.enabled=true\n",
    )
    .unwrap();
    fs::write(project.join("encoding.toml"), b"title='\xff'\n").unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let parent = engine
        .lookup(&json!({"query_type":"symbol","query":"dotted.engine"}))
        .unwrap();
    assert_eq!(parent["symbol"]["kind"], "CLASS");
    assert_eq!(parent["symbol"]["start_line"], 1);
    assert_eq!(parent["symbol"]["end_line"], 2);
    let nested = engine
        .lookup(&json!({"query_type":"symbol","query":"dotted.engine.graphics"}))
        .unwrap();
    assert_eq!(nested["symbol"]["parent"], "dotted.engine");
    let file = engine
        .lookup(&json!({"query_type":"file","query":"encoding.toml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "invalid_encoding");
    assert!(file["symbols"].as_array().unwrap().is_empty());
}

#[test]
fn self_developed_toml_validates_scalar_and_container_grammar_instead_of_regex_key_guessing() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let valid = [
        "x = +1_000",
        "x = -9223372036854775808",
        "x = 0xDEAD_BEEF",
        "x = 0o755",
        "x = 0b1101_0010",
        "x = 6.626e-34",
        "x = -inf",
        "x = nan",
        "x = true",
        "x = 1979-05-27T07:32:00Z",
        "x = 1979-05-27 07:32:00.999999-07:00",
        "x = 1979-05-27",
        "x = 07:32:00.123",
        "x = \"\\u4e2d\\U0001f600\"",
        "x = '''literal\nstring'''",
        "x = [1, 'two', { a = true },]",
        "x = { a.b = 1, a.c = 2 }",
        "x = { a = [1,\n 2], b = \"\"\"valid\nvalue\"\"\" }",
        "a.b = 1\na.c = 2",
        "[a.b]\nx = 1\n[a]\ny = 2",
        "x = \"\"\"left \\\n  right\"\"\"",
        "x = \"\"\"\"quoted\"\"\"\"",
    ];
    let invalid = [
        "x = 1\nx = 2",
        "x = 01",
        "x = 1__0",
        "x = 1_",
        "x = 1e",
        "x = 1.",
        "x = 9223372036854775808",
        "x = 0x_10",
        "x = tru",
        "x = \"bad\\q\"",
        "x = \"\\uD800\"",
        "x = 1979-02-30",
        "x = 25:00:00",
        "x = [1 2]",
        "x = {a=1,}",
        "x = {a=1\nb=2}",
        "[x]\na=1\n[x]\nb=2",
        "x.a=1\n[x]\nb=2",
        "x={a=1}\nx.b=2",
        "x=1\n[x.y]\na=2",
        "x=[]\n[[x]]\na=1",
        "x = \"unterminated",
        "x = 1\rnext=2",
        "x=1 # bad\u{7f}",
    ];
    for (i, text) in valid.iter().enumerate() {
        fs::write(project.join(format!("valid{i}.toml")), text).unwrap();
    }
    for (i, text) in invalid.iter().enumerate() {
        fs::write(project.join(format!("invalid{i}.toml")), text).unwrap();
    }
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (i, text) in valid.iter().enumerate() {
        let file = engine
            .lookup(&json!({"query_type":"file","query":format!("valid{i}.toml")}))
            .unwrap();
        assert_eq!(
            file["structural_parse"]["status"], "ready",
            "valid case {i}: {text}: {file}"
        );
    }
    for (i, text) in invalid.iter().enumerate() {
        let file = engine
            .lookup(&json!({"query_type":"file","query":format!("invalid{i}.toml")}))
            .unwrap();
        assert_eq!(
            file["structural_parse"]["status"], "syntax_error",
            "invalid case {i}: {text}: {file}"
        );
        assert!(
            file["symbols"].as_array().unwrap().is_empty(),
            "invalid syntax must not publish guessed keys"
        );
        assert!(!file["evidence"].as_array().unwrap().is_empty());
    }
}
