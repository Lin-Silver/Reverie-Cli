use super::*;

#[test]
fn manual_operations_validate_frozen_names_defaults_and_arguments() {
    let compress = Operation::parse(&json!({})).unwrap();
    assert_eq!(compress.action, "compress");
    assert_eq!(compress.keep, 8);
    assert!(compress.needs_model());
    let truncate = Operation::parse(&json!({"action":"truncate_history"})).unwrap();
    assert_eq!(truncate.keep, 20);
    assert!(!truncate.needs_model());
    for args in [
        json!(null),
        json!({"action":12}),
        json!({"action":"delete"}),
        json!({"keep_last_messages":0}),
        json!({"keep_last_messages":-1}),
        json!({"keep_last_messages":1.5}),
        json!({"action":"restore"}),
        json!({"action":"summarize_history","summary":"  "}),
        json!({"focus":true}),
    ] {
        assert!(Operation::parse(&args).is_err(), "{args}");
    }
    assert!(
        Operation::parse(&json!({"action":"restore","checkpoint_id":"checkpoint.json"})).is_ok()
    );
    assert!(
        Operation::parse(
            &json!({"action":"summarize_history","summary":"完整上下文😀","keep_last_messages":1})
        )
        .is_ok()
    );
}

#[test]
fn manual_tool_uses_existing_aliases_and_exposes_one_canonical_definition() {
    for name in ["context_management", "manage_context", "compress_context"] {
        assert!(is_tool(name));
    }
    assert!(!is_tool("rollbackCheckpoint"));
    for mode in ["reverie", "writer", "gamer"] {
        let tools = crate::host::tool_catalog_for(mode);
        assert_eq!(
            tools
                .iter()
                .filter(|tool| tool["function"]["name"] == "context_management")
                .count(),
            1
        );
    }
}

#[test]
fn manual_game_summary_reads_only_bounded_workspace_sources() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("gdd.md"),
        "# 完整游戏😀\nGenre: adventure\nEngine: Reverie\nother",
    )
    .unwrap();
    std::fs::write(
        root.path().join("tasks.json"),
        r#"{"tasks":[{"state":"COMPLETED"},{"state":"IN_PROGRESS"},{"state":"PENDING"}]}"#,
    )
    .unwrap();
    std::fs::write(root.path().join("assets.json"), r#"{"assets":{"sprites":[{"type":"sprite"},{"category":"sprite"}],"audio":[{"type":"audio"}]}}"#).unwrap();
    let summary = game_summary(root.path(), &json!({"gdd_path":"gdd.md","task_list_path":"tasks.json","asset_manifest_path":"assets.json"})).unwrap();
    assert!(summary.contains("完整游戏😀"));
    assert!(summary.contains("Total 3, In Progress 1, Completed 1"));
    assert!(summary.contains("- audio: 1\n- sprite: 2"));
    assert!(game_summary(root.path(), &json!({"gdd_path":"../outside.md"})).is_err());
    std::fs::write(root.path().join("large.md"), vec![b'a'; 1_048_577]).unwrap();
    assert!(game_summary(root.path(), &json!({"gdd_path":"large.md"})).is_err());
}
