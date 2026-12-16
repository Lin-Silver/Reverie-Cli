use super::*;

fn child_request(parent: &Run, task: &str) -> crate::subagents::ChildRequest {
    let reference = crate::models::capture(&parent.config)["model_ref"].clone();
    crate::subagents::ChildRequest {
        owner: crate::subagents::SubagentOwner::new(
            &parent.root,
            &parent.data,
            None,
            &parent.session,
            &parent.id,
        )
        .unwrap(),
        spec: crate::subagents::SubagentSpec::from_value(
            &json!({"id":"worker","mode":"reverie","model_ref":reference}),
            "worker",
        )
        .unwrap(),
        run_id: format!("worker-{task}"),
        task_id: task.to_owned(),
        configuration: parent.config.clone(),
        assignment: serde_json::from_value(json!({
            "subagent_id":"worker","task":"Inspect original bytes 中文😀\r\n  ",
            "worker_role":"validator"
        }))
        .unwrap(),
        prompt: "Native isolated child 中文😀\r\n  ".into(),
        selected_context: json!({}),
        definition_source: json!({"kind":"configuration"}),
        policy: crate::subagents::ChildPolicy {
            execution_root: parent.execution_root.clone(),
            read_only: true,
            read_scope: vec![parent.execution_root.clone()],
            write_scope: vec![],
            desktop_allowed: false,
            delegation_allowed: false,
        },
    }
}

#[test]
fn native_child_preparation_preserves_selected_parent_on_reopen() {
    let (_project, _app, host) = fixture();
    let parent = host
        .begin_prompt(&json!({"prompt":"Parent original \r\n中文😀  ","noIndex":true}))
        .unwrap();
    let before = lock(&parent.run.store)
        .unwrap()
        .context_snapshot(&parent.run.session)
        .unwrap();
    let request = child_request(&parent.run, "navigation-child-parent");
    let child = host
        .prepare_native_child(&request, None, &parent.control.cancel)
        .unwrap();
    assert_ne!(child.session, parent.run.session);
    let mut reader = lock(&child.store).unwrap().reopen_existing().unwrap();
    let page = reader.page(&child.session, None, 60).unwrap();
    assert_eq!(page.metadata["native_subagent"]["task_id"], request.task_id);
    assert_eq!(
        page.metadata["native_subagent"]["owner"]["parent_session"],
        parent.run.session
    );
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.messages[0]["content"], request.prompt);
    assert_eq!(
        reader.list().unwrap()["current_session_id"],
        parent.run.session,
        "Creating an internal worker must not select its conversation"
    );
    let after = reader.context_snapshot(&parent.run.session).unwrap();
    assert_eq!(after.source, before.source);
    assert_eq!(after.records, before.records);
    assert_eq!(after.metadata, before.metadata);
    assert_eq!(lock(&host.active).unwrap().len(), 1);
}

#[test]
fn native_child_preparation_preserves_independent_user_selection_and_raw_history() {
    let (_project, _app, host) = fixture();
    let parent = host
        .begin_prompt(&json!({"prompt":"Running parent \r\n中文😀  ","noIndex":true}))
        .unwrap();
    let mut user = lock(&parent.run.store).unwrap().reopen_existing().unwrap();
    let other = user
        .create(Some("Selected by user 中文😀"), Map::new())
        .unwrap();
    user.append(
        &other.id,
        "independent-user-raw",
        &[json!({"role":"user","content":"\u{feff}Original other\r\n中文😀  \r\n"})],
    )
    .unwrap();
    assert_eq!(user.selected().unwrap().as_deref(), Some(other.id.as_str()));
    let before = user.context_snapshot(&other.id).unwrap();
    let request = child_request(&parent.run, "navigation-child-other");
    let child = host
        .prepare_native_child(&request, None, &parent.control.cancel)
        .unwrap();
    assert_ne!(child.session, parent.run.session);
    assert_ne!(child.session, other.id);
    assert_eq!(
        user.selected().unwrap().as_deref(),
        Some(other.id.as_str()),
        "Neither the worker nor restoring its parent may replace a later user selection"
    );
    let after = user.context_snapshot(&other.id).unwrap();
    assert_eq!(after.source, before.source);
    assert_eq!(after.records, before.records);
    assert_eq!(after.metadata, before.metadata);
    user.select(&parent.run.session).unwrap();
    let second = child_request(&parent.run, "navigation-child-after-selection");
    host.prepare_native_child(&second, None, &parent.control.cancel)
        .unwrap();
    assert_eq!(
        user.reopen_existing().unwrap().list().unwrap()["current_session_id"],
        parent.run.session
    );
    assert_eq!(lock(&host.active).unwrap().len(), 1);
}
