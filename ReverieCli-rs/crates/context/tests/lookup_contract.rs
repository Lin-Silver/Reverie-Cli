use reverie_context::{ContextEngine, database_status};
use rusqlite::Connection;
use serde_json::json;
use std::{cell::Cell, fs};

fn indexed() -> (tempfile::TempDir, ContextEngine) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("src");
    fs::create_dir(&root).unwrap();
    for name in ["alpha", "beta"] {
        fs::write(
            root.join(format!("{name}.py")),
            "def marker():\n    return 1\n",
        )
        .unwrap();
    }
    let mut engine = ContextEngine::open(&root, &dir.path().join("index.db")).unwrap();
    engine.index(false).unwrap();
    (dir, engine)
}

#[test]
fn lookup_honors_mid_query_stop_without_history_even_on_empty_or_structural_results() {
    let (_dir, engine) = indexed();
    for (kind, query) in [
        ("task", "marker"),
        ("explore", "absent"),
        ("file", "alpha.py"),
        ("outline", "beta.py"),
        ("symbol", "alpha.marker"),
        ("search", "marker"),
        ("dependencies", "beta.marker"),
    ] {
        let request = json!({"query_type":kind,"query":query,"include_history":false});
        let first = Cell::new(true);
        let err = engine
            .lookup_with_cancel(&request, &|| !first.replace(false))
            .unwrap_err();
        assert!(err.to_string().contains("cancelled"), "{kind}: {err}");
        assert_eq!(engine.lookup(&request).unwrap()["revision"], 1);
    }
}

#[test]
fn future_analysis_cannot_be_advertised_or_silently_downgraded() {
    let (dir, mut engine) = indexed();
    let path = dir.path().join("index.db");
    let db = Connection::open(&path).unwrap();
    let current = engine.status().unwrap()["analysis_version"]
        .as_i64()
        .unwrap();
    db.execute("UPDATE state SET analysis_version=?1", [current + 1])
        .unwrap();
    assert_eq!(engine.status().unwrap()["structure_ready"], false);
    assert_eq!(database_status(&path).unwrap()["structure_ready"], false);
    assert!(
        engine
            .lookup(&json!({"query_type":"outline","query":"alpha.py"}))
            .is_err()
    );
    fs::write(dir.path().join("src/gamma.py"), "def extra(): pass\n").unwrap();
    assert!(engine.index(false).is_err());
    assert_eq!(engine.status().unwrap()["revision"], 1);
    assert_eq!(engine.status().unwrap()["analysis_version"], current + 1);
}

#[test]
fn stale_structure_requires_refresh_but_does_not_hide_verified_basic_text() {
    let (dir, mut engine) = indexed();
    let path = dir.path().join("index.db");
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE state SET analysis_version=1", [])
        .unwrap();
    let req = json!({"query_type":"symbol","query":"alpha.marker"});
    assert!(engine.lookup(&req).is_err());
    assert!(!engine.query("marker", 2, 12000).unwrap().is_empty());
    assert_eq!(database_status(&path).unwrap()["structure_ready"], false);
    assert_eq!(engine.index(false).unwrap()["indexed"], 2);
    assert_eq!(engine.lookup(&req).unwrap()["revision"], 2);
    assert_eq!(engine.index(false).unwrap()["indexed"], 0);
}

#[test]
fn same_qualified_parent_in_different_languages_stays_in_the_selected_file() {
    let (dir, mut engine) = indexed();
    fs::write(
        dir.path().join("src/alpha.py"),
        "class Shared:\n    def only_py(self): pass\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/alpha.js"),
        "class Shared { only_js() {} }\n",
    )
    .unwrap();
    engine.index(false).unwrap();
    let found = engine
        .lookup(&json!({"query_type":"symbol","query":"alpha.Shared.only_py"}))
        .unwrap();
    assert_eq!(found["parent"]["file_path"], "alpha.py");
    assert_eq!(
        found["parent"]["content_hash"],
        found["symbol"]["content_hash"]
    );
}

#[test]
fn zero_budget_never_returns_a_short_physical_row() {
    let (dir, mut engine) = indexed();
    fs::write(dir.path().join("src/t.txt"), "短\n").unwrap();
    engine.index(false).unwrap();
    assert!(engine.query("短", 10, 0).unwrap().is_empty());
    let out = engine
        .lookup(&json!({"query_type":"file","query":"t.txt","max_tokens":0}))
        .unwrap();
    assert_eq!(out["evidence"], json!([]));
}
