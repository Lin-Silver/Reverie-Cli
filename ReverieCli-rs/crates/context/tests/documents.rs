use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn markdown_sections_preserve_body_scope_and_ignore_fenced_pseudo_headings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("guide.md"), "# Guide\nOverview.\n## Recovery\nRestore the journal before retrying.\n```python\n# Pseudo\n```\n## Next\nContinue.\n").unwrap();
    let mut engine = ContextEngine::open(&root, &dir.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let found = engine
        .lookup(&json!({"query_type":"symbol","query":"guide.Recovery"}))
        .unwrap();
    assert_eq!(found["symbol"]["start_line"], 3);
    assert_eq!(found["symbol"]["end_line"], 7);
    assert_eq!(found["symbol"]["parent"], "guide.Guide");
    assert!(
        found["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Restore the journal")
    );
    let outline = engine
        .lookup(&json!({"query_type":"outline","query":"guide.md"}))
        .unwrap();
    assert!(
        !outline["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "Pseudo")
    );
}

#[test]
fn text_and_rst_sections_are_structural_and_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("manual.rst"),
        "Recovery\n========\nRead the durable journal.\nNext\n----\nProceed.\n",
    )
    .unwrap();
    fs::write(
        root.join("novel.txt"),
        "第一章 归航\n飞船越过最后一座灯塔。\n第二章 余波\n她将坐标交给守夜人。\n",
    )
    .unwrap();
    let database = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &database).unwrap();
    engine.index(false).unwrap();
    drop(engine);
    let engine = ContextEngine::open(&root, &database).unwrap();
    let section = engine
        .lookup(&json!({"query_type":"symbol","query":"manual.Recovery"}))
        .unwrap();
    assert_eq!(section["symbol"]["language"], "rst");
    assert_eq!(section["symbol"]["end_line"], 3);
    assert!(
        section["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("durable journal")
    );
    let chapter = engine
        .lookup(&json!({"query_type":"symbol","query":"novel.第一章 归航"}))
        .unwrap();
    assert_eq!(chapter["symbol"]["end_line"], 2);
    assert!(
        chapter["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .contains("飞船")
    );
}

#[test]
fn markdown_file_anchors_return_the_actual_section_and_reject_unknown_anchors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("guide.md"), "# Guide\nOverview.\n## Save & Recover\nRestore the journal.\n## 存档 恢复\n读取原始记录。\n").unwrap();
    let mut engine = ContextEngine::open(&root, &dir.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let section = engine
        .lookup(&json!({"query_type":"file","query":"guide.md#save--recover"}))
        .unwrap();
    assert_eq!(section["evidence"][0]["start_line"], 3);
    assert_eq!(section["evidence"][0]["end_line"], 4);
    assert_eq!(section["file"], "guide.md");
    assert_eq!(section["anchor"], "save--recover");
    let cjk = engine
        .lookup(&json!({"query_type":"file","query":"guide.md#存档-恢复"}))
        .unwrap();
    assert_eq!(cjk["evidence"][0]["start_line"], 5);
    assert!(
        engine
            .lookup(&json!({"query_type":"file","query":"guide.md#missing"}))
            .is_err()
    );
    assert!(
        engine
            .lookup(&json!({"query_type":"file","query":"../guide.md#guide"}))
            .is_err()
    );
    fs::write(root.join("guide.md"), "# Guide\nReplaced.\n").unwrap();
    assert!(
        engine
            .lookup(&json!({"query_type":"file","query":"guide.md#guide"}))
            .is_err()
    );
}
