use reverie_context::search;
use rusqlite::Connection;

#[test]
fn literal_matches_body_symbol_and_path_with_sqlite_ascii_case_rules() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE files(path TEXT);
         CREATE TABLE chunks(file_rowid INTEGER, symbol TEXT, kind TEXT, start_line INTEGER, end_line INTEGER, body TEXT);
         INSERT INTO files VALUES ('a'), ('b'), ('收条%_42');
         INSERT INTO chunks VALUES
            (1,'other','MODULE',1,1,'收条%_42 蓝色Seal Ä'),
            (2,'收条%_42','MODULE',1,1,'收条xx42'),
            (3,'other','MODULE',1,1,'');",
    )
    .unwrap();
    let hits = search::literal(&db, "收条%_42", 10).unwrap();
    assert_eq!(
        hits.iter()
            .map(|h| h.file_path.as_str())
            .collect::<Vec<_>>(),
        ["b", "a", "收条%_42"]
    );
    assert_eq!(hits[0].score, 3.0);
    assert_eq!(
        search::literal(&db, "蓝色sEAL", 1).unwrap()[0].file_path,
        "a"
    );
    assert_eq!(search::literal(&db, "蓝色seal", 1).unwrap().len(), 1);
    assert!(search::literal(&db, "ä", 10).unwrap().is_empty());
    assert!(search::literal(&db, "收条%_43", 10).unwrap().is_empty());
}

#[test]
fn spaced_han_keywords_find_unspaced_text_and_rank_more_distinct_matches_first() {
    use reverie_context::ContextEngine;
    use std::fs;

    let workspace = tempfile::tempdir().unwrap();
    let project = workspace.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("a-distractor.txt"),
        "\u{6d77}\u{68e0}\u{6e29}\u{5ba4}\u{53c2}\u{89c2}\u{767b}\u{8bb0}.\n",
    )
    .unwrap();
    fs::write(
        project.join("z-target.txt"),
        "\u{6d77}\u{68e0}\u{6e29}\u{5ba4}\u{6536}\u{8d27}\u{624b}\u{518c}.\n\u{96e8}\u{6c34}\u{8d26}\u{672c}\u{8bb0}\u{5f55}\u{56de}\u{6267}.\n",
    ).unwrap();
    let mut engine =
        ContextEngine::open(&project, &workspace.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();

    let label =
        "\u{6d77}\u{68e0} \u{6e29}\u{5ba4} \u{6536}\u{8d27} \u{96e8}\u{6c34}\u{8d26}\u{672c}";
    let hits = engine.query(label, 10, 12000).unwrap();
    assert_eq!(
        hits.first().map(|hit| hit.file_path.as_str()),
        Some("z-target.txt")
    );
    assert!(hits[0].content.contains("\u{96e8}\u{6c34}\u{8d26}\u{672c}"));
    let repeated = engine
        .query(&format!("{label} \u{6d77}\u{68e0}"), 10, 12000)
        .unwrap();
    assert_eq!(repeated.first().map(|hit| hit.score), Some(hits[0].score));
    let task = engine
        .lookup(&serde_json::json!({"query_type":"task","query":label}))
        .unwrap();
    assert_eq!(task["evidence"][0]["file_path"], "z-target.txt");

    let continuous = label.replace(' ', "");
    let hits = engine.query(&continuous, 10, 12000).unwrap();
    assert_eq!(
        hits.first().map(|hit| hit.file_path.as_str()),
        Some("z-target.txt")
    );
    assert!(!hits.iter().any(|hit| hit.file_path == "a-distractor.txt"));
    fs::write(project.join("exact.txt"), &continuous).unwrap();
    engine.index(false).unwrap();
    let exact = engine.query(&continuous, 10, 12000).unwrap();
    assert_eq!(
        exact
            .iter()
            .map(|hit| hit.file_path.as_str())
            .collect::<Vec<_>>(),
        ["exact.txt"]
    );
}

#[test]
fn repeated_file_hits_keep_exact_budget_and_reject_same_length_edits() {
    use reverie_context::ContextEngine;
    use std::fs;

    let workspace = tempfile::tempdir().unwrap();
    let project = workspace.path().join("project");
    fs::create_dir_all(&project).unwrap();
    let file = project.join("checkpoint.rs");
    let original = (0..36)
        .map(|i| {
            format!(
                "/// Checkpoint reload at step {i}.\r\npub fn checkpoint_contract_{i:02}() -> &'static str {{\r\n    \"original 🚦\"\r\n}}\r\n\r\n"
            )
        })
        .collect::<String>();
    fs::write(&file, &original).unwrap();
    let mut engine =
        ContextEngine::open(&project, &workspace.path().join("context.sqlite3")).unwrap();
    let revision = engine.index(false).unwrap()["revision"].as_i64().unwrap();
    let before = engine.query("checkpoint_contract", 16, 12000).unwrap();
    assert!(before.len() >= 8, "{:?}", before);
    assert!(before.iter().all(|hit| {
        hit.file_path == "checkpoint.rs" && hit.revision == revision && hit.sources == ["lexical"]
    }));

    let limited = engine.query("checkpoint_contract", 16, 70).unwrap();
    assert!(!limited.is_empty());
    assert!(limited.len() < before.len());
    assert!(
        limited
            .iter()
            .map(|hit| hit.content.chars().count() / 4)
            .sum::<usize>()
            <= 70
    );
    let lines = original.lines().collect::<Vec<_>>();
    for hit in &limited {
        assert_eq!(
            hit.content,
            lines[(hit.start_line - 1) as usize..hit.end_line as usize].join("\n")
        );
    }

    // Use the same ContextEngine to prove query-local cached material cannot
    // substitute for a new digest after an ordinary, same-length local edit.
    let edited = original.replacen("original", "modified", 1);
    assert_eq!(edited.len(), original.len());
    fs::write(&file, edited).unwrap();
    let error = engine.query("checkpoint_contract", 16, 12000).unwrap_err();
    assert!(
        error.to_string().contains("changed since indexing"),
        "{error}"
    );
    assert_eq!(engine.status().unwrap()["revision"], revision);

    fs::write(&file, &original).unwrap();
    let after = engine.query("checkpoint_contract", 16, 12000).unwrap();
    assert_eq!(
        serde_json::to_vec(&before).unwrap(),
        serde_json::to_vec(&after).unwrap()
    );
}
