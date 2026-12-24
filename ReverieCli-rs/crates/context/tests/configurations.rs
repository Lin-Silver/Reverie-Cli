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

#[test]
fn gltf_file_outline_reports_only_direct_external_uris_with_exact_source_lines() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir_all(project.join("scenes")).unwrap();
    fs::create_dir_all(project.join("buffers")).unwrap();
    let asset = "ABCD";
    fs::write(project.join("buffers/雪 asset.txt"), asset).unwrap();
    let scene = concat!(
        "{\r\n",
        "  \"asset\":{\"version\":\"2.0\"},\r\n",
        "  \"buffers\":[\r\n",
        "    {\"uri\":\"../buffers/%E9%9B%AA%20asset.txt\",\"byteLength\":4},\r\n",
        "    {\"uri\":\"data:application/octet-stream;base64,QUJDRA==\",\"byteLength\":4},\r\n",
        "    {\"uri\":\"../../unrelated.bin\",\"byteLength\":4}\r\n",
        "  ],\r\n",
        "  \"images\":[\r\n",
        "    {\"uri\":\"../textures/local.png\"},\r\n",
        "    {\"bufferView\":0,\"mimeType\":\"image/png\"},\r\n",
        "    {\"uri\":\"../buffers%2f%E9%9B%AA%20asset.txt\"},\r\n",
        "    {\"uri\":\"not-the-first.png\",\"uri\":\"not-the-second.png\"},\r\n",
        "    {\"uri\":\"https://fixtures.invalid/never-read.png\"},\r\n",
        "    {\"uri\":\"../textures/invalid.png\",\"bufferView\":0}\r\n",
        "  ],\r\n",
        "  \"extras\":{\"images\":[{\"uri\":\"not-a-root-image.png\"}]}\r\n",
        "}\r\n"
    );
    fs::write(project.join("scenes/场景.GLTF"), scene).unwrap();
    fs::write(project.join("scenes/ordinary.json"), scene).unwrap();
    fs::write(
        project.join("scenes/ambiguous.gltf"),
        r#"{"asset":{"version":"2.0"},"images":[{"uri":"one.png"}],"images":[{"uri":"two.png"}]}"#,
    )
    .unwrap();
    fs::write(
        project.join("scenes/other.gltf"),
        r#"{"asset":{"version":"1.0"},"images":[{"uri":"one.png"}]}"#,
    )
    .unwrap();
    fs::write(
        project.join("scenes/broken.gltf"),
        r#"{"asset":{"version":"2.0"},"images":["#,
    )
    .unwrap();
    let database = root.path().join("index.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    drop(engine);
    let engine = ContextEngine::from_database(&database).unwrap();
    let lookup = |query: &str, query_type: &str, limit: usize| {
        engine
            .lookup(&json!({"query_type":query_type,"query":query,"limit":limit}))
            .unwrap()
    };
    let outline = lookup("scenes/场景.GLTF", "outline", 20);
    let file = lookup("scenes/场景.GLTF", "file", 20);
    let buffer = lookup("buffers/雪 asset.txt", "outline", 20);
    assert_eq!(outline["structural_parse"]["status"], "ready");
    assert_eq!(outline["resource_references"], file["resource_references"]);
    assert_eq!(
        outline["resource_references"],
        json!([
            {"kind":"gltf_buffer","line":4,"target_text":"../buffers/%E9%9B%AA%20asset.txt","target_path":"buffers/雪 asset.txt","target_content_hash":buffer["content_hash"],"resolution":"indexed"},
            {"kind":"gltf_buffer","line":6,"target_text":"../../unrelated.bin","target_path":null,"target_content_hash":null,"resolution":"outside_workspace"},
            {"kind":"gltf_image","line":9,"target_text":"../textures/local.png","target_path":null,"target_content_hash":null,"resolution":"not_indexed"},
            {"kind":"gltf_image","line":11,"target_text":"../buffers%2f%E9%9B%AA%20asset.txt","target_path":null,"target_content_hash":null,"resolution":"invalid_uri"},
            {"kind":"gltf_image","line":13,"target_text":"https://fixtures.invalid/never-read.png","target_path":null,"target_content_hash":null,"resolution":"not_local_relative"}
        ])
    );
    let capped = lookup("scenes/场景.GLTF", "outline", 2);
    assert_eq!(capped["resource_references"].as_array().unwrap().len(), 2);
    assert_eq!(capped["resource_references_truncated"], true);
    for name in [
        "ordinary.json",
        "ambiguous.gltf",
        "other.gltf",
        "broken.gltf",
    ] {
        let other = lookup(&format!("scenes/{name}"), "outline", 20);
        assert!(
            other.get("resource_references").is_none(),
            "{name}: {other}"
        );
        assert_eq!(
            other["structural_parse"]["status"],
            if name == "broken.gltf" {
                "syntax_error"
            } else {
                "ready"
            }
        );
    }
}

#[test]
fn godot_external_resources_use_nearest_confirmed_project_metadata_without_widening_index() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    for path in [
        "游戏/maps",
        "游戏/scripts",
        "游戏/sub/maps",
        "游戏/sub/scripts",
        "orphan/maps",
        "scripts",
        "游戏/bad/maps",
        "游戏/bad/project.godot",
    ] {
        fs::create_dir_all(project.join(path)).unwrap();
    }
    for f in ["游戏/project.godot", "游戏/sub/project.godot"] {
        fs::write(project.join(f), "config_version=5\n[application]\n").unwrap();
    }
    for name in [
        "游戏/scripts/风.gd",
        "游戏/sub/scripts/风.gd",
        "scripts/风.gd",
    ] {
        fs::write(project.join(name), format!("extends Node\n# {name}\n")).unwrap();
    }
    let basic = "[gd_scene format=3]\r\n[ext_resource type=\"Script\" path=\"res://scripts/风.gd\" id=\"1\"]\r\n[node name=\"本地场景\" type=\"Node2D\"]\r\n";
    for f in [
        "游戏/sub/maps/侧门.tscn",
        "orphan/maps/未匹配.tscn",
        "游戏/bad/maps/无效标记.tscn",
    ] {
        fs::write(project.join(f), basic).unwrap();
    }
    fs::write(
        project.join("游戏/maps/本地.TSCN"),
        concat!(
            "; actual scene 🌙\r\n",
            "[gd_scene load_steps=4 format=3]\r\n",
            "[ext_resource type=\"Script\" path=\"res://scripts/风.gd\" id=\"1\"]\r\n",
            "[ext_resource type=\"Script\" path=\"res://../scripts/风.gd\" id=\"2\"]\r\n",
            "[ext_resource type=\"Script\" path=\"uid://unresolved\" id=\"3\"]\r\n",
            "[ext_resource type=\"Script\" path=\"res://scripts/风.gd\" path=\"bad\" id=\"dup\"]\r\n",
            "[node name=\"本地场景\" type=\"Node2D\"]\r\n",
            "[ext_resource type=\"Script\" path=\"res://late.gd\" id=\"late\"]\r\n",
        ),
    )
    .unwrap();
    fs::write(
        project.join("游戏/maps/设置.TRES"),
        "[gd_resource type=\"Resource\" format=3]\r\n[ext_resource type=\"Texture2D\" path=\"res://art/texture.png\" id=\"1\"]\r\n[resource]\r\n",
    )
    .unwrap();
    let db = dir.path().join("catalog.sqlite3");
    let mut engine = ContextEngine::open(&project, &db).unwrap();
    engine.index(false).unwrap();
    drop(engine);
    let engine = ContextEngine::from_database(&db).unwrap();
    let outline = |q: &str| {
        engine
            .lookup(&json!({"query_type":"outline","query":q}))
            .unwrap()
    };
    let map = outline("游戏/maps/本地.TSCN");
    let local = outline("游戏/scripts/风.gd");
    assert_eq!(
        map["resource_references"],
        json!([
            {"line":3,"kind":"godot_ext_resource","target_text":"res://scripts/风.gd","resolution":"indexed","target_path":"游戏/scripts/风.gd","target_content_hash":local["content_hash"]},
            {"line":4,"kind":"godot_ext_resource","target_text":"res://../scripts/风.gd","resolution":"outside_workspace","target_path":null,"target_content_hash":null},
            {"line":5,"kind":"godot_ext_resource","target_text":"uid://unresolved","resolution":"not_local_relative","target_path":null,"target_content_hash":null}
        ])
    );
    let nested = outline("游戏/sub/maps/侧门.tscn")["resource_references"][0].clone();
    assert_eq!(nested["target_path"], "游戏/sub/scripts/风.gd");
    assert_ne!(nested["target_content_hash"], local["content_hash"]);
    for f in ["orphan/maps/未匹配.tscn", "游戏/bad/maps/无效标记.tscn"] {
        let edge = &outline(f)["resource_references"][0];
        assert_eq!(
            edge["resolution"],
            "godot_project_root_unverified",
            "{outline}",
            outline = outline(f)
        );
        assert!(edge["target_path"].is_null());
    }
    let texture = outline("游戏/maps/设置.TRES");
    assert_eq!(texture["resource_references"][0]["line"], 2);
    assert_eq!(
        texture["resource_references"][0]["resolution"],
        "not_indexed"
    );
}
