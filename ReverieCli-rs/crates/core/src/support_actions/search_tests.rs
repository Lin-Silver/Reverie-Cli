use super::*;

#[test]
fn search_covers_old_messages_and_paginates_after_owner_filtering_without_writes() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
    let page = store.create(Some("完整历史😀"), Map::new()).unwrap();
    let messages: Vec<_> = (0..325)
        .map(|i| json!({"role":"user","content":format!("needle {i} 中文😀") }))
        .collect();
    store.append(&page.id, "seed", &messages).unwrap();
    let foreign = store.create(Some("Foreign"), Map::new()).unwrap();
    store
        .append(
            &foreign.id,
            "foreign",
            &[json!({"role":"user","content":"needle foreign"})],
        )
        .unwrap();
    store
        .db
        .execute(
            "UPDATE conversations SET metadata=?,updated_at='9999' WHERE id=?",
            params![json!({"workspace_id":"different"}).to_string(), foreign.id],
        )
        .unwrap();
    let before = store.db.total_changes();
    let selected = store.selected().unwrap();
    let results = store.search_sessions(" needle ", 200, 200).unwrap();
    assert_eq!(results.len(), 125);
    assert!(results.iter().all(|result| result["session_id"] == page.id));
    assert_eq!(results[0]["message_index"], 124);
    assert_eq!(results[124]["message_index"], 0);
    assert_eq!(results[124]["text"], "needle 0 中文😀");
    assert_eq!(results[124]["preview"], results[124]["text"]);
    assert_eq!(store.search_sessions("needle 0", 50, 0).unwrap().len(), 1);
    assert_eq!(store.db.total_changes(), before);
    assert_eq!(store.selected().unwrap(), selected);
    assert!(store.search_sessions("   ", 50, 0).unwrap().is_empty());
    assert_eq!(store.search_sessions("needle", 0, -1).unwrap().len(), 1);
    assert!(store.search_sessions("needle", 50, 325).unwrap().is_empty());
    drop(store);
    let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
    assert_eq!(
        store.search_sessions("needle 0", 50, 0).unwrap()[0]["message_index"],
        0
    );
    store.delete(&page.id).unwrap();
    assert!(store.search_sessions("needle", 50, 0).unwrap().is_empty());
}

#[test]
fn search_preserves_db_scoped_legacy_rows_but_rejects_conflicting_project_and_assistant_owners() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
    for (name, metadata) in [
        ("legacy", json!({})),
        ("aio", json!({"assistant_id":"aio"})),
        (
            "path",
            json!({"workspace_path":directory.path().join("other")}),
        ),
    ] {
        let page = store.create(Some(name), Map::new()).unwrap();
        store
            .append(&page.id, name, &[json!({"role":"user","content":"needle"})])
            .unwrap();
        store
            .db
            .execute(
                "UPDATE conversations SET metadata=? WHERE id=?",
                params![metadata.to_string(), page.id],
            )
            .unwrap();
    }
    let results = store.search_sessions("needle", 50, 0).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["session_name"], "legacy");
    assert_eq!(results[0]["owner_provenance"], "database_scope");
    let assistant_root = directory.path().join("aio");
    let mut aio = SessionStore::open_assistant(&assistant_root).unwrap();
    for (name, metadata) in [
        ("aio", json!({"assistant_id":"aio"})),
        ("old", json!({})),
        ("foreign", json!({"assistant_id":"other"})),
    ] {
        let page = aio.create(Some(name), Map::new()).unwrap();
        aio.append(&page.id, name, &[json!({"role":"user","content":"needle"})])
            .unwrap();
        aio.db
            .execute(
                "UPDATE conversations SET metadata=? WHERE id=?",
                params![metadata.to_string(), page.id],
            )
            .unwrap();
    }
    let results = aio.search_sessions("needle", 50, 0).unwrap();
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|result| result["session_name"] != "foreign")
    );
}

#[test]
fn search_short_literals_quotes_and_unicode_previews_keep_the_wire_contract() {
    let directory = tempfile::tempdir().unwrap();
    let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
    let page = store.create(None, Map::new()).unwrap();
    let content = format!("needle %_ 中文 {}", "😀".repeat(310));
    store
        .append(
            &page.id,
            "seed",
            &[
                json!({"role":"user","content":content}),
                json!({"role":"user","content":"unrelated"}),
            ],
        )
        .unwrap();
    for query in ["%", "_", "中文", "needle"] {
        let results = store.search_sessions(query, 50, 0).unwrap();
        assert_eq!(results.len(), 1, "{query}");
        assert_eq!(results[0]["text"].as_str().unwrap().chars().count(), 300);
    }
    assert!(
        store
            .search_sessions("\" OR needle", 50, 0)
            .unwrap()
            .is_empty()
    );
}
