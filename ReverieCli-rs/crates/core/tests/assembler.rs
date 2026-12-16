use reverie_core::memory::{AssemblyInput, MemoryOs};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

#[test]
fn complete_assembly_budgets_all_sections_and_tracks_only_actual_included_evidence() {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/assembler-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let memory = MemoryOs::open(&root.join("data"), &project).unwrap();
    memory.manage(&json!({"action":"remember","content":"Use native persistent journal.","memory_type":"instruction"}),"s1",&||false).unwrap();
    let body = "fn persist() {\n}\n";
    fs::write(project.join("journal.rs"), body).unwrap();
    let digest = Sha256::digest(body.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let code = json!({"source":"code_index","file_path":"journal.rs","start_line":1,"end_line":2,
        "content":"fn persist() {\n}","content_hash":digest,"revision":3});
    let recent = json!({"role":"user","content":"Finish the pending journal change."});
    for budget in [0, 1, 80, 300, 1200, 6000] {
        let package = memory
            .assemble(
                AssemblyInput {
                    query: "journal",
                    session_id: "s1",
                    code_evidence: std::slice::from_ref(&code),
                    recent_messages: std::slice::from_ref(&recent),
                    max_tokens: budget,
                },
                &|s| s.chars().count() / 4,
                &|| false,
            )
            .unwrap();
        assert_eq!(package.token_estimate, package.content.chars().count() / 4);
        assert!(package.token_estimate <= budget);
        for record in &package.records {
            assert!(package.content.contains(&record.id));
        }
        for record in &package.code_evidence {
            assert!(package.content.contains(&format!(
                "sha256:{}",
                record["content_hash"].as_str().unwrap()
            )));
            assert!(
                package
                    .content
                    .contains(record["content"].as_str().unwrap()),
                "Model source must contain the contiguous original body, not escaped JSON"
            );
            assert!(
                package
                    .content
                    .contains(record["content_hash"].as_str().unwrap())
            );
        }
        if budget == 6000 {
            assert!(package.content.contains("Use native persistent journal."));
            assert_eq!(package.code_evidence, vec![code.clone()]);
            assert!(
                package
                    .content
                    .contains("Finish the pending journal change.")
            );
            assert!(package.content.contains("retrieved data"));
        }
        if budget == 0 {
            assert!(package.content.is_empty());
        }
    }
}

#[test]
fn trusted_execution_root_selects_code_identity_without_rebinding_project_memory() {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/assembler-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    let execution = root.join("linked-worktree");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&execution).unwrap();
    fs::write(project.join("logic.rs"), "fn original() {}\n").unwrap();
    let body = "fn changed_in_worktree() {}\n";
    fs::write(execution.join("logic.rs"), body).unwrap();
    let digest = Sha256::digest(body.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let evidence = json!({"file_path":"logic.rs","start_line":1,"end_line":1,
        "content":"fn changed_in_worktree() {}","content_hash":digest,"revision":2});
    let memory = MemoryOs::open(&root.join("data"), &project).unwrap();
    memory
        .manage(
            &json!({"action":"remember","content":"Project durable decision."}),
            "s1",
            &|| false,
        )
        .unwrap();
    let package = memory
        .assemble_at(
            AssemblyInput {
                query: "project",
                session_id: "s1",
                code_evidence: std::slice::from_ref(&evidence),
                recent_messages: &[],
                max_tokens: 6000,
            },
            &execution,
            &|s| s.chars().count() / 4,
            &|| false,
        )
        .unwrap();
    assert_eq!(package.code_evidence, vec![evidence]);
    assert!(
        package
            .records
            .iter()
            .all(|record| record.metadata["workspace_id"] == memory.store.workspace_id)
    );
}

#[test]
fn recent_tool_history_does_not_reinject_superseded_or_deleted_memory_evidence() {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/assembler-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let memory = MemoryOs::open(&root.join("data"), &project).unwrap();
    let saved = memory.manage(&json!({"action":"remember","content":"The journal_marker is COPPER.","memory_type":"instruction"}),"s1",&||false).unwrap();
    let old = saved["memory"]["id"].as_str().unwrap();
    let current = memory
        .manage(
            &json!({"action":"correct","memory_id":old,"content":"The journal_marker is SILVER."}),
            "s1",
            &|| false,
        )
        .unwrap();
    let recent = [
        json!({"role":"tool","name":"memory_manager","content":json!({"success":true,"data":saved,"output":"The journal_marker is COPPER."}).to_string()}),
        json!({"role":"tool","name":"codebase-retrieval","content":json!({"success":true,"data":{"memories":[saved["memory"]]},"output":"The journal_marker is COPPER."}).to_string()}),
        json!({"role":"tool","name":"file_ops","content":"Listed the independent working directory."}),
    ];
    let assemble = || {
        memory
            .assemble(
                AssemblyInput {
                    query: "journal_marker",
                    session_id: "s1",
                    code_evidence: &[],
                    recent_messages: &recent,
                    max_tokens: 6000,
                },
                &|s| s.chars().count() / 4,
                &|| false,
            )
            .unwrap()
    };
    let package = assemble();
    assert!(package.content.contains("SILVER"));
    assert!(!package.content.contains("COPPER"));
    assert!(
        package
            .content
            .contains("Listed the independent working directory.")
    );
    assert!(recent[0]["content"].as_str().unwrap().contains("COPPER"));
    memory
        .manage(
            &json!({"action":"delete","memory_id":current["memory"]["id"]}),
            "s1",
            &|| false,
        )
        .unwrap();
    let package = assemble();
    assert!(!package.content.contains("COPPER") && !package.content.contains("SILVER"));
    assert!(package.records.is_empty());
}
