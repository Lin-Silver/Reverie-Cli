use reverie_context::ContextEngine;
use serde_json::{Value, json};
use std::fs;

fn lookup(files: &[(&str, &str)], kind: &str, query: &str) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    for (name, body) in files {
        fs::write(project.join(name), body).unwrap();
    }
    let path = dir.path().join("context.db");
    ContextEngine::open(&project, &path)
        .unwrap()
        .index(false)
        .unwrap();
    ContextEngine::from_database(&path)
        .unwrap()
        .lookup(&json!({"query_type":kind,"query":query}))
        .unwrap()
}

#[test]
fn chapter_prose_is_not_a_number_or_a_title() {
    let body = "\u{feff}第一章 夜\r\n第一部手机坏了。\r\nChapter contents\r\nChapter 123abc\r\nChapter IV: Dawn\r\n第二章：雪🌙\r\n尾声\r\n";
    let out = lookup(&[("story.txt", body)], "outline", "story.txt");
    let spans: Vec<_> = out["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| json!([s["name"], s["start_line"], s["end_line"]]))
        .collect();
    assert_eq!(
        json!(spans),
        json!([
            ["第一章 夜", 1, 4],
            ["Chapter IV: Dawn", 5, 5],
            ["第二章：雪🌙", 6, 6],
            ["尾声", 7, 7]
        ])
    );
}

#[test]
fn markdown_tilde_fence_and_comment_hide_pseudo_sections() {
    let body = "# A\ntext\n~~~\n# fake\n~~~\n<!--\n## hidden\n-->\n## B\nend";
    let out = lookup(&[("note.mdx", body)], "outline", "note.mdx#a");
    assert_eq!(out["symbols"][0]["end_line"], 8, "{out}");
    assert_eq!(out["children"].as_array().unwrap().len(), 1);
    assert_eq!(out["children"][0]["start_line"], 9);
}

#[test]
fn rst_adornment_does_not_hide_later_sections() {
    let out = lookup(
        &[("guide.rst", "One\n~~~\n\nTwo\n---\nbody")],
        "outline",
        "guide.rst",
    );
    assert_eq!(out["symbols"][0]["end_line"], 3, "{out}");
    assert_eq!(out["symbols"][1]["start_line"], 4);
}

#[test]
fn explicit_import_alias_beats_unrelated_unique_name() {
    let out = lookup(
        &[
            ("a.py", "def save(): pass\n"),
            ("b.py", "def put(): pass\n"),
            (
                "c.py",
                "from a import save as put\nasync def run():\n    put()\n",
            ),
        ],
        "dependencies",
        "c.run",
    );
    assert_eq!(out["references"][0]["to_symbol"], "a.save", "{out}");
}

#[test]
fn receiver_call_is_not_bound_to_local_function() {
    let out = lookup(
        &[(
            "ship.py",
            "class Ship:\n    def tick(self): pass\n    def run(self):\n        def tick(): pass\n        self.tick()\n",
        )],
        "dependencies",
        "ship.Ship.run",
    );
    assert_eq!(out["references"][0]["to_symbol"], "ship.Ship.tick", "{out}");
}

#[test]
fn gdscript_named_enum_is_a_child_of_the_script() {
    let out = lookup(
        &[(
            "game.gd",
            "class_name Ship\nextends Node\nenum State { IDLE, RUN }\n",
        )],
        "outline",
        "game.gd",
    );
    assert!(
        out["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["qualified_name"] == "game.Ship.State"
                && s["kind"] == "ENUM"
                && s["start_line"] == 3),
        "{out}"
    );
}
