use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn self_developed_yaml_keeps_nested_quoted_flow_and_block_scalar_source_identity() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "# original configuration\ntitle: 中文😀\nrenderer:\n  backend: Vulkan # source comment\n  \"engine.mode\": safe\n  script: |-\n    line one\n    fake_key: scalar text\n  options: {width: 1280, height: 720}\n  colors: [red, blue]\n  passes:\n    - name: geometry\n      enabled: true\n";
    fs::write(project.join("settings.yaml"), body).unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    for (symbol, first, last, parent, kind) in [
        ("settings.title", 2, 2, None, "CONSTANT"),
        ("settings.renderer", 3, 13, None, "CLASS"),
        (
            "settings.renderer.backend",
            4,
            4,
            Some("settings.renderer"),
            "CONSTANT",
        ),
        (
            "settings.renderer.\"engine.mode\"",
            5,
            5,
            Some("settings.renderer"),
            "CONSTANT",
        ),
        (
            "settings.renderer.script",
            6,
            8,
            Some("settings.renderer"),
            "CONSTANT",
        ),
        (
            "settings.renderer.options.width",
            9,
            9,
            Some("settings.renderer.options"),
            "CONSTANT",
        ),
        (
            "settings.renderer.colors",
            10,
            10,
            Some("settings.renderer"),
            "VARIABLE",
        ),
        (
            "settings.renderer.passes",
            11,
            13,
            Some("settings.renderer"),
            "VARIABLE",
        ),
    ] {
        let result = engine
            .lookup(&json!({"query_type":"symbol","query":symbol}))
            .unwrap();
        assert_eq!(result["symbol"]["start_line"], first, "{symbol}");
        assert_eq!(result["symbol"]["end_line"], last, "{symbol}");
        assert_eq!(result["symbol"]["parent"], json!(parent), "{symbol}");
        assert_eq!(result["symbol"]["kind"], kind, "{symbol}");
        assert_eq!(
            result["evidence"][0]["content_hash"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        let expected = body
            .lines()
            .skip(first - 1)
            .take(last - first + 1)
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(result["evidence"][0]["content"], expected);
    }
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.renderer.fake_key"}))
            .is_err()
    );
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.renderer.passes.name"}))
            .is_err(),
        "The frozen BaseLoader extractor keeps sequence bodies opaque"
    );
    let file = engine
        .lookup(&json!({"query_type":"file","query":"settings.yaml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["backend"], "reverie_yaml");
    assert_eq!(file["structural_parse"]["status"], "ready");
    drop(engine);
    let restarted = ContextEngine::from_database(&database).unwrap();
    assert_eq!(
        restarted
            .lookup(&json!({"query_type":"symbol","query":"settings.renderer.options.height"}))
            .unwrap()["symbol"]["start_line"],
        9
    );
}

#[test]
fn self_developed_yaml_rejects_invalid_syntax_without_claiming_structural_success() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let invalid = [
        "key: [one, two",
        "key: {name: value",
        "key: \"unterminated",
        "key: 'unterminated",
        "key:\n\tchild: value",
        "key: *not_defined",
        "---\nfirst: one\n---\nsecond: two",
        "key: \"bad\\qescape\"",
        "key: value\u{1}",
    ];
    for (index, body) in invalid.iter().enumerate() {
        fs::write(project.join(format!("invalid{index}.yml")), body).unwrap();
    }
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (index, body) in invalid.iter().enumerate() {
        let result = engine
            .lookup(&json!({"query_type":"file","query":format!("invalid{index}.yml")}))
            .unwrap();
        assert_eq!(
            result["structural_parse"]["status"], "syntax_error",
            "{}",
            body
        );
        assert!(result["symbols"].as_array().unwrap().is_empty());
        assert_eq!(result["structural_parse"]["text_search_available"], true);
    }
}

#[test]
fn self_developed_yaml_keeps_frozen_legacy_latin1_decoding_and_original_byte_hash() {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let raw = b"title: \xff\n";
    fs::write(project.join("encoding.yaml"), raw).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let file = engine
        .lookup(&json!({"query_type":"file","query":"encoding.yaml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "ready");
    assert_eq!(file["structural_parse"]["source_decoding"], "legacy_latin1");
    let source_hash = Sha256::digest(raw)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert_eq!(file["content_hash"], source_hash);
    let symbol = engine
        .lookup(&json!({"query_type":"symbol","query":"encoding.title"}))
        .unwrap();
    assert_eq!(symbol["evidence"][0]["content"], "title: ÿ");
    assert_eq!(symbol["evidence"][0]["content_hash"], file["content_hash"]);
}

#[test]
fn self_developed_yaml_validates_plain_flow_properties_and_document_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let valid = [
        "key: plain:without-space",
        "key: https://example.invalid/a#fragment",
        "\"quoted.key\": {nested: [one, {two: three}]}",
        "list:\n- one\n- two",
        "key:\n  line one\n  line two",
        "key: first line\n  second line",
        "it's: value",
        "key: [a:b, c]",
        "key: {x, y}",
        "key: [x: y]",
        "--- {key: value}\n",
        "key: !!str true",
        "key: &x [one, two]\nother: *x",
        "key: &x\n  nested: value\nother: *x",
        "key: &x {self: *x}",
        "%YAML 1.2\n---\nkey: value",
        "%TAG !e! tag:example.invalid,2026:\n---\nkey: !e!thing true",
        "key: {a: 1, a: 2}",
        "key: \"hello\\\n   world\"",
        "key: \"a\\x20b\\u4e2d\\U0001f600\"",
        "key: |2-\n    text\n",
        "key: >+\n  first\n\n  second\n",
    ];
    let invalid = [
        "key: [,one]",
        "key: [one,,two]",
        "key: {name: value,,other: x}",
        "key: {a: 1 b: 2}",
        "key: &\n",
        "key: &one &two value",
        "key: *unknown trailing",
        "key: |00\n text",
        "key: \"\\uD800\"",
        "key: [one, two] trailing",
        "%YAML 1.2\n%YAML 1.2\n---\nkey: value",
        "key: !undefined!thing value",
    ];
    for (prefix, cases) in [("valid", &valid[..]), ("invalid", &invalid[..])] {
        for (index, body) in cases.iter().enumerate() {
            fs::write(project.join(format!("{prefix}{index}.yaml")), body).unwrap();
        }
    }
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let mut mismatches = Vec::new();
    for (prefix, cases, status) in [
        ("valid", &valid[..], "ready"),
        ("invalid", &invalid[..], "syntax_error"),
    ] {
        for (index, body) in cases.iter().enumerate() {
            let result = engine
                .lookup(&json!({"query_type":"file","query":format!("{prefix}{index}.yaml")}))
                .unwrap();
            if result["structural_parse"]["status"] != status {
                mismatches.push(
                    json!({"input":body,"expected":status,"actual":result["structural_parse"]}),
                );
            }
        }
    }
    assert!(mismatches.is_empty(), "YAML grammar cases: {mismatches:#?}");
}

#[test]
fn self_developed_yaml_rejects_duplicate_anchor_like_the_frozen_loader() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(
        project.join("duplicate.yaml"),
        "first: &x old\nsecond: &x new\nuse: *x\n",
    )
    .unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let file = engine
        .lookup(&json!({"query_type":"file","query":"duplicate.yaml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "syntax_error");
    assert!(
        file["structural_parse"]["error"]
            .as_str()
            .unwrap()
            .contains("duplicate anchor")
    );
    assert!(file["symbols"].as_array().unwrap().is_empty());
}

#[test]
fn self_developed_yaml_alias_dependencies_keep_physical_anchors_after_duplicate_keys() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "key: &x {name: old}\nkey: {name: new}\nuse: *x\nlist:\n  - *x\n  - {nested: *x}\ninline: [*x, *x]\nrecursive: &self {value: *self}\n";
    fs::write(project.join("settings.yaml"), body).unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    let current = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.key.name"}))
        .unwrap();
    assert_eq!(current["evidence"][0]["content"], "key: {name: new}");
    let alias = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.use"}))
        .unwrap();
    assert_eq!(alias["evidence"][0]["content"], "use: *x");
    let dependencies = engine
        .lookup(&json!({"query_type":"dependencies","query":"settings.use","direction":"outgoing"}))
        .unwrap();
    let references = dependencies["references"].as_array().unwrap();
    assert_eq!(references.len(), 1, "{dependencies:#}");
    let reference = &references[0];
    assert_eq!(reference["dep_type"], "yaml_alias");
    assert_eq!(reference["line"], 3);
    assert_eq!(
        reference["content_hash"],
        alias["evidence"][0]["content_hash"]
    );
    let target = reference["to_symbol"]
        .as_str()
        .expect("A syntactic alias has its exact source anchor");
    assert_ne!(target, "settings.key");
    let anchor = engine
        .lookup(&json!({"query_type":"symbol","query":target}))
        .unwrap();
    assert_eq!(anchor["symbol"]["name"], "&x");
    assert_eq!(anchor["evidence"][0]["start_line"], 1);
    assert_eq!(anchor["evidence"][0]["content"], "key: &x {name: old}");
    let list = engine
        .lookup(
            &json!({"query_type":"dependencies","query":"settings.list","direction":"outgoing"}),
        )
        .unwrap();
    let list_refs = list["references"].as_array().unwrap();
    assert_eq!(list_refs.len(), 2, "{list:#}");
    assert!(list_refs.iter().all(|item| item["to_symbol"] == target));
    assert_eq!(
        list_refs
            .iter()
            .map(|item| item["line"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![5, 6]
    );
    let inline = engine
        .lookup(
            &json!({"query_type":"dependencies","query":"settings.inline","direction":"outgoing"}),
        )
        .unwrap();
    assert_eq!(
        inline["references"].as_array().unwrap().len(),
        1,
        "The existing graph deduplicates the same source/target/kind/line tuple"
    );
    let incoming = engine
        .lookup(&json!({"query_type":"dependencies","query":target,"direction":"incoming"}))
        .unwrap();
    assert_eq!(incoming["references"].as_array().unwrap().len(), 4);
    let recursive = engine.lookup(&json!({"query_type":"dependencies","query":"settings.recursive.value","direction":"both","depth":10})).unwrap();
    let recursive_refs = recursive["references"].as_array().unwrap();
    assert_eq!(
        recursive_refs.len(),
        2,
        "The existing graph includes both the containing mapping and the alias edge"
    );
    assert_eq!(
        recursive_refs
            .iter()
            .filter(|item| item["dep_type"] == "yaml_alias")
            .count(),
        1
    );
    assert!(
        recursive_refs
            .iter()
            .all(|item| item["to_symbol"].is_string())
    );
    drop(engine);
    let restarted = ContextEngine::from_database(&database).unwrap();
    assert_eq!(
        restarted
            .lookup(
                &json!({"query_type":"dependencies","query":"settings.use","direction":"outgoing"})
            )
            .unwrap()["references"],
        dependencies["references"]
    );
    fs::write(project.join("settings.yaml"), "key: new\nuse: plain\n").unwrap();
    assert!(
        restarted
            .lookup(&json!({"query_type":"dependencies","query":"settings.use"}))
            .is_err()
    );
    drop(restarted);
    let mut refreshed = ContextEngine::open(&project, &database).unwrap();
    refreshed.index(false).unwrap();
    assert!(
        refreshed
            .lookup(&json!({"query_type":"dependencies","query":"settings.use"}))
            .unwrap()["references"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        refreshed
            .lookup(&json!({"query_type":"symbol","query":target}))
            .is_err()
    );
}

#[test]
fn self_developed_yaml_retains_multiline_anchor_and_nonconstructing_tag_sources() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "\u{feff}wrapped:\r\n  &inner\r\n    name: 原文😀\r\ncopy: *inner\r\nobject: !!python/object/apply:os.system [not-executed]\r\n";
    fs::write(project.join("settings.yml"), body).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let file = engine
        .lookup(&json!({"query_type":"file","query":"settings.yml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "ready");
    assert_eq!(file["structural_parse"]["tag_construction"], "disabled");
    let nested = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.wrapped.name"}))
        .unwrap();
    assert_eq!(nested["evidence"][0]["content"], "    name: 原文😀");
    let copied = engine
        .lookup(
            &json!({"query_type":"dependencies","query":"settings.copy","direction":"outgoing"}),
        )
        .unwrap();
    let references = copied["references"].as_array().unwrap();
    assert_eq!(references.len(), 1);
    let target = references[0]["to_symbol"].as_str().unwrap();
    let original = engine
        .lookup(&json!({"query_type":"symbol","query":target}))
        .unwrap();
    assert_eq!(original["evidence"][0]["start_line"], 2);
    assert_eq!(original["evidence"][0]["end_line"], 3);
    assert_eq!(
        original["evidence"][0]["content"],
        "  &inner\n    name: 原文😀"
    );
    let object = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.object"}))
        .unwrap();
    assert_eq!(object["symbol"]["kind"], "VARIABLE");
    assert_eq!(
        object["evidence"][0]["content"],
        "object: !!python/object/apply:os.system [not-executed]"
    );
}

#[test]
fn self_developed_yaml_reports_resource_limits_instead_of_ready_truncated_structure() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(
        project.join("depth.yaml"),
        format!("root: {}value{}", "[".repeat(140), "]".repeat(140)),
    )
    .unwrap();
    fs::write(
        project.join("symbols.yaml"),
        (0..513)
            .map(|index| format!("key{index}: value\n"))
            .collect::<String>(),
    )
    .unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for name in ["depth.yaml", "symbols.yaml"] {
        let file = engine
            .lookup(&json!({"query_type":"file","query":name}))
            .unwrap();
        assert_eq!(
            file["structural_parse"]["status"], "resource_limit",
            "{name}: {file:#}"
        );
        assert_eq!(file["structural_parse"]["text_search_available"], true);
        assert!(file["symbols"].as_array().unwrap().is_empty());
    }
}
