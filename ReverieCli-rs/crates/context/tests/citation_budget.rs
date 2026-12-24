use reverie_context::{ContextEngine, bounded_output, render_model_context, scan::hash_bytes};
use serde_json::{Value, json};
use std::fs;

const NEEDLE: &str = "三角形蓝票";
const SOURCE: &str = "经手人备忘：三角形蓝票，退票时必须附原回执。🛟";

fn fixture(edits: &[(usize, &str)]) -> (tempfile::TempDir, ContextEngine, String) {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let mut lines = (1..=300)
        .map(|i| format!("{i:03}: {}", "x".repeat(37)))
        .collect::<Vec<_>>();
    lines[0] = "# 演示仓库".into();
    lines[200] = SOURCE.into();
    for &(row, text) in edits {
        lines[row - 1] = text.into();
    }
    let original = format!("{}\r\n", lines.join("\r\n"));
    fs::write(project.join("dense.md"), &original).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("index.sqlite3")).unwrap();
    engine.index(false).unwrap();
    (root, engine, original)
}

fn request(kind: &str, query: &str, budget: usize) -> Value {
    json!({"query_type":kind, "query":query, "include_history":false,
        "include_memory":false, "max_symbols":1, "max_files":1, "max_tokens":budget})
}

#[test]
fn increasing_the_raw_budget_must_not_erase_the_only_complete_citation() {
    let (root, engine, original) = fixture(&[]);
    drop(engine);
    let engine = ContextEngine::from_database(&root.path().join("index.sqlite3")).unwrap();
    for kind in ["task", "explore"] {
        let full = engine.lookup(&request(kind, NEEDLE, 12000)).unwrap();
        let ordinary = &full["evidence"][0];
        let raw = ordinary["content"].as_str().unwrap().chars().count() / 4;
        let wire = render_model_context(&full, 12000).unwrap();
        let cost = wire.content[..wire.fragments[0].context_end_byte]
            .chars()
            .count()
            / 4;
        assert!(raw > 512 && cost > raw);
        for budget in [512, raw - 1, raw, raw + 1, cost - 1, cost, cost + 1, 12000] {
            let details = engine.lookup(&request(kind, NEEDLE, budget)).unwrap();
            let model = render_model_context(&details, budget).unwrap();
            let legacy = bounded_output(details.clone(), budget).unwrap();
            assert_eq!(model.fragments.len(), 1, "{kind}: budget {budget}");
            let f = &model.fragments[0];
            assert!(model.estimated_tokens <= budget && legacy.estimated_tokens <= budget);
            assert_eq!(
                &model.content[f.context_start_byte..f.context_end_byte],
                f.rendered_text
            );
            assert_eq!(f.fragment_sha256, hash_bytes(f.rendered_text.as_bytes()));
            assert_eq!(f.content_hash, hash_bytes(original.as_bytes()));
            assert_eq!(f.revision, 1);
            if budget < cost {
                assert_eq!((f.start_line, f.end_line), (201, 201));
                assert_eq!(f.rendered_text, SOURCE);
                let selected: Value = serde_json::from_str(&legacy.output).unwrap();
                assert_eq!(selected["evidence"], details["evidence"]);
                assert_eq!(selected["evidence"][0]["content"], SOURCE);
            } else {
                assert_eq!(&details["evidence"][0], ordinary);
                assert_eq!(f.rendered_text, ordinary["content"].as_str().unwrap());
            }
        }
    }
    let changed = original.replace("蓝票", "白票");
    assert_eq!(changed.len(), original.len());
    fs::write(root.path().join("project/dense.md"), changed).unwrap();
    let err = engine.lookup(&request("task", NEEDLE, 769)).unwrap_err();
    assert!(err.to_string().contains("changed since indexing"));
}

#[test]
fn exact_multiline_recovery_keeps_case_and_unrelated_sources_are_not_synthesized() {
    let start = "🌙 离岸记录：SeaSeal";
    let end = "航运回执确已存档。";
    let (_root, engine, _) = fixture(&[(200, start), (201, end)]);
    let query = "seaseal\n航运回执";
    let full = engine.lookup(&request("task", query, 12000)).unwrap();
    let raw = full["evidence"][0]["content"]
        .as_str()
        .unwrap()
        .chars()
        .count()
        / 4;
    let answer = engine.lookup(&request("task", query, raw)).unwrap();
    let model = render_model_context(&answer, raw).unwrap();
    assert_eq!(model.fragments.len(), 1);
    assert_eq!(model.fragments[0].rendered_text, format!("{start}\n{end}"));
    assert_eq!(
        (model.fragments[0].start_line, model.fragments[0].end_line),
        (200, 201)
    );
    let mut hidden = request("task", query, raw);
    hidden["include_source"] = json!(false);
    assert!(
        engine.lookup(&hidden).unwrap()["evidence"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn duplicate_matches_and_active_sources_keep_their_original_windows() {
    let (_root, engine, _) = fixture(&[(220, "另一张三角形蓝票，不能擅自取第一张。")]);
    let full = engine.lookup(&request("task", NEEDLE, 12000)).unwrap();
    let raw = full["evidence"][0]["content"]
        .as_str()
        .unwrap()
        .chars()
        .count()
        / 4;
    let details = engine.lookup(&request("task", NEEDLE, raw)).unwrap();
    assert_eq!(details["evidence"][0], full["evidence"][0]);
    assert!(
        render_model_context(&details, raw)
            .unwrap()
            .fragments
            .is_empty()
    );

    let (_root, engine, _) = fixture(&[]);
    let mut active = request("task", NEEDLE, 12000);
    active["active_files"] = json!(["dense.md"]);
    let full = engine.lookup(&active).unwrap();
    assert!(full["evidence"][0]["sources"].as_array().unwrap().len() > 1);
    active["max_tokens"] = json!(
        full["evidence"][0]["content"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            / 4
    );
    let answer = engine.lookup(&active).unwrap();
    assert_eq!(answer["evidence"], full["evidence"]);
}

#[test]
fn a_second_selected_hit_keeps_both_original_records_and_order() {
    let (root, mut engine, _) = fixture(&[]);
    fs::write(
        root.path().join("project/z-other.md"),
        "# 另册\n简短三角形蓝票。\n",
    )
    .unwrap();
    engine.index(false).unwrap();
    // One long window and the distinct short file fit; another overlapping
    // 72-line window from dense.md does not.
    let ordinary = engine.query(NEEDLE, 1, 12000).unwrap();
    let raw =
        ordinary[0].content.chars().count() / 4 + "# 另册\n简短三角形蓝票。".chars().count() / 4;
    let hits = engine.query(NEEDLE, 200, raw).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].file_path, "dense.md");
    assert_eq!(hits[1].file_path, "z-other.md");
    let mut req = request("task", NEEDLE, raw);
    req["max_symbols"] = json!(2);
    req["max_files"] = json!(2);
    let actual = engine.lookup(&req).unwrap();
    assert_eq!(actual["evidence"], serde_json::to_value(hits).unwrap());
}

#[test]
fn a_matching_line_that_still_overflows_is_not_substituted_or_cut() {
    let (root, mut engine, _) = fixture(&[]);
    let line = format!("{SOURCE}{}", "票".repeat(650));
    let body = format!(
        "# 稀疏清单\n{}{}\n{}",
        "\n".repeat(10),
        line,
        "\n".repeat(30)
    );
    fs::write(root.path().join("project/dense.md"), body).unwrap();
    engine.index(false).unwrap();
    let full = engine.lookup(&request("explore", NEEDLE, 12000)).unwrap();
    let source = &full["evidence"][0];
    assert_ne!(source["start_line"], source["end_line"]);
    let cap = source["content"].as_str().unwrap().chars().count() / 4;
    let current = engine.lookup(&request("explore", NEEDLE, cap)).unwrap();
    assert_eq!(current["evidence"], full["evidence"]);
    let visible = render_model_context(&current, cap).unwrap();
    assert!(visible.fragments.is_empty() && !visible.content.contains(&line));
    assert!(visible.estimated_tokens <= cap);
}

#[test]
fn cancellation_before_citation_selection_does_not_change_future_queries() {
    let (_root, engine, _) = fixture(&[]);
    let req = request("task", NEEDLE, 769);
    let checked = std::cell::Cell::new(false);
    let err = engine
        .lookup_with_cancel(&req, &|| checked.replace(true))
        .unwrap_err();
    assert!(err.to_string().contains("cancelled"));
    let retry = engine.lookup(&req).unwrap();
    assert_eq!(retry["evidence"][0]["content"], SOURCE);
}
