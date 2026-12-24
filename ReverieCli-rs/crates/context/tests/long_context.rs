use reverie_context::scan::hash_bytes;
use reverie_context::{ContextEngine, bounded_output, render_model_context};
use serde_json::json;
use std::fs;

fn fixture(edits: &[(usize, &str)]) -> (tempfile::TempDir, ContextEngine, String) {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let mut lines = (1..=240)
        .map(|i| format!("值班记录{i:03}：将船舶回执原件转存纸本文档。"))
        .collect::<Vec<_>>();
    lines[0] = "# 夜航交接手册".into();
    for (row, text) in edits {
        lines[row - 1] = text.to_string();
    }
    let original = format!("{}\r\n", lines.join("\r\n"));
    fs::write(project.join("manual.md"), &original).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("index.sqlite3")).unwrap();
    engine.index(false).unwrap();
    (root, engine, original)
}

#[test]
fn a_long_section_keeps_the_actual_match_and_exact_source_identity() {
    let (root, engine, original) = fixture(&[
        (9, "请在入口核验章旁登记。🌙"),
        (72, "请在分界石号签旁登记。🌙"),
        (73, "请在借出品物签旁登记。🌙"),
        (179, "请在已回收路条旁登记。🌙"),
        (239, "请在收尾经办人旁登记。🌙"),
    ]);
    let source: Vec<_> = original.lines().collect();
    let digest = hash_bytes(original.as_bytes());
    for (line, term) in [
        (9, "入口核验章"),
        (72, "分界石号签"),
        (73, "借出品物签"),
        (179, "已回收路条"),
        (239, "收尾经办人"),
    ] {
        let hits = engine.query(term, 1, 12000).unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit.file_path, "manual.md");
        assert_eq!(hit.sources, ["lexical"]);
        assert_eq!((hit.revision, &hit.content_hash), (1, &digest));
        assert!((hit.start_line..=hit.end_line).contains(&line), "{term}");
        assert_eq!(hit.end_line - hit.start_line + 1, 72);
        if line <= 72 {
            assert_eq!((hit.start_line, hit.end_line), (1, 72));
        }
        assert_eq!(
            hit.content,
            source[(hit.start_line - 1) as usize..hit.end_line as usize].join("\n")
        );
        assert!(hit.content.contains(term));
    }

    let path = root.path().join("project/manual.md");
    let changed = original.replace("收尾经办人", "变更经办人");
    assert_eq!(changed.len(), original.len());
    fs::write(path, changed).unwrap();
    let error = engine.query("收尾经办人", 1, 12000).unwrap_err();
    assert!(error.to_string().contains("changed since indexing"));
}

#[test]
fn a_one_symbol_task_keeps_distributed_han_keywords_within_its_section() {
    let (_root, engine, original) = fixture(&[
        (90, "## 工具准备"),
        (163, "长夜档案收条"),
        (165, "记录蓝光航标"),
        (170, "## 值班登记"),
    ]);
    let request = json!({"query_type":"task","query":"档案收条 蓝光航标",
        "include_history":false,"max_symbols":1,"max_files":1,"max_tokens":2048});
    let details = engine.lookup(&request).unwrap();
    let rendered = render_model_context(&details, 2048).unwrap();
    assert_eq!(rendered.fragments.len(), 1);
    let fragment = &rendered.fragments[0];
    let (from, to) = (fragment.start_line, fragment.end_line);
    assert!(
        (90..=163).contains(&from) && (165..170).contains(&to),
        "{from}..={to}"
    );
    let expected = original.lines().collect::<Vec<_>>()[from as usize - 1..to as usize].join("\n");
    assert_eq!(fragment.rendered_text, expected);
    assert_eq!(
        &rendered.content[fragment.context_start_byte..fragment.context_end_byte],
        expected
    );
    assert_eq!(fragment.fragment_sha256, hash_bytes(expected.as_bytes()));
    assert_eq!(
        rendered.estimated_tokens,
        rendered.content.chars().count() / 4
    );
    assert!(rendered.estimated_tokens <= 2048);
    let legacy = bounded_output(details, 2048).unwrap();
    assert!(legacy.estimated_tokens <= 2048);
    let parsed: serde_json::Value = serde_json::from_str(&legacy.output).unwrap();
    assert_eq!(parsed["evidence"][0]["content"], fragment.rendered_text);
}

#[test]
fn a_real_blank_line_closing_the_range_is_not_a_missing_line() {
    let (_root, engine, original) = fixture(&[(8, "第一标记🏷️ 碧空访客证"), (72, "")]);
    for request in [
        json!({"query_type":"file","query":"manual.md#夜航交接手册"}),
        json!({"query_type":"task","query":"碧空访客证","max_symbols":1,"include_history":false}),
    ] {
        let details = engine.lookup(&request).unwrap();
        let text = original.lines().take(72).collect::<Vec<_>>().join("\n");
        assert!(text.ends_with('\n'));
        assert_eq!(details["evidence"][0]["content"], text);
        let rendered = render_model_context(&details, 2048).unwrap();
        assert_eq!(rendered.fragments.len(), 1);
        let frag = &rendered.fragments[0];
        assert_eq!((frag.start_line, frag.end_line), (1, 72));
        assert_eq!(frag.rendered_text, text);
        let exact = rendered.content[..frag.context_end_byte].chars().count() / 4;
        assert!(
            render_model_context(&details, exact - 1)
                .unwrap()
                .fragments
                .is_empty()
        );
        assert_eq!(
            render_model_context(&details, exact)
                .unwrap()
                .fragments
                .len(),
            1
        );
        assert!(
            render_model_context(&details, 0)
                .unwrap()
                .content
                .is_empty()
        );

        let mut bad = details;
        bad["evidence"][0]["content"] = json!(text.trim_end_matches('\n'));
        assert!(render_model_context(&bad, 2048).is_err());
        bad["evidence"][0]["content"] = json!(format!("{text}\n"));
        bad["evidence"][0]["end_line"] = json!(73);
        assert!(render_model_context(&bad, 2048).is_err());
    }
}

#[test]
fn exact_multiline_match_at_an_overlap_beats_scattered_initial_terms() {
    let (_root, engine, original) = fixture(&[
        (12, "记录压力"),
        (17, "检测密封"),
        (131, "检查记录压力"),
        (132, "检测密封后归档"),
    ]);
    let input = "记录压力\n检测密封";
    let hits = engine.query(input, 1, 12000).unwrap();
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert!(hit.content.contains(input));
    assert!(hit.start_line <= 131 && hit.end_line >= 132);
    let expected = original.lines().collect::<Vec<_>>()
        [hit.start_line as usize - 1..hit.end_line as usize]
        .join("\n");
    assert_eq!(hit.content, expected);
}

#[test]
fn a_long_function_preserves_the_definition_for_symbol_lookups() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let body = format!(
        "fn stage_report() {{\n{}    let _note = \"资料CoilProbe章节\";\n}}\n",
        "    // field note\n".repeat(196)
    );
    fs::write(project.join("report.rs"), body).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("index.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let first = engine.query("stage_report", 1, 12000).unwrap();
    assert_eq!((first[0].start_line, first[0].end_line), (1, 72));
    let exact = engine.query("coilprobe", 1, 12000).unwrap();
    assert!(exact[0].content.contains("资料CoilProbe章节"));
    assert!(exact[0].start_line <= 198 && exact[0].end_line >= 198);
}

#[test]
fn task_and_explore_do_not_count_an_unaffordable_window_as_covered() {
    let (_root, engine, _) = fixture(&[(203, "请在回执封印台登记。")]);
    for kind in ["task", "explore"] {
        for budget in [0, 2, 16, 96, 256, 512, 1024] {
            let request = json!({"query_type":kind,"query":"回执封印台",
                "include_history":false,"max_symbols":1,"max_files":1,"max_tokens":budget});
            let details = engine.lookup(&request).unwrap();
            let model = render_model_context(&details, budget).unwrap();
            let bounded = bounded_output(details, budget).unwrap();
            assert_eq!(model.estimated_tokens, model.content.chars().count() / 4);
            assert!(model.estimated_tokens <= budget);
            assert_eq!(bounded.estimated_tokens, bounded.output.chars().count() / 4);
            assert!(bounded.estimated_tokens <= budget);
            if budget == 0 {
                assert!(model.content.is_empty() && bounded.output.is_empty());
            }
            for fragment in &model.fragments {
                assert!(fragment.rendered_text.contains("回执封印台"));
                assert!((fragment.start_line..=fragment.end_line).contains(&203));
            }
            if budget == 1024 {
                assert_eq!(model.fragments.len(), 1);
                assert!(bounded.output.contains("回执封印台"));
            }
        }
    }
}

fn dense_fixture(edits: &[(usize, &str)]) -> (tempfile::TempDir, ContextEngine, String) {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let mut lines = vec!["x".repeat(820); 300];
    lines[0] = "# 舱单".into();
    for (row, text) in edits {
        lines[row - 1] = text.to_string();
    }
    let original = format!("\u{feff}{}\r\n", lines.join("\r\n"));
    fs::write(project.join("dense.md"), &original).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("index.sqlite3")).unwrap();
    engine.index(false).unwrap();
    (root, engine, original)
}

#[test]
fn oversized_windows_can_recover_a_whole_unique_line_but_never_clip_it() {
    let line = "经手人备忘：三角形蓝票，退票时必须附原回执。🛟";
    let query = "三角形蓝票";
    let (root, engine, original) = dense_fixture(&[(201, line)]);
    drop(engine);
    let engine = ContextEngine::from_database(&root.path().join("index.sqlite3")).unwrap();
    let minimum = line.chars().count() / 4;
    for budget in [0, minimum - 1] {
        assert!(engine.query(query, 10, budget).unwrap().is_empty());
    }
    for budget in [minimum, 512, 12000] {
        let hits = engine.query(query, 10, budget).unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!((hit.start_line, hit.end_line), (201, 201));
        assert_eq!(hit.content, line);
        assert_eq!(hit.content_hash, hash_bytes(original.as_bytes()));
        assert_eq!(hit.revision, 1);
        assert_eq!(hit.sources, ["lexical"]);
        assert!(hit.content.chars().count() / 4 <= budget);
    }
    for kind in ["task", "explore"] {
        let details = engine
            .lookup(
                &json!({"query_type":kind,"query":query,"include_history":false,
            "max_files":1,"max_symbols":1,"max_tokens":12000}),
            )
            .unwrap();
        let model = render_model_context(&details, 12000).unwrap();
        assert_eq!(model.fragments.len(), 1);
        let fragment = &model.fragments[0];
        assert_eq!((fragment.start_line, fragment.end_line), (201, 201));
        assert_eq!(
            &model.content[fragment.context_start_byte..fragment.context_end_byte],
            line
        );
        assert_eq!(fragment.fragment_sha256, hash_bytes(line.as_bytes()));
        let legacy = bounded_output(details, 12000).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&legacy.output).unwrap();
        assert_eq!(parsed["evidence"][0]["content"], line);
    }
    let changed = original.replace("蓝票", "白票");
    assert_eq!(changed.len(), original.len());
    fs::write(root.path().join("project/dense.md"), changed).unwrap();
    let err = engine.query(query, 1, 12000).unwrap_err();
    assert!(err.to_string().contains("changed since indexing"));
}

#[test]
fn compact_match_preserves_both_line_boundaries_and_case() {
    let first = "起始🌙：海港BlueSeal";
    let second = "渡口回执原文保留。";
    let (_root, engine, _) = dense_fixture(&[(199, first), (200, second)]);
    let query = "blueseal\n渡口回执";
    let hits = engine.query(query, 10, 12000).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].start_line, hits[0].end_line), (199, 200));
    assert_eq!(hits[0].content, format!("{first}\n{second}"));
}

#[test]
fn compact_match_never_guesses_or_bumps_a_normal_candidate() {
    let needle = "唯一凭据";
    let repeated = "请查唯一凭据。";
    let very_long = format!("{}不可分割章{}", "a".repeat(26000), "b".repeat(26000));
    let (root, mut engine, _) = dense_fixture(&[
        (33, "同一张多重回执原件。"),
        (201, repeated),
        (213, "另一张多重回执原件。"),
        (214, &very_long),
    ]);
    assert!(engine.query("多重回执", 10, 12000).unwrap().is_empty());
    assert!(engine.query("不可分割章", 10, 12000).unwrap().is_empty());
    assert!(
        engine
            .query("唯一凭据 多重回执", 10, 12000)
            .unwrap()
            .is_empty()
    );
    assert!(engine.query("dense.md", 10, 1).unwrap().is_empty());
    assert_eq!(engine.query(needle, 10, 12000).unwrap().len(), 1);
    fs::write(root.path().join("project/z-short.md"), repeated).unwrap();
    engine.index(false).unwrap();
    for limit in [1, 10] {
        let hits = engine.query(needle, limit, 12000).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file_path, "z-short.md");
        assert_eq!(hits[0].content, repeated);
    }
}
