use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn self_developed_xml_preserves_actual_element_attribute_and_text_ranges() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- <fake key='wrong'/> -->\n<game xmlns:r=\"urn:render\">\n  <r:settings\n      enabled=\"true\"\n      title=\"中文😀 &amp; &#x41;\">\n    <![CDATA[literal <not_a_node>]]>\n    <path>assets/map.tmx</path>\n  </r:settings>\n</game>\n";
    fs::write(project.join("settings.xml"), body).unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    let node = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.game.r:settings"}))
        .unwrap();
    assert_eq!(node["symbol"]["start_line"], 4);
    assert_eq!(node["symbol"]["end_line"], 9);
    assert_eq!(node["symbol"]["parent"], "settings.game");
    let attr = engine
        .lookup(&json!({"query_type":"symbol","query":"settings.game.r:settings.@title"}))
        .unwrap();
    assert_eq!(attr["symbol"]["start_line"], 6);
    assert_eq!(attr["symbol"]["end_line"], 6);
    assert!(
        attr["symbol"]["signature"]
            .as_str()
            .unwrap()
            .contains("中文😀 & A")
    );
    assert!(
        attr["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("&amp;")
    );
    let file = engine
        .lookup(&json!({"query_type":"file","query":"settings.xml"}))
        .unwrap();
    assert_eq!(file["structural_parse"]["status"], "ready");
    assert_eq!(file["structural_parse"]["backend"], "reverie_xml");
    assert_eq!(file["structural_parse"]["external_entities"], "disabled");
    let outline = engine
        .lookup(&json!({"query_type":"outline","query":"settings.xml"}))
        .unwrap();
    let rendered = serde_json::to_string(&outline).unwrap();
    assert!(!rendered.contains("not_a_node\""));
    assert!(!rendered.contains("settings.fake"));
    drop(engine);
    let engine = ContextEngine::from_database(&database).unwrap();
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"settings.game.r:settings.path"}))
            .is_ok()
    );
}

#[test]
fn self_developed_xml_reports_malformed_syntax_without_claiming_partial_structure() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    for (name, body) in [
        (
            "mismatch.xml",
            "<game>\n  <renderer>Vulkan</wrong>\n</game>",
        ),
        ("duplicate.xml", "<game enabled='1' enabled='2'/>"),
        (
            "entity.xml",
            "<!DOCTYPE game SYSTEM 'file:///never-read-private.txt'>\n<game>&private;</game>",
        ),
    ] {
        fs::write(project.join(name), body).unwrap();
    }
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for name in ["mismatch.xml", "duplicate.xml", "entity.xml"] {
        let file = engine
            .lookup(&json!({"query_type":"file","query":name}))
            .unwrap();
        assert_eq!(file["structural_parse"]["status"], "syntax_error", "{file}");
        assert!(
            file["structural_parse"]["error"]
                .as_str()
                .unwrap()
                .contains("line")
        );
        assert!(!file["evidence"].as_array().unwrap().is_empty());
    }
    assert!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"mismatch.game.renderer"}))
            .is_err()
    );
}

#[test]
fn self_developed_xml_keeps_duplicate_siblings_distinct_and_detects_tiled_tsx() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("tiles.tsx"),"<?xml version='1.0'?>\n<tileset name='terrain' tilewidth='32' tileheight='32'>\n  <tile id='0'><properties><property name='type' value='grass'/></properties></tile>\n  <tile id='1'><properties><property name='type' value='stone'/></properties></tile>\n</tileset>\n").unwrap();
    fs::write(
        project.join("scene.tmx"),
        "<map>\n <tileset source='tiles.tsx'/>\n</map>",
    )
    .unwrap();
    fs::write(
        project.join("view.tsx"),
        "export function View() { return <div title=\"terrain\">hello</div>; }\n",
    )
    .unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (symbol, line) in [
        ("tiles.tileset.tile.@id", 3),
        ("tiles.tileset.tile[2].@id", 4),
    ] {
        let node = engine
            .lookup(&json!({"query_type":"symbol","query":symbol}))
            .unwrap();
        assert_eq!(node["symbol"]["start_line"], line);
    }
    let tiles = engine
        .lookup(&json!({"query_type":"file","query":"tiles.tsx"}))
        .unwrap();
    assert_eq!(tiles["structural_parse"]["backend"], "reverie_xml");
    let view = engine
        .lookup(&json!({"query_type":"symbol","query":"view.View"}))
        .unwrap();
    assert_eq!(view["symbol"]["language"], "typescript");
    assert!(
        view["symbol"]["signature"]
            .as_str()
            .unwrap()
            .contains("View")
    );
}
