use reverie_core::memory::{LearningProposal, MemoryOs, UserConfirmationEvidence};
use serde_json::json;
use std::{fs, path::PathBuf};

fn fixture() -> (PathBuf, PathBuf, MemoryOs) {
    let root = PathBuf::from(
        std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
            .unwrap_or_else(|| ".runtime/evolution-tests".into()),
    )
    .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let data = root.join("data");
    let memory = MemoryOs::open(&data, &project).unwrap();
    (project, data, memory)
}

#[test]
fn feedback_requires_validation_applies_once_and_keeps_original_evidence() {
    let (project, data, memory) = fixture();
    let observed = memory.evolve(&json!({"action":"observe","feedback":"Verify saves before releasing.","target":"workflow_memory"}),"s1",false,&||false).unwrap();
    let proposal: LearningProposal = serde_json::from_value(observed["proposal"].clone()).unwrap();
    assert_eq!(proposal.status, "pending_validation");
    assert!(!proposal.evidence.is_empty());
    assert!(
        memory
            .evolve(
                &json!({"action":"apply","proposal_id":proposal.id}),
                "s1",
                false,
                &|| false
            )
            .is_err()
    );
    assert!(
        memory
            .evolve(
                &json!({"action":"apply","proposal_id":proposal.id,"force":true}),
                "s1",
                false,
                &|| false
            )
            .is_err()
    );
    memory
        .evolve(
            &json!({"action":"evaluate","proposal_id":proposal.id,"score":0.7}),
            "s1",
            false,
            &|| false,
        )
        .unwrap();
    let applied = memory
        .evolve(
            &json!({"action":"apply","proposal_id":proposal.id}),
            "s1",
            false,
            &|| false,
        )
        .unwrap();
    assert_eq!(applied["memory"]["type"], "success_workflow");
    assert_eq!(
        applied["memory"]["source_event_ids"][0],
        proposal.evidence[0]["event_id"]
    );
    let id = applied["memory"]["id"].clone();
    assert_eq!(
        memory
            .evolve(
                &json!({"action":"apply","proposal_id":proposal.id}),
                "s1",
                false,
                &|| false
            )
            .unwrap()["memory"]["id"],
        id
    );
    drop(memory);
    let memory = MemoryOs::open(&data, &project).unwrap();
    let listed = memory
        .evolve(&json!({"action":"list"}), "s2", false, &|| false)
        .unwrap();
    assert_eq!(listed["proposals"][0]["applied_memory_id"], id);
    memory
        .manage(
            &json!({"action":"delete","memory_id":id,"hard":true}),
            "s1",
            &|| false,
        )
        .unwrap();
    assert!(
        memory
            .evolve(
                &json!({"action":"apply","proposal_id":proposal.id}),
                "s1",
                false,
                &|| false
            )
            .is_err()
    );
}

#[test]
fn cancelled_invalid_and_foreign_feedback_cannot_change_durable_state() {
    let (_, _, memory) = fixture();
    assert!(
        memory
            .evolve(
                &json!({"action":"observe","feedback":"Never store this."}),
                "s1",
                false,
                &|| true
            )
            .is_err()
    );
    let listed = memory
        .evolve(&json!({"action":"list"}), "s1", false, &|| false)
        .unwrap();
    assert_eq!(listed["proposals"], json!([]));
    assert!(
        memory
            .evolve(
                &json!({"action":"propose","feedback":"secret","target":"execute_shell"}),
                "s1",
                false,
                &|| false
            )
            .is_err()
    );
    assert_eq!(memory.store.event_status().unwrap()["native_count"], 0);
}

#[test]
fn legacy_proposals_require_owner_and_explicit_digest_bound_backup_import() {
    let (_, data, memory) = fixture();
    let path = data.join("memory/learning_proposals.json");
    let proposal = json!({"id":"learn_original","proposal_type":"workflow_memory","summary":"Preserve the source.",
        "target":"workflow_memory","evidence":[],"status":"pending_validation","evaluation":{},
        "created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z","applied_memory_id":"",
        "metadata":{"workspace_id":memory.store.workspace_id}});
    let original = serde_json::to_vec(&json!({"proposals":[proposal]})).unwrap();
    fs::write(&path, &original).unwrap();
    let plan = memory.feedback_import_dry_run(&|| false).unwrap();
    assert_eq!(plan["can_import"], true);
    assert_eq!(
        memory
            .evolve(&json!({"action":"list"}), "s1", false, &|| false)
            .unwrap()["proposals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let backup = data.join("legacy-feedback-backup.json");
    assert!(
        memory
            .import_feedback_legacy("wrong", &backup, &|| false)
            .is_err()
    );
    assert!(!backup.exists());
    memory
        .import_feedback_legacy(plan["source_sha256"].as_str().unwrap(), &backup, &|| false)
        .unwrap();
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        memory
            .evolve(&json!({"action":"list"}), "s1", false, &|| false)
            .unwrap()["proposals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fs::write(
        &path,
        serde_json::to_vec(&json!({"proposals":[{"id":"unknown","metadata":{}}]})).unwrap(),
    )
    .unwrap();
    assert_eq!(
        memory.feedback_import_dry_run(&|| false).unwrap()["can_import"],
        false
    );
}

#[test]
fn explicit_force_confirmation_is_bound_to_the_complete_reviewed_proposal() {
    let (_, _, memory) = fixture();
    let observed = memory
        .evolve(
            &json!({"action":"observe","feedback":"Verify target before writing."}),
            "s1",
            false,
            &|| false,
        )
        .unwrap();
    let reviewed = observed["proposal"].clone();
    let request = json!({"action":"apply","proposal_id":reviewed["id"],"force":true});
    memory.evolve(&json!({"action":"evaluate","proposal_id":reviewed["id"],"approved":false,"score":0.1,"notes":"changed during question"}),"s2",false,&||false).unwrap();
    assert!(
        memory
            .evolve_confirmed(&request, "s1", &reviewed, &|| false)
            .is_err()
    );
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
    let current = memory
        .evolve(&json!({"action":"list"}), "s1", false, &|| false)
        .unwrap()["proposals"][0]
        .clone();
    assert!(memory.evolve(&request, "s1", true, &|| false).is_err());
    assert!(
        memory
            .evolve_confirmed(&request, "s1", &current, &|| true)
            .is_err()
    );
    let applied = memory
        .evolve_confirmed(&request, "s1", &current, &|| false)
        .unwrap();
    assert_eq!(applied["memory"]["provenance"], "user_confirmed_feedback");
}

#[test]
fn forced_feedback_keeps_typed_user_confirmation_in_the_same_commit() {
    let (project, data, memory) = fixture();
    let observed = memory
        .evolve(
            &json!({"action":"observe","feedback":"Inspect source before applying."}),
            "s1",
            false,
            &|| false,
        )
        .unwrap();
    let expected = observed["proposal"].clone();
    let proof = UserConfirmationEvidence::for_proposal(
        "question-1",
        "run-1",
        "s1",
        "apply_proposal",
        &expected,
    )
    .unwrap();
    let request = json!({"action":"apply","proposal_id":expected["id"],"force":true});
    let applied = memory
        .evolve_confirmed_with_approval(&request, "s1", &expected, &proof, &|| false)
        .unwrap();
    let item = applied["memory"].clone();
    assert_eq!(item["provenance"], "user_confirmed_feedback");
    assert!(
        item["content"]
            .as_str()
            .unwrap()
            .starts_with("User-confirmed learning proposal")
    );
    assert_eq!(
        item["metadata"]["user_confirmation"]["question_id"],
        "question-1"
    );
    assert_eq!(
        item["metadata"]["user_confirmation"]["selected_option_id"],
        "apply_proposal"
    );
    let db = rusqlite::Connection::open_with_flags(
        &memory.store.database_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let event: String = db
        .query_row(
            "SELECT payload FROM memory_events WHERE event_type='user_confirmation'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let event: serde_json::Value = serde_json::from_str(&event).unwrap();
    assert_eq!(event["session_id"], "s1");
    assert_eq!(
        event["payload"]["user_confirmation"],
        serde_json::to_value(&proof).unwrap()
    );
    assert!(
        item["source_event_ids"]
            .as_array()
            .unwrap()
            .contains(&event["id"])
    );
    assert!(
        item["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evidence| evidence["event_id"] == event["id"])
    );
    let proposal: String = db
        .query_row(
            "SELECT payload FROM memory_proposals WHERE id=?1",
            [expected["id"].as_str().unwrap()],
            |row| row.get(0),
        )
        .unwrap();
    let proposal: serde_json::Value = serde_json::from_str(&proposal).unwrap();
    assert_eq!(proposal["status"], "applied");
    assert_eq!(
        proposal["metadata"]["user_confirmation"],
        serde_json::to_value(&proof).unwrap()
    );
    assert_eq!(proposal["applied_memory_id"], item["id"]);
    drop(db);
    drop(memory);
    let second = MemoryOs::open(&data, &project).unwrap();
    assert_eq!(
        second
            .store
            .get(item["id"].as_str().unwrap(), false)
            .unwrap()
            .unwrap()
            .metadata["user_confirmation"],
        serde_json::to_value(&proof).unwrap()
    );
}

#[test]
fn invalid_or_cancelled_feedback_confirmation_cannot_apply_or_commit_proof() {
    let (_, _, memory) = fixture();
    let expected=memory.evolve(&json!({"action":"observe","feedback":"Never apply without the exact reviewed user selection."}),"s1",false,&||false).unwrap()["proposal"].clone();
    assert!(
        UserConfirmationEvidence::for_proposal("", "run-1", "s1", "apply_proposal", &expected)
            .is_err()
    );
    assert!(
        UserConfirmationEvidence::for_proposal("q", "run-1", "s1", "decline", &expected).is_err()
    );
    let valid =
        UserConfirmationEvidence::for_proposal("q", "run-1", "s1", "apply_proposal", &expected)
            .unwrap();
    let request = json!({"action":"apply","proposal_id":expected["id"],"force":true});
    for field in ["session", "digest", "selection"] {
        let mut proof = valid.clone();
        match field {
            "session" => proof.session_id = "foreign".into(),
            "digest" => proof.proposal_sha256 = "0".repeat(64),
            _ => proof.selected_option_id = "decline".into(),
        };
        assert!(
            memory
                .evolve_confirmed_with_approval(&request, "s1", &expected, &proof, &|| false)
                .is_err()
        );
    }
    assert!(
        memory
            .evolve_confirmed_with_approval(&request, "s1", &expected, &valid, &|| true)
            .is_err()
    );
    let calls = std::cell::Cell::new(0);
    assert!(
        memory
            .evolve_confirmed_with_approval(&request, "s1", &expected, &valid, &|| {
                calls.set(calls.get() + 1);
                calls.get() >= 4
            })
            .is_err()
    );
    assert!(
        calls.get() >= 4,
        "Exercise cancellation after the transaction operation, before commit"
    );
    assert!(
        memory
            .store
            .load_items(&Default::default(), &|| false)
            .unwrap()
            .is_empty()
    );
    assert!(
        !memory
            .store
            .events_tail(20, &|| false)
            .unwrap()
            .iter()
            .any(|event| event.event_type == "user_confirmation")
    );
    assert_eq!(
        memory
            .evolve(&json!({"action":"list"}), "s1", false, &|| false)
            .unwrap()["proposals"][0]["status"],
        "pending_validation"
    );
}
