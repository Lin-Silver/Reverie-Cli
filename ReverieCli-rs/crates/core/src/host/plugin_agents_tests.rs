use super::*;
use sha2::{Digest, Sha256};

async fn install_agent(project: &std::path::Path, app: &std::path::Path) -> (Value, String) {
    install_agent_source(
        project,
        app,
        "color: PRIVATE_AGENT_CONFIGURATION\n",
        "Complete agent instruction 中文😀\r\nEND  \n",
    )
    .await
}

async fn install_agent_source(
    project: &std::path::Path,
    app: &std::path::Path,
    fields: &str,
    body: &str,
) -> (Value, String) {
    let source = project.join("native-agent-source");
    std::fs::create_dir_all(source.join("agents")).unwrap();
    std::fs::write(
        source.join("plugin.json"),
        r#"{"name":"host-native-agent","version":"1.0.0","license":"MIT"}"#,
    )
    .unwrap();
    std::fs::write(
        source.join("LICENSE"),
        "MIT first-party native adapter test\n",
    )
    .unwrap();
    std::fs::write(
        source.join("agents/reviewer.md"),
        format!("---\nname: reviewer\ntools: Read\nmodel: inherit\n{fields}---\n{body}"),
    )
    .unwrap();
    let plugins = crate::plugins::PluginStore::new(app).unwrap();
    let prepared = plugins
        .prepare(
            app,
            serde_json::from_value(json!({"source":{"kind":"directory","location":source}}))
                .unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    plugins.activate(serde_json::from_value(json!({"plugin_id":prepared["plugin_id"],"candidate_sha256":prepared["candidate"]["sha256"],"approved_sha256":prepared["candidate"]["sha256"]})).unwrap()).unwrap();
    plugins.control("setPluginTrust", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"trusted":true,"candidate_sha256":prepared["candidate"]["sha256"],"approval_profile_sha256":prepared["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
    plugins
        .control(
            "setPluginEnabled",
            serde_json::from_value(
                json!({"pluginId":prepared["plugin_id"],"enabled":true,"projectRoot":project}),
            )
            .unwrap(),
        )
        .unwrap();
    let leases = plugins.leases(project, &|| false).unwrap();
    let definition = crate::plugins::components::agent_definitions(&leases, "reverie")
        .unwrap()
        .remove(0);
    let digest = Sha256::digest(definition.qualified_name.as_bytes());
    let id = format!(
        "plugin-{}",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    (prepared, id)
}

#[tokio::test]
async fn ordinary_subagent_catalog_lists_trusted_plugin_for_unopened_project_without_allocation() {
    let (project, app, host) = fixture();
    let other = tempfile::tempdir().unwrap();
    let storage = app.path().join(".reverie/projects");
    let project_directories = || {
        std::fs::read_dir(&storage)
            .unwrap()
            .filter(|item| item.as_ref().unwrap().file_type().unwrap().is_dir())
            .count()
    };
    let (_, id) = install_agent(other.path(), app.path()).await;
    let before = project_directories();
    let (kind, value) = host
        .subagent_query("getSubagents", &json!({"projectRoot":other.path()}))
        .unwrap();
    assert_eq!(kind, "subagents");
    assert_eq!(value["subagents"]["agents"].as_array().unwrap().len(), 1);
    assert_eq!(value["subagents"]["agents"][0]["id"], id);
    assert_eq!(project_directories(), before);
    assert_eq!(
        lock(&host.kernel).unwrap().project_root,
        crate::config::canonical_project(project.path()).unwrap()
    );
    let (_, active) = host.subagent_query("getSubagents", &json!({})).unwrap();
    assert_eq!(active["subagents"]["agents"], json!([]));
}

#[tokio::test]
async fn native_plugin_agent_roster_uses_real_project_lease_and_canonical_host_model() {
    let (project, app, host) = fixture();
    let (_, id) = install_agent(project.path(), app.path()).await;
    let (kind, value) = host
        .subagent_query("getSubagents", &json!({"projectRoot":project.path()}))
        .unwrap();
    assert_eq!(kind, "subagents");
    let agents = value["subagents"]["agents"].as_array().unwrap();
    assert_eq!(
        agents.len(),
        1,
        "A trusted project-enabled plugin agent must enter the actual Host roster"
    );
    assert_eq!(agents[0]["id"], id);
    assert_eq!(agents[0]["model_ref"]["model"], "fixture-model");
    assert_eq!(agents[0]["model_ref"]["profile_id"], "fixture-profile");
    assert!(!value.to_string().contains("PRIVATE_AGENT_CONFIGURATION"));
    let PendingRun { run, control } = host
        .begin_prompt(
            &json!({"prompt":"Use the real captured native plugin agent", "noIndex":true}),
        )
        .unwrap();
    *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
    let listed = host
        .subagent_tool(&run, &control, &json!({"action":"list"}))
        .await
        .unwrap();
    assert!(
        listed.data["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["id"] == id)
    );
    control.cancel.cancel();
    host.cancel_all();
}

#[tokio::test]
async fn native_plugin_agent_retains_its_arc_and_checks_read_predicates_and_revocation_per_call() {
    let (project, app, host) = fixture();
    let (prepared, id) = install_agent(project.path(), app.path()).await;
    std::fs::write(project.path().join("evidence.txt"), "原始证据😀\r\nEND  ").unwrap();
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Parent private canary", "noIndex":true}))
        .unwrap();
    *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
    host.subagent_tool(&run, &control, &json!({"action":"list"}))
        .await
        .unwrap();
    let captured = run.plugin_agents.get().unwrap().get(&id).unwrap();
    assert!(Arc::ptr_eq(
        &captured.plan.definition.owner,
        &run.plugins[0]
    ));
    let parent = crate::subagents::ParentContext {
        owner: crate::subagents::SubagentOwner::new(
            &run.root,
            &run.data,
            None,
            &run.session,
            &run.id,
        )
        .unwrap(),
        execution_root: run.execution_root.clone(),
        configuration: run.config.clone(),
        cancel: control.cancel.child_token(),
        is_subagent: false,
        read_only: false,
        read_scope: vec![run.execution_root.clone()],
        write_scope: vec![run.execution_root.clone()],
    };
    let assignment: crate::subagents::Assignment = serde_json::from_value(json!({"subagent_id":id,"task":"Exact child assignment 中文😀\r\n", "worker_role":"context_expert", "read_scope":["evidence.txt"],"write_scope":["must-not-write.txt"]})).unwrap();
    let policy = crate::subagents::ChildPolicy::derive(&parent, &assignment).unwrap();
    assert!(
        !policy.read_only,
        "The captured component policy must be the refusal source"
    );
    let request = crate::subagents::ChildRequest {
        owner: parent.owner,
        spec: captured.definition.spec.clone(),
        run_id: format!("{id}-native-proof"),
        task_id: "native-plugin-agent-prepare-only".into(),
        configuration: run.config.clone(),
        prompt: assignment.task.clone(),
        assignment,
        selected_context: json!({}),
        policy,
        definition_source: captured.definition.source.clone(),
    };
    assert!(
        host.prepare_native_child(&request, None, &control.cancel)
            .is_err(),
        "JSON provenance never supplies the missing native Arc"
    );
    let child = host
        .prepare_native_child(&request, Some(captured.clone()), &control.cancel)
        .unwrap();
    assert_ne!(child.session, run.session);
    assert!(
        child
            .rules
            .contains("Complete agent instruction 中文😀\r\nEND  \n")
    );
    assert!(!child.rules.contains("PRIVATE_AGENT_CONFIGURATION"));
    assert!(!child.rules.contains("Parent private canary"));
    let read = ToolCall {
        id: "native-read".into(),
        name: "file_ops".into(),
        arguments: String::new(),
    };
    let read_args = json!({"operation":"read","path":"evidence.txt"});
    assert!(host.tool_policy(&child, &read, &read_args).is_ok());
    let write = ToolCall {
        id: "native-blocked-write".into(),
        name: "create_file".into(),
        arguments: String::new(),
    };
    let write_args = json!({"path":"must-not-write.txt","content":"blocked"});
    assert!(
        host.tool_policy(&child, &write, &write_args)
            .err()
            .unwrap()
            .to_string()
            .contains("tool ceiling")
    );
    let mut catalog = tool_catalog_for("reverie");
    host.restrict_plugin_catalog(&child, &control.cancel, &mut catalog)
        .unwrap();
    assert_eq!(
        catalog
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["file_ops"]
    );
    let mut pending = VecDeque::new();
    assert!(
        host.start_tool(
            &child,
            &control,
            &write,
            &write_args,
            None,
            &mut pending,
            &|_| {}
        )
        .await
        .is_err()
    );
    assert!(pending.is_empty());
    assert!(!project.path().join("must-not-write.txt").exists());
    assert!(lock(&control.approvals).unwrap().is_empty());
    crate::plugins::PluginStore::new(app.path()).unwrap().control("setPluginEnabled", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"enabled":false,"projectRoot":project.path()})).unwrap()).unwrap();
    assert!(
        host.verify_plugin_call(&child, &read, &read_args, &|| false)
            .is_err()
    );
    assert!(
        host.restrict_plugin_catalog(&child, &control.cancel, &mut catalog)
            .is_err()
    );
    control.cancel.cancel();
    host.cancel_all();
}

#[tokio::test]
async fn native_plugin_agent_public_log_projects_private_configuration_without_rewriting_native_source()
 {
    let (project, app, host) = fixture();
    let (_, id) = install_agent(project.path(), app.path()).await;
    let PendingRun { run, control } = host
        .begin_prompt(&json!({"prompt":"Read real native agent provenance", "noIndex":true}))
        .unwrap();
    *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
    host.subagent_tool(&run, &control, &json!({"action":"list"}))
        .await
        .unwrap();
    let captured = run.plugin_agents.get().unwrap().get(&id).unwrap();
    let original = captured.definition.source.clone();
    assert_eq!(
        original["configuration"]["color"],
        "PRIVATE_AGENT_CONFIGURATION"
    );
    let projected = plugin_agents::public_log(
        json!({"definition_source":original,"assignment":"raw 😀\r\n", "policy":{"read_only":false}}),
    );
    assert!(
        projected["definition_source"]
            .get("configuration")
            .is_none()
    );
    assert!(
        !projected
            .to_string()
            .contains("PRIVATE_AGENT_CONFIGURATION")
    );
    assert_eq!(projected["definition_source"]["body"], original["body"]);
    assert_eq!(
        projected["definition_source"]["identity"],
        original["identity"]
    );
    assert_eq!(projected["assignment"], "raw 😀\r\n");
    assert_eq!(captured.definition.source, original);
    control.cancel.cancel();
    host.cancel_all();
}

#[tokio::test]
async fn native_plugin_agent_controls_reject_fixed_id_collision_before_configuration_commit() {
    let (project, app, host) = fixture();
    let (_, id) = install_agent(project.path(), app.path()).await;
    let PendingRun { run, control } = host.begin_prompt(&json!({"prompt":"Keep captured definitions across configuration changes", "noIndex":true})).unwrap();
    *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
    host.subagent_tool(&run, &control, &json!({"action":"list"}))
        .await
        .unwrap();
    let captured = run.plugin_agents.get().unwrap().get(&id).unwrap();
    let before = std::fs::read(&run.monitor_configuration).unwrap();
    let reference = models::capture(&run.config)["model_ref"].clone();
    let collision = host
        .subagent_tool(
            &run,
            &control,
            &json!({"action":"create", "subagent_id":id,"model_ref":reference}),
        )
        .await;
    assert!(
        collision.is_err(),
        "The existing fixed plugin identity cannot become a configured definition"
    );
    assert_eq!(
        std::fs::read(&run.monitor_configuration).unwrap(),
        before,
        "Rejected plugin identity collision must not be persisted before roster validation"
    );
    let changed = host
        .subagent_tool(
            &run,
            &control,
            &json!({"action":"set_model", "subagent_id":id,"model_ref":reference}),
        )
        .await;
    assert!(changed.is_err());
    assert_eq!(std::fs::read(&run.monitor_configuration).unwrap(), before);
    let live = host
        .subagent_tool(&run, &control, &json!({"action":"list"}))
        .await
        .unwrap();
    assert!(
        live.data["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["id"] == id)
    );
    let (_, current) = host
        .subagent_query("getSubagents", &json!({"projectRoot":project.path()}))
        .unwrap();
    assert!(
        current["subagents"]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|agent| agent["id"] == id)
    );
    assert!(Arc::ptr_eq(
        &captured,
        &run.plugin_agents.get().unwrap().get(&id).unwrap()
    ));
    control.cancel.cancel();
    host.cancel_all();
}

#[tokio::test]
async fn native_plugin_agent_unresolved_host_fields_and_dynamic_source_are_not_executable() {
    for (fields, body) in [
        (
            "skills: [requires-real-host-skill]\n",
            "Keep the original complete body.\r\n",
        ),
        (
            "",
            "Do not expand ${CLAUDE_PROJECT_DIR} without the shared Host.\n",
        ),
        ("", "Do not execute !`echo unresolved-host-command`.\n"),
    ] {
        let (project, app, host) = fixture();
        let (_, id) = install_agent_source(project.path(), app.path(), fields, body).await;
        let PendingRun { run, control } = host.begin_prompt(&json!({"prompt":"Only resolved native definitions are executable", "noIndex":true})).unwrap();
        *lock(&run.language_sink).unwrap() = Some(Arc::new(|_| {}));
        let result = host
            .subagent_tool(&run, &control, &json!({"action":"list"}))
            .await;
        assert!(
            result.is_err(),
            "An unresolved requires_host definition must not enter the actual executable roster: {id}"
        );
        assert!(
            run.subagents.get().is_none(),
            "Refusal precedes native manager and child preparation"
        );
        assert!(run.plugin_agents.get().is_none());
        control.cancel.cancel();
        host.cancel_all();
    }
}
