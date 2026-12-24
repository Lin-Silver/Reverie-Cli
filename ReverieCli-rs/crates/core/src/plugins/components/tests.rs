use super::*;
use reverie_protocol::{
    ActivatePluginRequest, PluginControlRequest, PluginSourceKind, PluginSourceRequest,
    PreparePluginRequest,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

fn directory() -> tempfile::TempDir {
    let root = std::env::var_os("REVERIE_PLUGIN_COMPONENT_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_dir()
                .unwrap()
                .join(".runtime/plugin-component-tests")
        });
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}
fn control(value: Value) -> PluginControlRequest {
    serde_json::from_value(value).unwrap()
}
struct Fixture {
    app: tempfile::TempDir,
    source: tempfile::TempDir,
    store: super::super::PluginStore,
    candidate: Value,
}
impl Fixture {
    async fn new(command: &str, agent: &str, hooks: Value) -> Self {
        let app = directory();
        let source = directory();
        for folder in ["commands", "agents", "hooks", "scripts"] {
            fs::create_dir_all(source.path().join(folder)).unwrap();
        }
        fs::write(
            source.path().join("plugin.json"),
            r#"{"name":"same-plugin","version":"1.0.0","license":"MIT"}"#,
        )
        .unwrap();
        fs::write(source.path().join("LICENSE"), "MIT test fixture\n").unwrap();
        fs::write(source.path().join("commands/review.md"), command).unwrap();
        fs::write(source.path().join("agents/reviewer.md"), agent).unwrap();
        fs::write(
            source.path().join("hooks/hooks.json"),
            serde_json::to_vec(&hooks).unwrap(),
        )
        .unwrap();
        fs::write(
            source.path().join("scripts/never-run.js"),
            "throw new Error('Parsing must not execute this script');",
        )
        .unwrap();
        let store = super::super::PluginStore::new(app.path()).unwrap();
        let candidate = prepare(&store, app.path(), source.path(), None).await;
        assert!(store.leases(app.path(), &|| false).unwrap().is_empty());
        store
            .activate(ActivatePluginRequest {
                plugin_id: candidate["plugin_id"].as_str().unwrap().into(),
                candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
                approved_sha256: Some(candidate["candidate"]["sha256"].as_str().unwrap().into()),
                approved_profile_sha256: None,
                expected_revision: None,
            })
            .unwrap();
        assert!(store.leases(app.path(), &|| false).unwrap().is_empty());
        store.control("setPluginTrust", control(json!({"pluginId":candidate["plugin_id"],"trusted":true,"candidate_sha256":candidate["candidate"]["sha256"],"approval_profile_sha256":candidate["candidate"]["approval_profile_sha256"]}))).unwrap();
        store
            .control(
                "setPluginEnabled",
                control(json!({"pluginId":candidate["plugin_id"],"enabled":true})),
            )
            .unwrap();
        Self {
            app,
            source,
            store,
            candidate,
        }
    }
    fn leases(&self) -> Vec<Arc<PluginLease>> {
        self.store.leases(self.app.path(), &|| false).unwrap()
    }
    fn hooks(&self, enabled: bool) {
        self.store.control("setPluginHooks", control(json!({"pluginId":self.candidate["plugin_id"],"hooks_enabled":enabled,"approval_profile_sha256":self.candidate["candidate"]["approval_profile_sha256"]}))).unwrap();
    }
}
async fn prepare(
    store: &super::super::PluginStore,
    app: &Path,
    source: &Path,
    id: Option<&str>,
) -> Value {
    store
        .prepare(
            app,
            PreparePluginRequest {
                source: PluginSourceRequest {
                    kind: PluginSourceKind::Directory,
                    location: Some(source.to_string_lossy().into()),
                    revision: None,
                    subdirectory: None,
                    entry_id: None,
                    sha256: None,
                    signing_key: None,
                    require_signature: None,
                },
                plugin_id: id.map(str::to_owned),
                operation_id: None,
                expected_revision: None,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap()
}
fn scope() -> ComponentScope {
    ComponentScope {
        mode: "reverie".into(),
        available_tools: BTreeSet::from(["read_file".into(), "command_exec".into()]),
        aliases: BTreeMap::from([
            ("Read".into(), "read_file".into()),
            ("Bash".into(), "command_exec".into()),
        ]),
        hook_events: BTreeSet::from([
            "UserPromptSubmit".into(),
            "PreToolUse".into(),
            "PostToolUse".into(),
            "PostToolUseFailure".into(),
            "Stop".into(),
        ]),
    }
}
fn command() -> &'static str {
    "---\nname: review\ndescription: Review a file\nallowed-tools: Read, Bash(git log *)\nmodel: inherit\n---\nReview $0; all=$ARGUMENTS; root=${CLAUDE_PLUGIN_ROOT}\n"
}
fn agent() -> &'static str {
    "---\nname: reviewer\ndescription: Review in a child\ntools: Read, Bash(git status *)\ndisallowedTools: Bash(git push *)\nmodel: configured-hint\n---\nReview only.\n"
}
fn hooks() -> Value {
    json!({"hooks":{"PreToolUse":[{"matcher":"Read|Write","hooks":[{"type":"command","command":"node \"${CLAUDE_PLUGIN_ROOT}/scripts/never-run.js\"","timeout":1.5,"env":{"PRIVATE":"fixture-secret"}}]}],"Stop":[{"hooks":[{"type":"prompt","prompt":"Check $ARGUMENTS","model":"configured-hint"}]}],"SessionStart":[{"matcher":"startup","hooks":[{"type":"command","command":"echo start"}]}]}})
}

#[tokio::test]
async fn catalog_is_deterministic_source_scoped_idempotent_and_preserves_core() {
    let first = Fixture::new(command(), agent(), hooks()).await;
    let second = Fixture::new(command(), agent(), hooks()).await;
    let mut owners = first.leases();
    owners.extend(second.leases());
    owners.push(owners[0].clone());
    let core = json!({"id":"help","command":"/help","available":true});
    let mut catalog =
        json!({"mode":"reverie","sections":["Core"],"items":[core],"legacy_topics":{"total":55}});
    augment_commands(&mut catalog, &owners).unwrap();
    assert_eq!(catalog["items"].as_array().unwrap().len(), 3);
    assert_eq!(catalog["sections"], json!(["Core", "Plugins"]));
    let once = catalog.clone();
    owners.reverse();
    augment_commands(&mut catalog, &owners).unwrap();
    assert_eq!(catalog, once);
    assert_eq!(catalog["items"][0], core);
    assert_eq!(catalog["legacy_topics"]["total"], 55);
    let definitions = command_definitions(&owners, "reverie").unwrap();
    assert_ne!(definitions[0].qualified_name, definitions[1].qualified_name);
    assert!(
        resolve_command(&owners, "/review", "file", &scope())
            .unwrap()
            .is_none()
    );
    let slash = format!("/{}", definitions[0].qualified_name);
    let mut collision =
        json!({"mode":"reverie","items":[{"id":"core","command":slash,"available":true}]});
    augment_commands(&mut collision, &owners).unwrap();
    assert_eq!(collision["items"][0]["available"], true);
    let plugin = collision["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["command"] == slash && item["source"] == "plugin-markdown")
        .unwrap();
    assert_eq!(plugin["available"], false);
    let mut invalid = json!({"mode":"reverie","sections":[1],"items":[core]});
    let before = invalid.clone();
    assert!(augment_commands(&mut invalid, &owners).is_err());
    assert_eq!(invalid, before);
}

#[tokio::test]
async fn named_command_arguments_follow_declared_order_and_are_substituted_once() {
    for declaration in ["system branch", "[system, branch]"] {
        let body = format!(
            "---\nname: review\narguments: {declaration}\nallowed-tools: Read\n---\n$system|$branch|$0|$systematic|\\$system\n"
        );
        let fixture = Fixture::new(&body, agent(), hooks()).await;
        let owners = fixture.leases();
        let definitions = command_definitions(&owners, "reverie").unwrap();
        assert!(
            definitions[0].supported(),
            "{:?}",
            definitions[0].diagnostics
        );
        let raw = "'中文 project' '$system $0'";
        let plan = resolve_command(
            &owners,
            &format!("/{}", definitions[0].qualified_name),
            raw,
            &scope(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            plan.prompt,
            "中文 project|$system $0|中文 project|$systematic|$system\n"
        );
        assert_eq!(plan.raw_arguments, raw);
        assert_eq!(plan.tools.tools, BTreeSet::from(["read_file".into()]));
        assert!(Arc::ptr_eq(&plan.definition.owner, &owners[0]));
        assert_eq!(
            plan.definition.identity.content_sha256,
            package::digest(body.as_bytes())
        );
        assert!(!fixture.source.path().join("executed").exists());
    }
}

#[tokio::test]
async fn invalid_named_command_declarations_are_preserved_and_refused() {
    for declaration in [
        "[system, system]",
        "[ARGUMENTS]",
        "[9system]",
        "[system, 3]",
        "{system: 1}",
    ] {
        let body = format!("---\nname: review\narguments: {declaration}\n---\n$system\n");
        let fixture = Fixture::new(&body, agent(), hooks()).await;
        let owners = fixture.leases();
        let definitions = command_definitions(&owners, "reverie").unwrap();
        assert!(!definitions[0].supported());
        assert!(
            definitions[0]
                .diagnostics
                .iter()
                .any(|item| item.code == "unsupported_arguments")
        );
        assert!(
            resolve_command(
                &owners,
                &format!("/{}", definitions[0].qualified_name),
                "task",
                &scope()
            )
            .is_err()
        );
        assert_eq!(owners[0].text("commands/review.md").unwrap(), body);
    }
}

#[tokio::test]
async fn complete_prompt_and_agent_configuration_hold_the_approved_owner_and_narrow_tools() {
    let tail = "完整正文🙂".repeat(22000) + "\nEND-OF-FULL-COMPONENT";
    let body = format!("{}\n{tail}", command());
    let fixture = Fixture::new(&body, agent(), hooks()).await;
    let owners = fixture.leases();
    let definitions = command_definitions(&owners, "reverie").unwrap();
    let slash = format!("/{}", definitions[0].qualified_name);
    let mut writer = scope();
    writer.mode = "writer".into();
    writer.available_tools.remove("command_exec");
    writer.aliases.remove("Bash");
    let plan = resolve_command(&owners, &slash, "'a file' '$ARGUMENTS'", &writer)
        .unwrap()
        .unwrap();
    assert!(
        plan.prompt
            .contains("Review a file; all='a file' '$ARGUMENTS'")
    );
    assert!(plan.prompt.ends_with("END-OF-FULL-COMPONENT"));
    assert_eq!(plan.tools.tools, BTreeSet::from(["read_file".into()]));
    assert!(Arc::ptr_eq(&plan.definition.owner, &owners[0]));
    assert_eq!(
        plan.definition.identity.content_sha256,
        package::digest(body.as_bytes())
    );
    assert_eq!(plan.definition.identity.package_sha256, owners[0].sha256());
    let definitions = agent_definitions(&owners, "reverie").unwrap();
    let role = resolve_agent(&owners, &definitions[0].qualified_name, &writer)
        .unwrap()
        .unwrap();
    assert_eq!(role.requested_model.as_deref(), Some("configured-hint"));
    assert_eq!(role.tools.tools, BTreeSet::from(["read_file".into()]));
    assert_eq!(role.system_prompt, "Review only.\n");
    assert!(!fixture.source.path().join("executed").exists());
}

#[tokio::test]
async fn changed_installed_content_is_refused_and_old_plans_keep_their_version() {
    let fixture = Fixture::new(command(), agent(), hooks()).await;
    let owners = fixture.leases();
    let definition = command_definitions(&owners, "reverie").unwrap().remove(0);
    let slash = format!("/{}", definition.qualified_name);
    let plan = resolve_command(&owners, &slash, "old", &scope())
        .unwrap()
        .unwrap();
    fs::write(
        fixture.source.path().join("commands/review.md"),
        command().replace("Review $0", "New version $0"),
    )
    .unwrap();
    let next = prepare(
        &fixture.store,
        fixture.app.path(),
        fixture.source.path(),
        Some(&owners[0].id),
    )
    .await;
    fixture
        .store
        .activate(ActivatePluginRequest {
            plugin_id: owners[0].id.clone(),
            candidate_sha256: next["candidate"]["sha256"].as_str().unwrap().into(),
            approved_sha256: Some(next["candidate"]["sha256"].as_str().unwrap().into()),
            approved_profile_sha256: Some(
                next["candidate"]["approval_profile_sha256"]
                    .as_str()
                    .unwrap()
                    .into(),
            ),
            expected_revision: None,
        })
        .unwrap();
    let next_owners = fixture.leases();
    assert_ne!(owners[0].sha256(), next_owners[0].sha256());
    assert_eq!(
        command_definitions(&next_owners, "reverie").unwrap()[0].qualified_name,
        definition.qualified_name
    );
    assert!(plan.prompt.contains("Review old"));
    assert_eq!(plan.definition.owner.sha256(), owners[0].sha256());
    fs::write(owners[0].root.join("commands/review.md"), "tampered").unwrap();
    assert!(resolve_command(&owners, &slash, "bad", &scope()).is_err());
}

#[tokio::test]
async fn hook_visibility_is_read_only_and_independent_of_saved_opt_in() {
    let fixture = Fixture::new(command(), agent(), hooks()).await;
    let id = fixture.candidate["plugin_id"].as_str().unwrap();
    for enabled in [false, true, false] {
        fixture.hooks(enabled);
        let state = fixture.store.state(Some(fixture.app.path())).unwrap();
        let record = &state.records[0];
        assert_eq!(record.hooks_enabled, enabled);
        assert_eq!(
            state.summary["hooks"][id],
            json!({
                "available": false, "reason": "requires_host_event",
                "events": ["PreToolUse", "SessionStart", "Stop"],
                "entries": 3, "rules": 3, "unknown_rules": 0
            })
        );
        let snapshot = fixture.store.inspect(id, Some(fixture.app.path())).unwrap();
        assert_eq!(snapshot["revision"], state.revision);
        assert_eq!(
            snapshot["active"]["approval_profile_sha256"],
            fixture.candidate["candidate"]["approval_profile_sha256"]
        );
        let components = snapshot["active"]["components"].as_array().unwrap();
        for component in components.iter().filter(|item| item["kind"] == "hook") {
            let status = &component["policy"]["availability"];
            assert_eq!(status["status"], "unavailable");
            assert_eq!(status["reason"], "requires_host_event");
            assert!(!status.to_string().contains("fixture-secret"));
        }
    }
}

#[tokio::test]
async fn hooks_need_separate_enable_and_preserve_command_prompt_and_unwired_event_plans() {
    let fixture = Fixture::new(command(), agent(), hooks()).await;
    let input = json!({"tool_name":"Write","text":"$ARGUMENTS","session_id":"trusted-session"});
    assert!(
        plan_hooks(&fixture.leases(), "PreToolUse", "Write", &input, &scope())
            .unwrap()
            .plans
            .is_empty()
    );
    fixture.hooks(true);
    let owners = fixture.leases();
    let batch = plan_hooks(&owners, "PreToolUse", "Write", &input, &scope()).unwrap();
    assert_eq!(batch.plans.len(), 1);
    assert!(batch.diagnostics.is_empty());
    let plan = &batch.plans[0];
    assert!(Arc::ptr_eq(&plan.owner, &owners[0]));
    assert_eq!(plan.timeout_ms, Some(1500));
    let HookAction::Command {
        command,
        environment,
        ..
    } = &plan.action
    else {
        panic!("command plan")
    };
    assert!(command.contains("${CLAUDE_PLUGIN_ROOT}"));
    assert_eq!(
        environment["CLAUDE_PLUGIN_ROOT"],
        owners[0].root.to_string_lossy()
    );
    assert_eq!(environment["PRIVATE"], "fixture-secret");
    assert!(
        plan_hooks(&owners, "PreToolUse", "NotebookEdit", &input, &scope())
            .unwrap()
            .plans
            .is_empty()
    );
    let batch = plan_hooks(&owners, "Stop", "", &input, &scope()).unwrap();
    let HookAction::Prompt {
        prompt,
        requested_model,
    } = &batch.plans[0].action
    else {
        panic!("prompt plan")
    };
    assert_eq!(prompt, &format!("Check {input}"));
    assert_eq!(requested_model.as_deref(), Some("configured-hint"));
    assert!(
        batch.plans[0]
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "approval_required")
    );
    assert!(!batch.plans[0].requires_host());
    let batch = plan_hooks(&owners, "SessionStart", "startup", &input, &scope()).unwrap();
    assert_eq!(batch.plans.len(), 1);
    assert!(
        batch.plans[0]
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "requires_host_event")
    );
    assert!(batch.plans[0].requires_host());
    fixture.hooks(false);
    assert!(
        plan_hooks(&fixture.leases(), "Stop", "", &input, &scope())
            .unwrap()
            .plans
            .is_empty()
    );
}

#[tokio::test]
async fn invalid_filters_and_selectors_remain_diagnosed_definitions() {
    let command = "---\nname: review\ninclude_modes: wrong-type\nallowed-tools: Bash(git\n---\nOriginal body\n";
    let fixture = Fixture::new(command, agent(), hooks()).await;
    let owners = fixture.leases();
    let definitions = command_definitions(&owners, "reverie").unwrap();
    assert_eq!(definitions.len(), 1);
    assert!(!definitions[0].supported());
    for code in ["unsupported_mode_filter", "unsupported_tool_selector"] {
        assert!(
            definitions[0]
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
    }
    assert_eq!(agent_definitions(&owners, "reverie").unwrap().len(), 1);
    let mut catalog = json!({"mode":"reverie","items":[]});
    augment_commands(&mut catalog, &owners).unwrap();
    assert_eq!(catalog["items"][0]["available"], false);
    assert_eq!(definitions[0].configuration["allowed-tools"], "Bash(git");
}

#[tokio::test]
async fn exec_hook_argv_is_literal_and_does_not_add_a_command_tool() {
    let config = json!({"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"node","args":["${CLAUDE_PLUGIN_ROOT}/scripts/never-run.js","$(must-stay-literal)","a b"]}]}]}});
    let fixture = Fixture::new(command(), agent(), config).await;
    fixture.hooks(true);
    let mut restricted = scope();
    restricted.available_tools.remove("command_exec");
    restricted.aliases.remove("Bash");
    let batch = plan_hooks(
        &fixture.leases(),
        "PreToolUse",
        "Read",
        &json!({}),
        &restricted,
    )
    .unwrap();
    assert_eq!(batch.plans.len(), 1);
    let HookAction::Command {
        command,
        args: Some(args),
        ..
    } = &batch.plans[0].action
    else {
        panic!("exec-form plan");
    };
    assert_eq!(command, "node");
    assert_eq!(
        args,
        &[
            "${CLAUDE_PLUGIN_ROOT}/scripts/never-run.js",
            "$(must-stay-literal)",
            "a b"
        ]
    );
    assert!(batch.plans[0].requires_host());
    assert!(
        batch.plans[0]
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "requires_host_command_tool")
    );
}

#[tokio::test]
async fn unsupported_configuration_is_retained_diagnosed_and_never_broadens_a_plan() {
    let command = "---\nname: review\nunknown-behavior: true\n---\nOriginal body\n";
    let agent = "---\nname: reviewer\npermissionMode: bypassPermissions\nskills: [fixed]\n---\nOriginal child body\n";
    let hooks = json!({"hooks":{"PreToolUse":[{"matcher":"(?=Write)Write","hooks":[{"type":"command","command":"never"}]}],"SessionStart":[{"hooks":[{"type":"prompt","prompt":"not a supported prompt event"}]}],"FutureEvent":[{"hooks":[{"type":"command","command":"never"}]}]}});
    let fixture = Fixture::new(command, agent, hooks).await;
    fixture.hooks(true);
    let owners = fixture.leases();
    let definitions = command_definitions(&owners, "reverie").unwrap();
    assert_eq!(definitions[0].configuration["unknown-behavior"], true);
    assert!(!definitions[0].supported());
    assert!(
        resolve_command(
            &owners,
            &format!("/{}", definitions[0].qualified_name),
            "",
            &scope()
        )
        .is_err()
    );
    let definitions = agent_definitions(&owners, "reverie").unwrap();
    let plan = resolve_agent(&owners, &definitions[0].qualified_name, &scope())
        .unwrap()
        .unwrap();
    assert_eq!(
        plan.definition.configuration["permissionMode"],
        "bypassPermissions"
    );
    assert!(
        plan.definition
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "requires_host_agent_field")
    );
    assert_eq!(plan.tools.tools, scope().available_tools);
    for (event, subject, code) in [
        ("PreToolUse", "Write", "unsupported_hook_matcher"),
        ("SessionStart", "startup", "unsupported_hook_action"),
        ("FutureEvent", "", "unsupported_hook_event"),
    ] {
        let batch = plan_hooks(&owners, event, subject, &json!({}), &scope()).unwrap();
        assert!(batch.plans.is_empty());
        assert!(
            batch
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
    }
}
