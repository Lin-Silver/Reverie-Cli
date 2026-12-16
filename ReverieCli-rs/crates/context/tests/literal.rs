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
