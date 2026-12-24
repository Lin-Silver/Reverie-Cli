use reverie_context::{ContextEngine, scan};
use serde_json::json;
use std::{collections::BTreeSet, fs};

// Each family has an actual declaration, a similar-looking non-declaration,
// and a physical source range. Do not infer full grammar support from this test.
#[test]
fn supported_formats_keep_structure_and_drop_old_or_binary_content() {
    let cases = [
        (
            "py pyi pyw",
            "# def Fake(): ...\nasync def Beacon(value: int) -> int:\n    return value",
            "Beacon",
            2,
        ),
        (
            "js jsx mjs cjs",
            "// function Fake() {}\nasync function Beacon() { return 1; }",
            "Beacon",
            2,
        ),
        (
            "ts tsx",
            "// class Fake {}\nexport class Beacon<T> { value?: T; }",
            "Beacon",
            2,
        ),
        (
            "rs",
            "// fn Fake() {}\npub async fn Beacon<T>(x: T) -> T { x }",
            "Beacon",
            2,
        ),
        (
            "c h",
            "/* void Fake() {} */\nint Beacon(void) { return 1; }",
            "Beacon",
            2,
        ),
        (
            "cpp cc cxx hpp hh hxx",
            "// void Fake() {}\nnamespace Ship { int Beacon() { return 1; } }",
            "Beacon",
            2,
        ),
        (
            "cs",
            "// class Fake {}\nnamespace Ship { class Beacon<T> {} }",
            "Beacon",
            2,
        ),
        (
            "go",
            "package ship // func Fake() {}\nfunc Beacon() int { return 1 }",
            "Beacon",
            2,
        ),
        ("java", "// class Fake {}\nclass Beacon<T> {}", "Beacon", 2),
        (
            "zig",
            "// fn Fake() void {}\npub fn Beacon() void {}",
            "Beacon",
            2,
        ),
        (
            "html htm",
            "<!-- <p id='Fake'></p> -->\n<main id=\"Beacon\">雪</main>",
            "Beacon",
            2,
        ),
        (
            "css scss less",
            "/* .Fake { color:red; } */\n.Beacon { color: blue; }",
            ".Beacon",
            2,
        ),
        ("sass", "// .Fake\n.Beacon\n  color: blue", ".Beacon", 2),
        (
            "lua",
            "-- function Fake() end\nfunction Beacon() return 1 end",
            "Beacon",
            2,
        ),
        (
            "gd",
            "# func Fake(): pass\nfunc Beacon():\n    return 1",
            "Beacon",
            2,
        ),
        ("md mdx", "> # Fake\n## Beacon\n雪🌑", "Beacon", 2),
        ("rst", ".. Fake\nBeacon\n======\n雪🌑", "Beacon", 2),
        (
            "txt",
            "“第一章 Fake”\n第十二章 Beacon\n雪🌑",
            "第十二章 Beacon",
            2,
        ),
        (
            "json",
            "{\n  \"Beacon\": {\"text\":\"Fake\"}\n}",
            "Beacon",
            2,
        ),
        (
            "gltf",
            "{\"asset\":{\"version\":\"2.0\"},\n  \"extras\": {\"text\":\"Fake\"}\n}",
            "extras",
            2,
        ),
        ("yaml yml", "# Fake: 0\nBeacon:\n  text: 雪", "Beacon", 2),
        (
            "xml",
            "<!-- <Fake/> -->\n<Beacon><text>雪</text></Beacon>",
            "Beacon",
            2,
        ),
        (
            "svg",
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- <Fake/> -->\n<g id=\"Beacon\"/>\n</svg>",
            "g",
            2,
        ),
        (
            "tmx",
            "<map><!-- <Fake/> -->\n<layer name=\"Beacon\"/>\n</map>",
            "layer",
            2,
        ),
        ("toml", "# [Fake]\n[Beacon]\nname = '雪'", "Beacon", 2),
        ("ini cfg conf", "; [Fake]\n[Beacon]\nname = 雪", "Beacon", 2),
        (
            "shader glsl hlsl vert frag",
            "/* float Fake() {} */\nfloat Beacon(float x) {\n    return x;\n}",
            "Beacon",
            2,
        ),
        (
            "tscn",
            "[gd_scene format=3]\n[node name=\"Beacon\" type=\"Node\"]\n; [node name=\"Fake\"]",
            "Beacon",
            2,
        ),
        (
            "tres",
            "[gd_resource type=\"Resource\" format=3]\n[sub_resource type=\"Resource\" id=\"Beacon\"]\n; [sub_resource id=\"Fake\"]\n[resource]",
            "Beacon",
            2,
        ),
        ("obj", "# o Fake\no Beacon\nv 0.0 1.0 2.0", "Beacon", 2),
    ];
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let database = dir.path().join("index.db");
    let mut fixtures = Vec::new();
    for (family, body, expected, start) in cases {
        for ext in family.split_whitespace() {
            let name = format!("船_{ext}.{}", ext.to_ascii_uppercase());
            let bytes = format!("\u{feff}{}\r\n", body.replace('\n', "\r\n"));
            fs::write(root.join(&name), &bytes).unwrap();
            fixtures.push((ext, name, bytes, body, expected, start));
        }
    }
    assert_eq!(
        fixtures
            .iter()
            .map(|f| f.0.to_owned())
            .collect::<BTreeSet<_>>(),
        scan::default_options(&root)
            .unwrap()
            .extensions
            .into_iter()
            .collect()
    );
    let mut engine = ContextEngine::open(&root, &database).unwrap();
    assert_eq!(engine.index(false).unwrap()["indexed"], fixtures.len());
    drop(engine);
    let mut engine = ContextEngine::from_database(&database).unwrap();
    let mut missing = Vec::new();
    for (ext, name, bytes, body, expected, start) in &fixtures {
        let out = engine
            .lookup(&json!({"query_type":"file","query":name}))
            .unwrap();
        assert_eq!(out["evidence"][0]["content"], *body, "{ext}");
        assert_eq!(
            out["evidence"][0]["end_line"],
            body.lines().count(),
            "{ext}"
        );
        assert_eq!(out["content_hash"], scan::hash_bytes(bytes.as_bytes()));
        let symbols = out["symbols"].as_array().unwrap();
        assert!(
            !symbols
                .iter()
                .any(|s| s["name"] == "Fake" || s["name"] == ".Fake"),
            "{out}"
        );
        if !symbols.iter().any(|s| {
            s["name"] == *expected
                && s["start_line"] == *start
                && s["file_path"] == *name
                && s["content_hash"] == out["content_hash"]
        }) {
            missing.push(*ext);
        }
        fs::write(root.join(name), b"\x00Binary\x00Beacon").unwrap();
    }
    let changed = engine.index(false).unwrap();
    assert_eq!(changed["skipped"], fixtures.len());
    assert!(engine.query("Beacon", 10, 12000).unwrap().is_empty());
    assert_eq!(engine.status().unwrap()["symbols"], 0);
    assert!(
        missing.is_empty(),
        "Missing physical declarations: {missing:?}"
    );
}
