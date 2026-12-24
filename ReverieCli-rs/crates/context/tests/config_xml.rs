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

#[test]
fn tiled_tsx_with_crlf_and_an_xml_prologue_is_not_react_tsx() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(
        project.join("霜地.TSX"),
        "\u{feff}<!-- actually a tileset 🌙 -->\r\n<?tiled edited?>\r\n<tileset\r\n name=\"霜地\" tilewidth=\"8\" tileheight=\"8\">\r\n <tile id=\"1\"/>\r\n <tile id=\"2\"/>\r\n</tileset>\r\n",
    ).unwrap();
    fs::write(
        project.join("wrapped.tsx"),
        "<tileset\r\n name='room' tilewidth='8' tileheight='8'>\r\n <tile id='3'/>\r\n</tileset>",
    )
    .unwrap();
    fs::write(project.join("preview.tsx"), "/* sample <tileset> */\r\nexport function Preview() { return <Tileset title=\"霜地\"/>; }\r\n").unwrap();
    let mut engine = ContextEngine::open(&project, &dir.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (filename, symbol, line) in [
        ("霜地.TSX", "霜地.tileset.tile[2].@id", 6),
        ("wrapped.tsx", "wrapped.tileset.tile.@id", 3),
    ] {
        let details = engine
            .lookup(&json!({"query_type":"file","query":filename}))
            .unwrap();
        assert_eq!(
            details["structural_parse"]["backend"], "reverie_xml",
            "{filename}"
        );
        let item = engine
            .lookup(&json!({"query_type":"symbol","query":symbol}))
            .unwrap();
        assert_eq!(item["symbol"]["start_line"], line);
        assert_eq!(item["symbol"]["end_line"], line);
    }
    assert!(
        engine
            .lookup(&json!({"query_type":"file","query":"preview.tsx"}))
            .unwrap()["structural_parse"]
            .is_null()
    );
    assert_eq!(
        engine
            .lookup(&json!({"query_type":"symbol","query":"preview.Preview"}))
            .unwrap()["symbol"]["language"],
        "typescript"
    );
}

#[test]
fn structure_status_uses_the_indexed_extension_without_changing_file_identity() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    let rows = [
        (
            "场景.TMX",
            "<map>\r\n <layer name='霜地 🌙'/>\r\n</map>\r\n",
            "reverie_xml",
        ),
        (
            "settings.ToML",
            "[section]\r\nname = '霜地 🌙'\r\n",
            "reverie_toml",
        ),
        (
            "lantern.GLTF",
            "{\r\n \"asset\": {\"version\": \"2.0\"}, \"label\": \"霜地 🌙\"\r\n}\r\n",
            "native_json",
        ),
    ];
    for (filename, text, _) in rows {
        fs::write(project.join(filename), text).unwrap();
    }
    let mut engine = ContextEngine::open(&project, &dir.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (filename, text, backend) in rows {
        let item = engine
            .lookup(&json!({"query_type":"file","query":filename}))
            .unwrap();
        assert_eq!(item["file"], filename);
        assert_eq!(
            item["content_hash"],
            reverie_context::scan::hash_bytes(text.as_bytes())
        );
        assert_eq!(
            item["evidence"][0]["content"],
            text.lines().collect::<Vec<_>>().join("\n")
        );
        assert_eq!(item["structural_parse"]["backend"], backend, "{filename}");
        assert_eq!(item["structural_parse"]["status"], "ready");
    }
}

#[test]
fn tileset_named_jsx_with_js_attributes_remains_tsx() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    let fixtures = [
        (
            "expression.tsx",
            "<tileset\r\n data-tone={palette.frost}\r\n {...options}\r\n/>\r\n",
        ),
        ("boolean.tsx", "<tileset\r\n selected\r\n/>\r\n"),
        ("other.tsx", "<tileset-preview\r\n type='simple'/>\r\n"),
    ];
    for (filename, body) in fixtures {
        fs::write(project.join(filename), body).unwrap();
    }
    let mut engine = ContextEngine::open(&project, &dir.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for (filename, body) in fixtures {
        let file = engine
            .lookup(&json!({"query_type":"file","query":filename}))
            .unwrap();
        assert!(file["structural_parse"].is_null(), "{filename}");
        assert_eq!(
            file["evidence"][0]["content"],
            body.lines().collect::<Vec<_>>().join("\n")
        );
    }
}

#[test]
fn tiled_lookup_resolves_only_existing_catalog_paths_at_the_requested_revision() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    for sub in ["levels", "tiles", "image", "private"] {
        fs::create_dir_all(project.join(sub)).unwrap();
    }
    fs::write(project.join(".gitignore"), "private/\n").unwrap();
    fs::write(project.join("private/ignore.tsx"), "<tileset/>").unwrap();
    fs::write(dir.path().join("external.xml"), "<sentinel/>").unwrap();
    fs::write(
        project.join("levels/港口.TMX"),
        concat!(
            "<map>\r\n",
            " <!-- <tileset source='../private/ignored.tsx'/> -->\r\n",
            " <tileset firstgid='1'\r\n",
            "   source='../tiles/霜地&amp;月.TSX'/>\r\n",
            " <tileset source='../../external.xml'/>\r\n",
            " <tileset source='file:///external.xml'/>\r\n",
            " <tileset source='../private/ignore.tsx'/>\r\n",
            " <property source='../tiles/霜地&amp;月.TSX'/>\r\n",
            "</map>\r\n",
        ),
    )
    .unwrap();
    fs::write(
        project.join("tiles/霜地&月.TSX"),
        "<tileset name='霜地'>\r\n <image source='../image/snow.svg'/>\r\n <tile id='1'><image source='../image/binary.png'/></tile>\r\n</tileset>\r\n",
    )
    .unwrap();
    fs::write(project.join("image/snow.svg"), "<svg/>").unwrap();
    fs::write(project.join("image/binary.png"), [0u8, 1, 2, 3]).unwrap();

    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &db).unwrap();
    engine.index(false).unwrap();
    drop(engine);
    let lookup = |file: &str, kind: &str, limit: u32| {
        ContextEngine::from_database(&db)
            .unwrap()
            .lookup(&json!({"query_type":kind,"query":file,"limit":limit}))
            .unwrap()
    };
    let from = lookup("levels/港口.TMX", "file", 20);
    let to = lookup("tiles/霜地&月.TSX", "outline", 20);
    assert_eq!(from["structural_parse"]["status"], "ready");
    assert_eq!(to["structural_parse"]["status"], "ready");
    assert_eq!(
        from["resource_references"],
        json!([
            {"line":4,"kind":"tiled_tileset","target_text":"../tiles/霜地&月.TSX","target_path":"tiles/霜地&月.TSX","target_content_hash":to["content_hash"],"resolution":"indexed"},
            {"line":5,"kind":"tiled_tileset","target_text":"../../external.xml","target_path":null,"target_content_hash":null,"resolution":"outside_workspace"},
            {"line":6,"kind":"tiled_tileset","target_text":"file:///external.xml","target_path":null,"target_content_hash":null,"resolution":"not_local_relative"},
            {"line":7,"kind":"tiled_tileset","target_text":"../private/ignore.tsx","target_path":null,"target_content_hash":null,"resolution":"not_indexed"}
        ])
    );
    let into = lookup("image/snow.svg", "file", 20);
    assert_eq!(
        to["resource_references"],
        json!([
            {"line":2,"kind":"tiled_image","target_text":"../image/snow.svg","target_path":"image/snow.svg","target_content_hash":into["content_hash"],"resolution":"indexed"},
            {"line":3,"kind":"tiled_image","target_text":"../image/binary.png","target_path":null,"target_content_hash":null,"resolution":"not_indexed"}
        ])
    );
    let limited = lookup("levels/港口.TMX", "outline", 1);
    assert_eq!(
        limited["resource_references"],
        json!([from["resource_references"][0]])
    );
    assert_eq!(limited["limit_reached"], true);
}
