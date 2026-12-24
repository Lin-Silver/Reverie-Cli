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

#[test]
fn direct_document_anchors_keep_distinct_authored_and_generated_suffixes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(root.join("资料")).unwrap();
    let first = "资料/指南#附录.md";
    let second = "资料/倒序.md";
    fs::write(
        root.join(first),
        "# 开始\r\n引言。\r\n## 排查\r\n第一段。\r\n## 排查-1\r\n作者原编号。\r\n## 排查\r\n第二次重复。\r\n## 排查\r\n第三次重复。\r\n## 排查-3\r\n作者后置编号。\r\n",
    )
    .unwrap();
    fs::write(
        root.join(second),
        "# Start\nIntro.\n## Repeat\nFirst.\n## Repeat\nDuplicate.\n## Repeat-1\nAuthored after duplicate.\n",
    )
    .unwrap();
    let mut engine = ContextEngine::open(&root, &dir.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let lookup = |query: &str| engine.lookup(&json!({"query_type":"file","query":query,"limit":1}));
    assert_eq!(lookup(first).unwrap()["file"], first);
    for (slug, start, line) in [
        ("排查", 3, "第一段。"),
        ("排查-1", 5, "作者原编号。"),
        ("排查-2", 7, "第二次重复。"),
        ("排查-3", 9, "第三次重复。"),
        ("排查-3-1", 11, "作者后置编号。"),
    ] {
        let result = lookup(&format!("{first}#{slug}")).unwrap();
        assert_eq!(result["evidence"][0]["start_line"], start, "{slug}");
        assert_eq!(result["anchor"], slug);
        assert!(
            result["evidence"][0]["content"]
                .as_str()
                .unwrap()
                .ends_with(line)
        );
    }
    assert_eq!(
        lookup(&format!("{second}#repeat-1")).unwrap()["evidence"][0]["start_line"],
        5
    );
    assert_eq!(
        lookup(&format!("{second}#repeat-1-1")).unwrap()["evidence"][0]["start_line"],
        7
    );
}

#[test]
fn absolute_and_copied_unicode_fragments_select_original_worktree_document_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let filename = "手册#原本.md";
    let source = root.join(filename);
    fs::write(
        &source,
        "# 引言\r\n简介。\r\n## 排查 原始\r\n原始证据🌙。\r\n",
    )
    .unwrap();
    let unrelated = dir.path().join("unrelated.md");
    fs::write(&unrelated, "## 排查 原始\n这个外部文件不能被读取。\n").unwrap();
    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    engine.index(false).unwrap();
    drop(engine);
    let engine = ContextEngine::from_database(&db).unwrap();
    let lookup = |query: &str| engine.lookup(&json!({"query_type":"file","query":query}));
    let unicode = "排查-原始";
    let encoded = "%E6%8E%92%E6%9F%A5-%E5%8E%9F%E5%A7%8B";
    let expected = lookup(&format!("{filename}#{unicode}")).unwrap();
    assert_eq!(
        expected["evidence"][0]["content"],
        "## 排查 原始\n原始证据🌙。"
    );
    for query in [
        format!("{}#{unicode}", source.display()),
        format!("{}#{encoded}", source.display()),
        format!("{filename}#{encoded}"),
        format!("{filename}#{}", encoded.to_ascii_lowercase()),
    ] {
        assert_eq!(lookup(&query).unwrap(), expected, "{query}");
    }
    for query in [
        format!("{}#{unicode}", unrelated.display()),
        format!("{filename}#%GG"),
        format!("{filename}#%E9"),
        format!("{filename}#%2Foutside"),
        format!("{filename}#%252Foutside"),
    ] {
        assert!(lookup(&query).is_err(), "{query}");
    }
}

#[test]
fn markdown_symbol_uses_the_structural_parent_when_headings_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let file = root.join("trail.md");
    let before = "# Trail\nOpening.\n## Water stop\nWest.\n### Filter note\nUse cloth.\n## Water stop\nEast.\n### Water stop\nSide alcove.\n#### Marker\nPainted blue.\n### Refill note\nUse pump.\n";
    let after = before.replacen("## Water stop", "## Rest point", 1);
    fs::write(&file, before).unwrap();
    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    engine.index(false).unwrap();

    fn symbol(engine: &ContextEngine, query: &str) -> reverie_context::Result<serde_json::Value> {
        engine.lookup(&json!({
            "query_type":"symbol", "query":format!("trail.{query}"), "include_dependencies":false
        }))
    }
    let prior = symbol(&engine, "Refill note").unwrap();
    let first = symbol(&engine, "Filter note").unwrap();
    let nested = symbol(&engine, "Marker").unwrap();
    fs::write(&file, after).unwrap();
    let err = symbol(&engine, "Refill note").unwrap_err().to_string();
    assert!(err.contains("changed since indexing"), "{err}");
    engine.index(false).unwrap();
    drop(engine);
    let engine = ContextEngine::from_database(&db).unwrap();
    let current = symbol(&engine, "Refill note").unwrap();
    assert_eq!(current["parent"]["start_line"], 7);
    assert_eq!(current["evidence"][0]["start_line"], 13);
    assert_ne!(
        prior["evidence"][0]["content_hash"],
        current["evidence"][0]["content_hash"]
    );
    assert_eq!(first["parent"]["start_line"], 3);
    assert_eq!(nested["parent"]["start_line"], 9);
    assert_eq!(prior["parent"]["start_line"], 7);
}

#[test]
fn missing_markdown_parent_does_not_return_a_same_named_heading() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("trail.md"),
        "# Trail\n## Water stop\nWest.\n## Water stop\nEast.\n### Refill note\nUse pump.\n",
    )
    .unwrap();
    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    engine.index(false).unwrap();
    drop(engine);
    let request = json!({
        "query_type":"symbol", "query":"trail.Refill note", "include_dependencies":false
    });
    for statement in [
        "UPDATE chunks SET symbol='trail.Unrelated' WHERE start_line=4",
        "DELETE FROM chunks WHERE start_line=4",
    ] {
        let conn = rusqlite::Connection::open(&db).unwrap();
        assert_eq!(conn.execute(statement, []).unwrap(), 1);
        drop(conn);
        let engine = ContextEngine::from_database(&db).unwrap();
        let result = engine.lookup(&request).unwrap();
        assert_eq!(result["parent"], serde_json::Value::Null);
        assert_eq!(result["evidence"][0]["start_line"], 6);
        assert_eq!(
            result["evidence"][0]["content"],
            "### Refill note\nUse pump."
        );
    }

    let conn = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        conn.execute(
            "UPDATE files SET body=CAST(X'FF' AS TEXT) WHERE path='trail.md'",
            []
        )
        .unwrap(),
        1
    );
    drop(conn);
    let engine = ContextEngine::from_database(&db).unwrap();
    let error = engine
        .lookup(&json!({
            "query_type":"symbol", "query":"trail.Refill note",
            "include_source":false, "include_dependencies":false
        }))
        .unwrap_err();
    assert!(
        matches!(
            error.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::Utf8Error(..) | rusqlite::Error::FromSqlConversionFailure(..))
        ),
        "{error}"
    );
}

#[test]
fn anchored_markdown_outline_selects_only_its_direct_children() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let file = root.join("trail.md");
    let before = "# Trail\n\n## Water stop\n#### Skipped depth\n##### Nested marker\n### Refill\n#### Nested sign\n### Reopen\n## Water stop\n### Refill\n### Safety\n## Return\n";
    fs::write(&file, before).unwrap();
    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    engine.index(false).unwrap();

    fn query(
        engine: &ContextEngine,
        kind: &str,
        query: &str,
        limit: u32,
    ) -> reverie_context::Result<serde_json::Value> {
        engine.lookup(
            &json!({"query_type":kind,"query":query,"limit":limit, "include_dependencies":false}),
        )
    }
    fn assert_children(result: &serde_json::Value, parent: u32, lines: &[u32], truncated: bool) {
        assert_eq!(result["symbols"].as_array().unwrap().len(), 1);
        assert_eq!(result["symbols"][0]["start_line"], parent);
        assert_eq!(
            result["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(|child| {
                    assert_eq!(child["file_path"], "trail.md");
                    assert_eq!(child["content_hash"], result["content_hash"]);
                    child["start_line"].as_u64().unwrap() as u32
                })
                .collect::<Vec<_>>(),
            lines
        );
        assert_eq!(result["children_truncated"], truncated);
    }
    let left = query(&engine, "outline", "trail.md#water-stop", 20).unwrap();
    assert_children(&left, 3, &[4, 6, 8], false);
    assert_children(
        &query(&engine, "outline", "trail.md#water-stop-1", 20).unwrap(),
        9,
        &[10, 11],
        false,
    );
    assert_children(
        &query(&engine, "outline", "trail.md#water-stop", 1).unwrap(),
        3,
        &[4],
        true,
    );
    assert!(
        query(&engine, "symbol", "trail.Water stop", 20)
            .unwrap_err()
            .to_string()
            .contains("ambiguous")
    );
    assert!(
        query(&engine, "outline", "trail.md", 20)
            .unwrap()
            .get("children")
            .is_none()
    );
    assert!(
        query(&engine, "file", "trail.md#water-stop-1", 20)
            .unwrap()
            .get("children")
            .is_none()
    );

    fs::write(
        &file,
        before.replace("#### Skipped depth", "## Skipped depth"),
    )
    .unwrap();
    assert!(
        query(&engine, "outline", "trail.md#water-stop", 20)
            .unwrap_err()
            .to_string()
            .contains("changed since indexing")
    );
    engine.index(false).unwrap();
    drop(engine);
    let engine = ContextEngine::from_database(&db).unwrap();
    let current = query(&engine, "outline", "trail.md#water-stop", 20).unwrap();
    assert_children(&current, 3, &[], false);
    assert_ne!(current["content_hash"], left["content_hash"]);
    assert_children(
        &query(&engine, "outline", "trail.md#water-stop-1", 20).unwrap(),
        9,
        &[10, 11],
        false,
    );
}

#[test]
fn cancelled_oversize_transition_preserves_catalog_and_refresh_distinguishes_skip() {
    use std::{cell::Cell, fs::FileTimes, time::Duration};

    const CAP: usize = 1_048_576;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir(&root).unwrap();
    let source = root.join("field.md");
    let alias = root.join("alias.md");
    let initial = b"# Field notes\n\n## Spring\nOld stone trough.\n";
    fs::write(&source, initial).unwrap();
    fs::write(&alias, "# Retired alias\n").unwrap();
    let modified = fs::metadata(&source).unwrap().modified().unwrap();
    let save = |bytes: &[u8]| {
        fs::write(&source, bytes).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
        assert_eq!(fs::metadata(&source).unwrap().modified().unwrap(), modified);
    };

    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    assert_eq!(engine.index(false).unwrap()["revision"], 1);
    let query = json!({"query_type":"outline","query":"field.md#spring"});
    let prior = engine.lookup(&query).unwrap();
    let mut large = vec![b' '; CAP + 1];
    large[..initial.len()].copy_from_slice(initial);
    save(&large);
    fs::remove_file(&alias).unwrap();

    // Probe the same real catalog from an independent connection. Cancel
    // on the second in-write callback, after the alias deletion is staged.
    let observer = rusqlite::Connection::open(&db).unwrap();
    observer.busy_timeout(Duration::ZERO).unwrap();
    let write_polls = Cell::new(0);
    let result = engine.index_with_cancel(false, &|| match observer
        .execute_batch("BEGIN IMMEDIATE; ROLLBACK;")
    {
        Ok(()) => false,
        Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
            write_polls.set(write_polls.get() + 1);
            write_polls.get() == 2
        }
        Err(error) => panic!("{error}"),
    });
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert_eq!(write_polls.get(), 2);
    assert_eq!(
        reverie_context::database_status(&db).unwrap()["revision"],
        1
    );
    assert_eq!(engine.paths("", 4).unwrap(), ["alias.md", "field.md"]);
    assert!(
        engine
            .lookup(&query)
            .unwrap_err()
            .to_string()
            .contains("changed since indexing")
    );

    let skipped = engine.index(false).unwrap();
    assert_eq!(skipped["revision"], 2);
    assert_eq!(skipped["skipped"], 1);
    assert_eq!(skipped["removed"], 1);
    assert_eq!(engine.paths("", 4).unwrap(), ["field.md"]);
    assert_eq!(
        observer
            .query_row("SELECT count(*) FROM chunks", [], |row| row
                .get::<_, u32>(0))
            .unwrap(),
        0
    );
    assert_eq!(engine.index(false).unwrap()["revision"], 2);
    let skipped_message = engine.lookup(&query).unwrap_err().to_string();

    let restored = b"# Field notes\n\n## Spring\nReopened stone trough.\n";
    let mut at_cap = vec![b' '; CAP];
    at_cap[..restored.len()].copy_from_slice(restored);
    save(&at_cap);
    assert!(
        engine
            .lookup(&query)
            .unwrap_err()
            .to_string()
            .contains("changed since indexing")
    );
    assert_eq!(engine.index(false).unwrap()["indexed"], 1);
    drop(engine);
    let engine = ContextEngine::from_database(&db).unwrap();
    let current = engine.lookup(&query).unwrap();
    assert_eq!(current["revision"], 3);
    assert_eq!(current["symbols"][0]["start_line"], 3);
    assert_ne!(current["content_hash"], prior["content_hash"]);
    assert!(
        skipped_message.contains("exceeds the 1 MiB indexing limit"),
        "{skipped_message}"
    );
}
