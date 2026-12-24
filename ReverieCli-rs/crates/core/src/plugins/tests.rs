use super::*;
use reverie_protocol::{
    ActivatePluginRequest, PluginControlRequest, PluginSourceKind, PluginSourceRequest,
    PreparePluginRequest,
};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tokio_util::sync::CancellationToken;

fn directory() -> tempfile::TempDir {
    let root = std::env::current_dir()
        .unwrap()
        .join(".runtime/extension-integration-tests");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}
fn fixture(path: &Path, content: &str, permission: &str) {
    fs::create_dir_all(path.join("skills/sample")).unwrap();
    fs::create_dir_all(path.join("hooks")).unwrap();
    fs::write(
        path.join("LICENSE"),
        "Fixture source authored for Reverie tests; MIT.\n",
    )
    .unwrap();
    fs::write(
        path.join("plugin.json"),
        serde_json::to_vec(
            &json!({"name":"fixture","version":"1.0.0","license":"MIT","permissions":[permission]}),
        )
        .unwrap(),
    )
    .unwrap();
    fs::write(
        path.join("skills/sample/SKILL.md"),
        format!("---\nname: sample\ndescription: fixture\n---\n{content}\n"),
    )
    .unwrap();
    fs::write(path.join("hooks/hooks.json"),r#"{"hooks":{"PreToolUse":[{"matcher":"Write","hooks":[{"type":"command","command":"echo fixture-hook"}]}]}}"#).unwrap();
}
async fn prepare(store: &PluginStore, app: &Path, source: &Path, id: Option<&str>) -> Value {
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
fn activate(store: &PluginStore, candidate: &Value, profile: Option<&str>) -> crate::Result<Value> {
    store.activate(ActivatePluginRequest {
        plugin_id: candidate["plugin_id"].as_str().unwrap().into(),
        candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
        approved_sha256: Some(candidate["candidate"]["sha256"].as_str().unwrap().into()),
        approved_profile_sha256: profile.map(str::to_owned),
        expected_revision: None,
    })
}
fn control(value: Value) -> PluginControlRequest {
    serde_json::from_value(value).unwrap()
}
fn trust_and_enable(store: &PluginStore, candidate: &Value) {
    let id = &candidate["plugin_id"];
    let hash = &candidate["candidate"]["sha256"];
    let profile = &candidate["candidate"]["approval_profile_sha256"];
    store.control("setPluginTrust",control(json!({"pluginId":id,"trusted":true,"candidate_sha256":hash,"approval_profile_sha256":profile}))).unwrap();
    store
        .control(
            "setPluginEnabled",
            control(json!({"pluginId":id,"enabled":true})),
        )
        .unwrap();
}

async fn cancel_waiting_plugin_action(action: &str) {
    use crate::host::{EventSink, KernelHost};
    use std::{sync::Arc, time::Duration};
    let app = directory();
    let source = directory();
    fixture(source.path(), "old task content", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let id = first["plugin_id"].as_str().unwrap();
    fixture(source.path(), "new task content", "read");
    let candidate = prepare(&store, app.path(), source.path(), Some(id)).await;
    let host = Arc::new(KernelHost::new(
        crate::Kernel::with_app_root(app.path().to_owned(), app.path().to_owned()).unwrap(),
    ));
    let operation = format!("cancel-{action}");
    let payload = match action {
        "preparePlugin" => json!({"operation_id":operation,"plugin_id":id,
            "source":{"kind":"directory","location":source.path()}}),
        "activatePlugin" => json!({"operation_id":operation,"plugin_id":id,
            "candidate_sha256":candidate["candidate"]["sha256"],
            "approved_sha256":candidate["candidate"]["sha256"]}),
        _ => json!({"operation_id":operation,"pluginId":id,"confirmed":true}),
    };
    fixture(source.path(), "cancelled candidate content", "read");
    let before = fs::read(store.root().join("active.json")).unwrap();
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(store.root().join("activation.lock"))
        .unwrap();
    writer.try_lock().unwrap();
    let pending = host.begin_plugin_operation(action, &payload).unwrap();
    let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
    let sink: EventSink = Arc::new(move |event| {
        let _ = sender.send(event);
    });
    let worker = host.clone();
    let mut task = tokio::spawn(async move {
        worker
            .complete_plugin_operation(json!(1), pending, sink)
            .await
    });
    let started = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(started["phase"], "started");
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(!task.is_finished());
    let stop = host
        .dispatch(
            serde_json::from_value(json!({"id":2,"action":"stopPluginOperation",
                "payload":{"operation_id":operation}}))
            .unwrap(),
            Arc::new(|_| {}),
        )
        .await;
    assert_eq!(serde_json::to_value(stop).unwrap()["cancelled"], true);
    let completed = tokio::time::timeout(Duration::from_secs(2), &mut task).await;
    let finished_while_locked = completed.is_ok();
    drop(writer);
    let reply = match completed {
        Ok(result) => result.unwrap(),
        Err(_) => task.await.unwrap(),
    };
    let after = fs::read(store.root().join("active.json")).unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    assert!(
        finished_while_locked,
        "{action} ignored cancellation until the writer was released: {reply}"
    );
    assert_eq!(reply["type"], "error");
    assert!(reply["error"].as_str().unwrap().contains("cancel"));
    assert_eq!(after, before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_plugin_preparation_does_not_register_after_writer_wait() {
    cancel_waiting_plugin_action("preparePlugin").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_plugin_activation_does_not_commit_after_writer_wait() {
    cancel_waiting_plugin_action("activatePlugin").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_plugin_removal_does_not_commit_after_writer_wait() {
    cancel_waiting_plugin_action("removePlugin").await;
}

#[tokio::test]
async fn stopping_host_cancels_pending_plugin_and_market_operations() {
    use crate::host::KernelHost;
    use std::sync::Arc;

    for shutdown in [false, true] {
        let app = directory();
        let source = directory();
        fixture(source.path(), "cancelled before execution", "read");
        let store = PluginStore::new(app.path()).unwrap();
        let host = KernelHost::new(
            crate::Kernel::with_app_root(app.path().to_owned(), app.path().to_owned()).unwrap(),
        );
        let plugin = host
            .begin_plugin_operation(
                "preparePlugin",
                &json!({"operation_id":"pending-plugin",
                    "source":{"kind":"directory","location":source.path()}}),
            )
            .unwrap();
        let (_, _, market_cancel) = host
            .begin_market_refresh(&json!({"market_id":"pending-market"}))
            .unwrap();
        assert!(!market_cancel.is_cancelled());
        if shutdown {
            host.shutdown();
        } else {
            host.cancel_all();
        }
        assert!(market_cancel.is_cancelled());
        let reply = host
            .complete_plugin_operation(json!(1), plugin, Arc::new(|_| {}))
            .await;
        let reply = serde_json::to_value(reply).unwrap();
        assert_eq!(reply["type"], "error");
        assert!(reply["error"].as_str().unwrap().contains("cancel"));
        assert!(!store.root().join("active.json").exists());
        assert!(!store.root().join("staging").exists());
    }
}

#[tokio::test]
async fn local_import_requires_exact_content_and_explicit_trust_and_hooks() {
    let app = directory();
    let source = directory();
    fixture(source.path(), "完整指令 😀", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let candidate = prepare(&store, app.path(), source.path(), None).await;
    let id = candidate["plugin_id"].as_str().unwrap();
    assert!(store.leases(app.path(), &|| false).unwrap().is_empty());
    assert!(
        store
            .activate(ActivatePluginRequest {
                plugin_id: id.into(),
                candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
                approved_sha256: None,
                approved_profile_sha256: None,
                expected_revision: None
            })
            .is_err()
    );
    activate(&store, &candidate, None).unwrap();
    assert!(
        store
            .control(
                "setPluginEnabled",
                control(json!({"pluginId":id,"enabled":true}))
            )
            .is_err()
    );
    assert!(
        store
            .control(
                "setPluginTrust",
                control(json!({"pluginId":id,"trusted":true}))
            )
            .is_err()
    );
    trust_and_enable(&store, &candidate);
    let leases = store.leases(app.path(), &|| false).unwrap();
    assert_eq!(leases.len(), 1);
    assert!(!leases[0].hooks_enabled);
    assert!(
        leases[0]
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("完整指令 😀")
    );
    assert!(
        store
            .control(
                "setPluginHooks",
                control(json!({"pluginId":id,"hooks_enabled":true}))
            )
            .is_err()
    );
    store.control("setPluginHooks",control(json!({"pluginId":id,"hooks_enabled":true,"approval_profile_sha256":candidate["candidate"]["approval_profile_sha256"]}))).unwrap();
    assert!(store.leases(app.path(), &|| false).unwrap()[0].hooks_enabled);
    assert!(
        store
            .inspect(id, None)
            .unwrap()
            .to_string()
            .contains("echo fixture-hook")
    );
    let restored = PluginStore::new(app.path()).unwrap();
    assert!(restored.state(None).unwrap().records[0].trusted);
}

#[tokio::test]
async fn atomic_update_pins_old_tasks_and_rollback_checks_actual_content() {
    let app = directory();
    let source = directory();
    fixture(source.path(), "原版本正文", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let old = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    fixture(source.path(), "新版本正文", "read");
    let second = prepare(&store, app.path(), source.path(), Some(&old.id)).await;
    assert_eq!(
        first["candidate"]["approval_profile_sha256"],
        second["candidate"]["approval_profile_sha256"]
    );
    activate(&store, &second, None).unwrap();
    assert!(
        old.text("skills/sample/SKILL.md")
            .unwrap()
            .contains("原版本正文")
    );
    let new = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    assert!(
        new.text("skills/sample/SKILL.md")
            .unwrap()
            .contains("新版本正文")
    );
    store
        .control("rollbackPlugin", control(json!({"pluginId":old.id})))
        .unwrap();
    assert_eq!(
        store.state(None).unwrap().records[0].active_sha256,
        old.sha256()
    );
    fs::write(new.root.join("skills/sample/SKILL.md"), "篡改正文").unwrap();
    assert!(
        store
            .control("rollbackPlugin", control(json!({"pluginId":old.id})))
            .is_err()
    );
    assert_eq!(
        store.state(None).unwrap().records[0].active_sha256,
        old.sha256()
    );
    assert!(new.text("skills/sample/SKILL.md").is_err());
}

#[tokio::test]
async fn rollback_recovers_verified_previous_when_active_content_is_corrupt() {
    let app = directory();
    let source = directory();
    fixture(source.path(), "original body", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let old = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    fixture(source.path(), "updated body", "read");
    let second = prepare(&store, app.path(), source.path(), Some(&old.id)).await;
    activate(&store, &second, None).unwrap();
    let updated = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    fs::write(updated.root.join("skills/sample/SKILL.md"), "corrupt body").unwrap();
    let revision = store.state(None).unwrap().revision;
    let before = fs::read(store.root().join("active.json")).unwrap();
    assert!(
        store
            .control(
                "rollbackPlugin",
                control(json!({"pluginId":old.id,"expected_revision":revision-1})),
            )
            .is_err()
    );
    assert_eq!(fs::read(store.root().join("active.json")).unwrap(), before);
    store
        .control(
            "rollbackPlugin",
            control(json!({"pluginId":old.id,"expected_revision":revision})),
        )
        .unwrap();
    let state = store.state(None).unwrap();
    assert_eq!(state.revision, revision + 1);
    assert_eq!(state.records[0].active_sha256, old.sha256());
    assert!(
        old.text("skills/sample/SKILL.md")
            .unwrap()
            .contains("original body")
    );
    assert!(updated.text("skills/sample/SKILL.md").is_err());
    let restored = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    assert_eq!(restored.sha256(), old.sha256());
    let before = fs::read(store.root().join("active.json")).unwrap();
    assert!(
        store
            .control("rollbackPlugin", control(json!({"pluginId":old.id})))
            .is_err()
    );
    assert_eq!(fs::read(store.root().join("active.json")).unwrap(), before);
    assert_eq!(
        fs::read(updated.root.join("skills/sample/SKILL.md")).unwrap(),
        b"corrupt body"
    );
}

#[tokio::test]
async fn rollback_from_corrupt_current_requires_previous_profile_approval() {
    let app = directory();
    let source = directory();
    fixture(source.path(), "original body", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let id = first["plugin_id"].as_str().unwrap();
    fixture(source.path(), "expanded body", "write");
    let second = prepare(&store, app.path(), source.path(), Some(id)).await;
    activate(
        &store,
        &second,
        second["candidate"]["approval_profile_sha256"].as_str(),
    )
    .unwrap();
    let current = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    fs::write(current.root.join("skills/sample/SKILL.md"), "corrupt body").unwrap();
    let before = fs::read(store.root().join("active.json")).unwrap();
    let error = store
        .control("rollbackPlugin", control(json!({"pluginId":id})))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Approve the previous execution profile"),
        "{error}"
    );
    assert_eq!(fs::read(store.root().join("active.json")).unwrap(), before);
    store
        .control(
            "rollbackPlugin",
            control(json!({"pluginId":id,"approval_profile_sha256":first["candidate"]["approval_profile_sha256"]})),
        )
        .unwrap();
    let state = store.state(None).unwrap();
    assert_eq!(state.records[0].active_sha256, first["candidate"]["sha256"]);
    assert!(state.records[0].trusted);
    assert!(!state.records[0].hooks_enabled);
}

#[tokio::test]
async fn initialize_preserves_plugin_recovery_when_active_content_is_corrupt() {
    let app = directory();
    let source = directory();
    fixture(source.path(), "original body", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let id = first["plugin_id"].as_str().unwrap();
    fixture(source.path(), "updated body", "read");
    let second = prepare(&store, app.path(), source.path(), Some(id)).await;
    activate(&store, &second, None).unwrap();
    let current = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    fs::write(current.root.join("skills/sample/SKILL.md"), "corrupt body").unwrap();
    let before = fs::read(store.root().join("active.json")).unwrap();
    let mut kernel =
        crate::Kernel::with_app_root(app.path().to_owned(), app.path().to_owned()).unwrap();

    let (kind, reply) = kernel.handle("initialize", &json!({})).unwrap();
    assert_eq!(kind, "state");
    assert_eq!(reply["state"]["plugins"]["records"][0]["id"], id);
    assert_eq!(
        reply["state"]["plugins"]["records"][0]["active_sha256"],
        second["candidate"]["sha256"]
    );
    let skills = &reply["state"]["skills"];
    assert!(skills["errors"].as_array().unwrap().iter().any(|issue| {
        issue["scope"] == "Plugin"
            && issue["message"]
                .as_str()
                .unwrap_or_default()
                .contains("no longer matches its verified content")
    }));
    assert!(
        skills["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|skill| skill["plugin_id"] != id)
    );
    for action in ["getState", "listSkills", "refreshSkills"] {
        kernel.handle(action, &json!({})).unwrap();
    }
    kernel
        .handle("inspectPlugin", &json!({"pluginId":id}))
        .unwrap();
    assert!(store.leases(app.path(), &|| false).is_err());
    assert!(
        kernel
            .skill_catalog_at(&app.path().canonicalize().unwrap(), "reverie", true)
            .is_err()
    );
    assert_eq!(fs::read(store.root().join("active.json")).unwrap(), before);

    store
        .control("rollbackPlugin", control(json!({"pluginId":id})))
        .unwrap();
    let (_, refreshed) = kernel.handle("refreshSkills", &json!({})).unwrap();
    assert!(
        refreshed["skills"]["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|skill| skill["plugin_id"] == id)
    );
    assert!(
        !refreshed["skills"]["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["scope"] == "Plugin")
    );
    assert_eq!(
        store.state(None).unwrap().revision,
        serde_json::from_slice::<Value>(&before).unwrap()["revision"]
            .as_u64()
            .unwrap()
            + 1
    );
}

#[tokio::test]
async fn permission_expansion_pauses_switch_and_workspace_enable_is_independent() {
    let app = directory();
    let source = directory();
    let project = directory();
    fixture(source.path(), "first", "read");
    let store = PluginStore::new(app.path()).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let id = first["plugin_id"].as_str().unwrap();
    store
        .control(
            "setPluginEnabled",
            control(json!({"pluginId":id,"projectRoot":project.path(),"enabled":false})),
        )
        .unwrap();
    assert!(store.leases(project.path(), &|| false).unwrap().is_empty());
    assert_eq!(store.leases(app.path(), &|| false).unwrap().len(), 1);
    fixture(source.path(), "second", "write");
    let second = prepare(&store, app.path(), source.path(), Some(id)).await;
    assert!(activate(&store, &second, None).is_err());
    assert_eq!(
        store.state(None).unwrap().records[0].active_sha256,
        first["candidate"]["sha256"]
    );
    activate(
        &store,
        &second,
        second["candidate"]["approval_profile_sha256"].as_str(),
    )
    .unwrap();
    assert!(!store.state(None).unwrap().records[0].hooks_enabled);
    let revision = store.state(None).unwrap().revision;
    assert!(
        store
            .control(
                "setPluginEnabled",
                control(json!({"pluginId":id,"enabled":false,"expected_revision":revision-1}))
            )
            .is_err()
    );
    assert_eq!(store.state(None).unwrap().revision, revision);
    let bytes = fs::read(store.root().join("active.json")).unwrap();
    fs::write(store.root().join("active.json"), "{\"schema\":\"future\"}").unwrap();
    assert!(store.state(None).is_err());
    assert_eq!(
        fs::read(store.root().join("active.json")).unwrap(),
        b"{\"schema\":\"future\"}"
    );
    fs::write(store.root().join("active.json"), bytes).unwrap();
}

#[tokio::test]
async fn fixed_git_source_is_real_and_archive_stage_does_not_keep_build_cache() {
    let app = directory();
    let source = directory();
    fixture(source.path(), "Git source", "read");
    for arguments in [
        vec!["init"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Reverie Fixture",
            "-c",
            "user.email=fixture@invalid.test",
            "commit",
            "-m",
            "fixture",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .arg("-C")
                .arg(source.path())
                .args(arguments)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let store = PluginStore::new(app.path()).unwrap();
    let result = store
        .prepare(
            app.path(),
            PreparePluginRequest {
                source: PluginSourceRequest {
                    kind: PluginSourceKind::Git,
                    location: Some(source.path().to_string_lossy().into()),
                    revision: None,
                    subdirectory: None,
                    entry_id: None,
                    sha256: None,
                    signing_key: None,
                    require_signature: None,
                },
                plugin_id: None,
                operation_id: None,
                expected_revision: None,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result["candidate"]["verification"], "fixed_git");
    assert_eq!(
        result["candidate"]["source"]["commit"]
            .as_str()
            .unwrap()
            .len(),
        40
    );
    store
        .activate(ActivatePluginRequest {
            plugin_id: result["plugin_id"].as_str().unwrap().into(),
            candidate_sha256: result["candidate"]["sha256"].as_str().unwrap().into(),
            approved_sha256: None,
            approved_profile_sha256: None,
            expected_revision: None,
        })
        .unwrap();
    let install = store.state(None).unwrap().records[0].install_dir.clone();
    assert_eq!(
        fs::read_dir(Path::new(&install).parent().unwrap())
            .unwrap()
            .count(),
        2
    );
    assert!(store.leases(app.path(), &|| false).unwrap().is_empty());
}

#[tokio::test]
async fn catalog_only_package_revalidates_original_subset_after_refresh_and_restart() {
    let app = directory();
    let source = directory();
    fs::create_dir_all(source.path().join(".claude-plugin")).unwrap();
    for name in ["selected", "unselected"] {
        fs::create_dir_all(source.path().join(format!("skills/{name}"))).unwrap();
        fs::write(
            source.path().join(format!("skills/{name}/SKILL.md")),
            format!("---\nname: {name}\ndescription: fixture\n---\n{name} body\n"),
        )
        .unwrap();
    }
    let catalog = source.path().join(".claude-plugin/marketplace.json");
    fs::write(&catalog, r#"{"name":"fixture","plugins":[{"name":"subset","source":"./","strict":false,"skills":["skills/selected"]}]}"#).unwrap();
    let market = crate::markets::add(
        app.path(),
        serde_json::from_value(
            json!({"name":"catalog-only","kind":"directory","location":source.path()}),
        )
        .unwrap(),
    )
    .unwrap();
    let request: reverie_protocol::MarketRequest =
        serde_json::from_value(json!({"market_id":market["source"]["id"]})).unwrap();
    let refreshed = crate::markets::refresh(app.path(), request.clone(), &CancellationToken::new())
        .await
        .unwrap();
    let entry = &refreshed["items"][0]["id"];
    let store = PluginStore::new(app.path()).unwrap();
    let prepared = store
        .prepare(
            app.path(),
            serde_json::from_value(json!({"source":{"kind":"market","entry_id":entry}})).unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        prepared["candidate"]["components"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    activate(&store, &prepared, None).unwrap();
    trust_and_enable(&store, &prepared);
    let lease = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
    assert_eq!(lease.metadata().components[0].name, "selected");
    fs::write(&catalog, r#"{"name":"fixture","plugins":[{"name":"subset","source":"./","strict":false,"skills":["skills/unselected"]}]}"#).unwrap();
    crate::markets::refresh(app.path(), request, &CancellationToken::new())
        .await
        .unwrap();
    let reopened = PluginStore::new(app.path()).unwrap();
    assert_eq!(
        reopened.leases(app.path(), &|| false).unwrap()[0]
            .metadata()
            .components[0]
            .name,
        "selected"
    );
    let original_catalog = app
        .path()
        .join(".reverie/extensions/markets/catalogs")
        .join(format!(
            "{}.json",
            prepared["candidate"]["source"]["catalog_sha256"]
                .as_str()
                .unwrap()
        ));
    let catalog_before = fs::read(&original_catalog).unwrap();
    let active = fs::read(store.root().join("active.json")).unwrap();
    fs::write(&original_catalog, "{}").unwrap();
    assert!(reopened.leases(app.path(), &|| false).is_err());
    assert_eq!(fs::read(store.root().join("active.json")).unwrap(), active);
    fs::write(&original_catalog, catalog_before).unwrap();
    fs::write(
        lease.root.join("skills/unselected/SKILL.md"),
        "unapproved package change",
    )
    .unwrap();
    assert!(reopened.leases(app.path(), &|| false).is_err());
    assert_eq!(fs::read(store.root().join("active.json")).unwrap(), active);
}

#[tokio::test]
async fn identical_registered_prepare_keeps_open_revision() {
    let app = directory();
    let source = directory();
    let store = PluginStore::new(app.path()).unwrap();
    let path = store.root().join("active.json");
    fs::create_dir_all(source.path().join("skills/sample")).unwrap();
    fs::write(source.path().join("LICENSE"), "MIT fixture.\n").unwrap();
    fs::write(
        source.path().join("plugin.json"),
        br#"{"name":"same-package","version":"1.0.0","license":"MIT","skills":"./skills"}"#,
    )
    .unwrap();
    let skill = source.path().join("skills/sample/SKILL.md");
    let body = "---\nname: sample\ndescription: Plain fixture.\n---\n";
    fs::write(&skill, format!("{body}Original documentation.\n")).unwrap();
    let first = prepare(&store, app.path(), source.path(), None).await;
    activate(&store, &first, None).unwrap();
    trust_and_enable(&store, &first);
    let id = first["plugin_id"].as_str().unwrap();
    let frozen = fs::read(&path).unwrap();
    let revision = store.state(None).unwrap().revision;
    let cancel = CancellationToken::new();

    let prepared = store
        .prepare_update(app.path(), id, Some(revision), &cancel)
        .await
        .unwrap();
    assert_eq!(prepared["candidate"], first["candidate"]);
    assert_eq!(fs::read(&path).unwrap(), frozen);

    let stale = store
        .prepare_update(app.path(), id, Some(revision - 1), &cancel)
        .await
        .unwrap_err();
    assert!(stale.to_string().contains("changed; reload"));
    assert_eq!(fs::read(&path).unwrap(), frozen);

    fs::write(&skill, format!("{body}New documentation.\n")).unwrap();
    let newer = store
        .prepare_update(app.path(), id, Some(revision), &cancel)
        .await
        .unwrap();
    assert_ne!(newer["candidate"]["sha256"], first["candidate"]["sha256"]);
    let state = store.state(None).unwrap();
    assert_eq!(state.revision, revision + 1);
    assert_eq!(
        state.records[0].active_sha256,
        first["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(state.records[0].trusted);
    assert!(state.records[0].enabled);
}
