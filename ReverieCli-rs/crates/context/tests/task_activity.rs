use reverie_context::ContextEngine;
use serde_json::json;
use std::fs;

#[test]
fn explicit_activity_hints_seed_source_evidence_without_a_lexical_match() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let active = "def render():\n    return '活动原文😀'\n";
    let changed = "# Changed notes\nExplicit source evidence.\n";
    fs::write(project.join("z_active.py"), active).unwrap();
    fs::write(project.join("a_changed.md"), changed).unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    let request = json!({"query_type":"task","query":"absent-term-749031","active_files":["z_active.py"],"changed_files":["a_changed.md"],"include_history":false});
    let result = engine.lookup(&request).unwrap();
    let evidence = result["evidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 2, "{result:#}");
    assert_eq!(evidence[0]["file_path"], "z_active.py");
    assert_eq!(evidence[0]["content"], active.trim_end());
    assert_eq!(evidence[0]["sources"], json!(["active_file_hint"]));
    assert_eq!(evidence[1]["file_path"], "a_changed.md");
    assert_eq!(evidence[1]["content"], changed.trim_end());
    assert_eq!(evidence[1]["sources"], json!(["changed_file_hint"]));
    for item in evidence {
        assert_eq!(item["start_line"], 1);
        assert_eq!(item["end_line"], 2);
        assert_eq!(item["revision"], result["revision"]);
        assert_eq!(item["content_hash"].as_str().unwrap().len(), 64);
    }
    let mut one = request.clone();
    one["max_files"] = json!(1);
    assert_eq!(
        engine.lookup(&one).unwrap()["evidence"][0]["file_path"],
        "z_active.py"
    );
    let mut no_source = request.clone();
    no_source["include_source"] = json!(false);
    let metadata = engine.lookup(&no_source).unwrap();
    assert!(metadata["evidence"].as_array().unwrap().is_empty());
    assert_eq!(metadata["files"].as_array().unwrap().len(), 2);
    assert_eq!(metadata["estimated_tokens"], 0);
    #[cfg(windows)]
    {
        let mut spelling = request.clone();
        spelling["active_files"] = json!(["Z_ACTIVE.PY", project.join("z_active.py")]);
        spelling["changed_files"] = json!(["./z_active.py"]);
        let normalized = engine.lookup(&spelling).unwrap();
        assert_eq!(
            normalized["evidence"].as_array().unwrap().len(),
            1,
            "{normalized:#}"
        );
        assert_eq!(normalized["evidence"][0]["file_path"], "z_active.py");
        assert_eq!(normalized["activity"]["requested_files"], 1);
        assert!(
            normalized["activity"]["diagnostics"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    drop(engine);
    let restarted = ContextEngine::from_database(&database).unwrap();
    assert_eq!(
        restarted.lookup(&request).unwrap()["evidence"],
        result["evidence"]
    );
    fs::write(project.join("z_active.py"), "def changed():\n    pass\n").unwrap();
    assert!(
        restarted.lookup(&request).is_err(),
        "Hint evidence must reject a changed source digest"
    );
}

#[test]
fn task_activity_validates_hints_and_keeps_unindexed_paths_explicit() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("known.txt"), "已索引原文\n").unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    for value in [
        json!("known.txt"),
        json!([false]),
        json!(["../outside.txt"]),
    ] {
        assert!(engine.lookup(&json!({"query_type":"task","query":"absent-term-749031","active_files":value,"include_history":false})).is_err(), "{value}");
    }
    let missing = engine.lookup(&json!({"query_type":"task","query":"absent-term-749031","changed_files":["not-indexed.txt"],"include_history":false})).unwrap();
    assert!(missing["evidence"].as_array().unwrap().is_empty());
    assert_eq!(
        missing["activity"]["diagnostics"][0]["file_path"],
        "not-indexed.txt"
    );
    assert_eq!(
        missing["activity"]["diagnostics"][0]["status"],
        "not_indexed"
    );
}

#[test]
fn task_activity_deduplicates_identity_bounds_source_and_obeys_zero_budget() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = (0..160)
        .map(|line| format!("原始😀 longline {line}\n"))
        .collect::<String>();
    fs::write(project.join("long.txt"), &body).unwrap();
    fs::write(project.join("tiny.txt"), "x\n").unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let request = json!({"query_type":"task","query":"absent-term-749031","active_files":["long.txt","long.txt"],"changed_files":["long.txt"],"include_history":false});
    let result = engine.lookup(&request).unwrap();
    assert_eq!(result["evidence"].as_array().unwrap().len(), 1);
    assert_eq!(
        result["evidence"][0]["sources"],
        json!(["active_file_hint", "changed_file_hint"])
    );
    assert_eq!(result["evidence"][0]["start_line"], 1);
    assert_eq!(result["evidence"][0]["end_line"], 72);
    assert_eq!(
        result["evidence"][0]["content"],
        body.lines().take(72).collect::<Vec<_>>().join("\n")
    );
    let mut matched = request.clone();
    matched["query"] = json!("longline");
    let matched = engine.lookup(&matched).unwrap();
    let evidence = matched["evidence"].as_array().unwrap();
    let identities = evidence
        .iter()
        .map(|item| {
            serde_json::to_string(&json!([
                item["file_path"],
                item["start_line"],
                item["end_line"],
                item["content_hash"],
                item["revision"]
            ]))
            .unwrap()
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(identities.len(), evidence.len());
    assert!(evidence.iter().all(|item| {
        item["sources"]
            .as_array()
            .unwrap()
            .contains(&json!("active_file_hint"))
    }));
    let zero = engine.lookup(&json!({"query_type":"task","query":"absent-term-749031","active_files":["tiny.txt"],"max_tokens":0,"include_history":false})).unwrap();
    assert!(zero["evidence"].as_array().unwrap().is_empty(), "{zero:#}");
    assert_eq!(zero["estimated_tokens"], 0);
    for budget in [0, 1, 32, 128, 1200] {
        let bounded = reverie_context::bounded_output(result.clone(), budget).unwrap();
        assert!(bounded.output.chars().count() / 4 <= budget);
        let model = reverie_context::render_model_context(&result, budget).unwrap();
        assert!(model.content.chars().count() / 4 <= budget);
        for fragment in model.fragments {
            assert_eq!(fragment.rendered_text, result["evidence"][0]["content"]);
        }
    }
    fs::remove_file(project.join("long.txt")).unwrap();
    assert!(engine.lookup(&request).is_err());
    engine.index(false).unwrap();
    let deleted = engine.lookup(&request).unwrap();
    assert!(deleted["evidence"].as_array().unwrap().is_empty());
    assert_eq!(
        deleted["activity"]["diagnostics"][0]["status"],
        "not_indexed"
    );
}

#[test]
fn activity_and_search_evidence_never_mix_revisions_during_rebuild() {
    use std::sync::{
        Arc, Barrier,
        atomic::{AtomicBool, Ordering},
    };
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("match.txt"), "query_marker matching source\n").unwrap();
    fs::write(project.join("active.txt"), "明确活动来源😀\n").unwrap();
    let database = root.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&project, &database).unwrap();
    engine.index(false).unwrap();
    let keeper = rusqlite::Connection::open(&database).unwrap();
    keeper.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    keeper
        .query_row("SELECT revision FROM state", [], |row| row.get::<_, i64>(0))
        .unwrap();
    let started = Arc::new(Barrier::new(2));
    let completed = Arc::new(AtomicBool::new(false));
    let worker_start = started.clone();
    let worker_done = completed.clone();
    let writer = std::thread::spawn(move || {
        let mut writer = ContextEngine::open(&project, &database).unwrap();
        worker_start.wait();
        for _ in 0..64 {
            writer.index(true).unwrap();
        }
        worker_done.store(true, Ordering::Release);
    });
    started.wait();
    let request = json!({"query_type":"task","query":"query_marker","active_files":["active.txt"],"include_history":false});
    let mut accepted = 0;
    let mut retried = 0;
    for _ in 0..2048 {
        match engine.lookup(&request) {
            Ok(result) => {
                accepted += 1;
                let evidence = result["evidence"].as_array().unwrap();
                assert_eq!(evidence.len(), 2);
                assert!(
                    evidence
                        .iter()
                        .all(|item| item["revision"] == result["revision"]),
                    "{result:#}"
                );
                assert_eq!(evidence[0]["content"], "明确活动来源😀");
                assert_eq!(evidence[1]["content"], "query_marker matching source");
            }
            Err(error) => {
                assert!(
                    error
                        .to_string()
                        .contains("index changed while selecting task evidence"),
                    "{error}"
                );
                retried += 1;
            }
        }
        if completed.load(Ordering::Acquire) && accepted >= 100 {
            break;
        }
    }
    writer.join().unwrap();
    assert!(accepted >= 100);
    assert!(engine.status().unwrap()["revision"].as_i64().unwrap() >= 65);
    println!("Task snapshot accepted={accepted} explicit_retry={retried}");
}
