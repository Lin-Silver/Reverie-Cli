use super::*;
use serde_json::json;
use std::{fs, sync::Arc, thread};
use tempfile::TempDir;

struct Fixture {
    project: PathBuf,
    data: PathBuf,
    store: ViewStore,
    identity: ViewIdentity,
    _directory: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("project");
        let data = directory.path().join("data");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&data).unwrap();
        let store = ViewStore::new(&project, &data).unwrap();
        let identity = store
            .identity("session-a", "run-a", "turn-a", "call-a")
            .unwrap();
        Self {
            _directory: directory,
            project,
            data,
            store,
            identity,
        }
    }

    fn register(&self, replaces: Option<&str>) -> ViewManifest {
        fs::write(
            self.project.join("artifact.html"),
            b"<!doctype html>\r\n<html><body>\xe7\x95\x8c</body></html>",
        )
        .unwrap();
        self.store
            .register(RegisterView {
                artifact_path: Path::new("artifact.html"),
                execution_root: &self.project,
                identity: &self.identity,
                title: "Fixture",
                summary: "Public summary",
                replaces_view_id: replaces,
                callable_tools: &["read_file".into()],
            })
            .unwrap()
    }
}

#[test]
fn generated_registration_commits_exact_bytes_and_model_safe_reference() {
    let f = Fixture::new();
    let view = f.register(None);
    let entry = f
        .store
        .resolve_entry("session-a", &view.view_id, None)
        .unwrap();
    assert_eq!(
        fs::read(entry.entry_path).unwrap(),
        fs::read(f.project.join("artifact.html")).unwrap()
    );
    assert_eq!(entry.manifest.run_id.as_deref(), Some("run-a"));
    assert_eq!(
        entry.manifest.project_id.as_deref(),
        Some(f.store.project_id())
    );
    let public = view.model_reference();
    assert_eq!(public["revision"], 1);
    for key in [
        "source",
        "session_id",
        "run_id",
        "tool_call_id",
        "callable_tools",
        "entry",
        "sha256",
        "project_id",
    ] {
        assert!(public.get(key).is_none(), "{key}");
    }
    let resolved = f
        .store
        .resolve_view("session-a", &view.view_id, None)
        .unwrap();
    assert_eq!(resolved["view"]["viewId"], view.view_id);
    assert_eq!(resolved["view"]["callableTools"], json!(["read_file"]));
    assert_eq!(resolved["resolved"]["entry"], "index.html");
}

#[test]
fn rejects_workspace_escape_invalid_identity_and_artifact_tampering() {
    let f = Fixture::new();
    assert!(f.store.identity("../bad", "run", "turn", "call").is_err());
    let outside = f.data.join("outside.html");
    fs::write(&outside, "<html>outside</html>").unwrap();
    assert!(
        f.store
            .register(RegisterView {
                artifact_path: &outside,
                execution_root: &f.project,
                identity: &f.identity,
                title: "x",
                summary: "x",
                replaces_view_id: None,
                callable_tools: &[]
            })
            .is_err()
    );
    let view = f.register(None);
    let entry = f
        .store
        .resolve_entry("session-a", &view.view_id, None)
        .unwrap();
    fs::write(entry.entry_path, "<html>tampered</html>").unwrap();
    assert!(
        f.store
            .resolve_entry("session-a", &view.view_id, None)
            .is_err()
    );
    assert!(f.store.manifest("session-b", &view.view_id, None).is_err());
}

#[test]
fn state_cas_survives_reopen_and_does_not_enter_model_context() {
    let f = Fixture::new();
    let view = f.register(None);
    assert_eq!(
        f.store
            .write_state(
                "session-a",
                &view.view_id,
                Some(1),
                &json!({"secret":"private"}),
                Some(0)
            )
            .unwrap(),
        1
    );
    let reopened = ViewStore::new(&f.project, &f.data).unwrap();
    assert!(
        reopened
            .write_state(
                "session-a",
                &view.view_id,
                Some(1),
                &json!({"lost":true}),
                Some(0)
            )
            .is_err()
    );
    assert_eq!(
        reopened
            .write_state(
                "session-a",
                &view.view_id,
                Some(1),
                &json!({"secret":"updated"}),
                Some(1)
            )
            .unwrap(),
        2
    );
    reopened
        .write_model_context(
            "session-a",
            &view.view_id,
            Some(1),
            "selected two rows",
            "component",
        )
        .unwrap();
    assert_eq!(
        reopened
            .read_state("session-a", &view.view_id, Some(1))
            .unwrap()
            .unwrap()["revision"],
        2
    );
    let context = reopened
        .model_context_message("session-a", &[(view.view_id.clone(), 1)])
        .unwrap()
        .unwrap();
    assert_eq!(context["role"], "user");
    assert!(context["content"].as_str().unwrap().contains("Untrusted"));
    assert!(
        context["content"]
            .as_str()
            .unwrap()
            .contains("selected two rows")
    );
    assert!(!context.to_string().contains("secret"));
    assert_eq!(
        reopened
            .read_model_context("session-a", &view.view_id)
            .unwrap()
            .unwrap()["trust"],
        "untrusted-user-data"
    );
}

#[test]
fn state_cas_serializes_competing_store_instances() {
    let f = Fixture::new();
    let view = f.register(None);
    let gate = Arc::new(std::sync::Barrier::new(3));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let store = ViewStore::new(&f.project, &f.data).unwrap();
            let id = view.view_id.clone();
            let gate = gate.clone();
            thread::spawn(move || {
                gate.wait();
                store
                    .write_state("session-a", &id, Some(1), &json!({}), Some(0))
                    .is_ok()
            })
        })
        .collect();
    gate.wait();
    assert_eq!(
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count(),
        1
    );
}

#[test]
fn replacement_and_visible_history_reject_stale_mutation() {
    let f = Fixture::new();
    let first = f.register(None);
    let second = f.register(Some(&first.view_id));
    assert_eq!(second.revision, 2);
    assert!(
        f.store
            .write_state("session-a", &first.view_id, Some(1), &json!({}), Some(0))
            .is_err()
    );
    f.store
        .restrict_visible("session-a", &[(first.view_id.clone(), 1)])
        .unwrap();
    assert_eq!(
        f.store
            .current_manifest("session-a", &first.view_id, None)
            .unwrap()
            .revision,
        1
    );
    assert!(
        f.store
            .manifest("session-a", &first.view_id, Some(2))
            .is_err()
    );
    assert_eq!(
        f.store.list_view_revisions("session-a").unwrap(),
        vec![(first.view_id.clone(), 1)]
    );
    f.store.restrict_visible("session-a", &[]).unwrap();
    assert!(
        f.store
            .resolve_view("session-a", &first.view_id, None)
            .is_err()
    );
    f.store
        .restrict_visible(
            "session-a",
            &[(first.view_id.clone(), 1), (first.view_id.clone(), 2)],
        )
        .unwrap();
    assert_eq!(
        f.store
            .visible_revision("session-a", &first.view_id)
            .unwrap(),
        2
    );
}

#[test]
fn unknown_receipt_survives_restart_and_consumes_call_id_without_replay() {
    let f = Fixture::new();
    let view = f.register(None);
    let first = f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "operation",
            "read_file",
            &json!({"path":"a"}),
        )
        .unwrap();
    assert!(matches!(first, BeginCall::Execute(_)));
    drop(first);
    let reopened = ViewStore::new(&f.project, &f.data).unwrap();
    match reopened
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "operation",
            "read_file",
            &json!({"path":"a"}),
        )
        .unwrap()
    {
        BeginCall::Duplicate(receipt) => assert_eq!(receipt["status"], "unknown"),
        _ => panic!("A persisted unknown receipt must never execute again"),
    }
    assert!(
        reopened
            .begin_call(
                &f.identity,
                &view.view_id,
                1,
                "operation",
                "read_file",
                &json!({"path":"different"})
            )
            .is_err()
    );
    assert_eq!(
        reopened
            .call_receipts("session-a", &view.view_id, 1)
            .unwrap()[0]["status"],
        "unknown"
    );
}

#[test]
fn terminal_receipt_is_immutable_and_strips_only_request_transport_id() {
    let f = Fixture::new();
    let view = f.register(None);
    let ticket = match f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "operation",
            "read_file",
            &json!({}),
        )
        .unwrap()
    {
        BeginCall::Execute(ticket) => ticket,
        _ => panic!(),
    };
    f.store.finish_call(&ticket,&json!({"id":"request-id","status":"success","output":"done","data":{"_meta":"business"}})).unwrap();
    assert!(
        f.store
            .finish_call(&ticket, &json!({"status":"error"}))
            .is_err()
    );
    match f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "operation",
            "read_file",
            &json!({}),
        )
        .unwrap()
    {
        BeginCall::Duplicate(receipt) => {
            assert_eq!(receipt["status"], "success");
            assert!(receipt.get("id").is_none());
            assert!(receipt.get("fingerprint").is_none());
            assert_eq!(receipt["data"]["_meta"], "business");
        }
        _ => panic!(),
    }
}

#[test]
fn corrupt_receipt_is_unknown_and_can_never_be_replaced_by_execution() {
    let f = Fixture::new();
    let view = f.register(None);
    let ticket = match f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "operation",
            "read_file",
            &json!({}),
        )
        .unwrap()
    {
        BeginCall::Execute(ticket) => ticket,
        _ => panic!(),
    };
    let path = f
        .store
        .views_root()
        .join("session-a")
        .join(&view.view_id)
        .join("calls/1")
        .join(format!("{}.json", digest(b"operation")));
    fs::write(path, "{").unwrap();
    assert!(matches!(
        f.store
            .begin_call(
                &f.identity,
                &view.view_id,
                1,
                "operation",
                "read_file",
                &json!({})
            )
            .unwrap(),
        BeginCall::Duplicate(_)
    ));
    assert!(
        f.store
            .finish_call(&ticket, &json!({"status":"success"}))
            .is_err()
    );
}

#[test]
fn preflight_only_narrows_immutable_generated_tool_allowlist() {
    let f = Fixture::new();
    let view = f.register(None);
    let plan = f
        .store
        .preflight_call("session-a", &view.view_id, Some(1), "read_file", &json!({}))
        .unwrap();
    assert_eq!(plan.tool_name, "read_file");
    assert!(plan.app_binding.is_none());
    assert!(
        f.store
            .preflight_call("session-a", &view.view_id, Some(1), "terminal", &json!({}))
            .is_err()
    );
    assert!(
        f.store
            .preflight_call("session-a", &view.view_id, Some(1), "read_file", &json!([]))
            .is_err()
    );
}

#[test]
fn mcp_hydration_stays_private_and_preflight_keeps_server_binding() {
    let f = Fixture::new();
    let uri = "ui://fixture/dashboard";
    let mut resource = crate::mcp_apps::validate_ui_resource(&json!({"contents":[{"uri":uri,"mimeType":crate::mcp_apps::MCP_APP_MIME,"text":"<html>app</html>"}]}),uri,&json!({"server_name":"fixture","identity":"fixed"})).unwrap();
    resource
        .bind_tools(&[("refresh".into(), "mcp__fixture__refresh".into())])
        .unwrap();
    let private = json!({"structuredContent":{"_meta":"business"},"_meta":{"private":"hydration"}});
    let view = f
        .store
        .register_mcp_app(
            &resource,
            ViewRegistration {
                identity: &f.identity,
                title: "App",
                summary: "Public",
                callable_tools: &["mcp__fixture__refresh".into()],
            },
            &json!({"query":1}),
            &private,
        )
        .unwrap();
    assert!(!view.model_reference().to_string().contains("hydration"));
    let hydration = f
        .store
        .read_mcp_app("session-a", &view.view_id, 1)
        .unwrap()
        .unwrap();
    assert_eq!(hydration["toolResult"], private);
    let resolved = f
        .store
        .resolve_view("session-a", &view.view_id, None)
        .unwrap();
    assert!(resolved["view"].get("mcpSource").is_none());
    assert_eq!(
        resolved["view"]["mcpApp"]["toolInput"]["arguments"]["query"],
        1
    );
    let plan = f
        .store
        .preflight_call("session-a", &view.view_id, Some(1), "refresh", &json!({}))
        .unwrap();
    assert_eq!(plan.tool_name, "mcp__fixture__refresh");
    assert_eq!(plan.app_binding.unwrap()["identity"], "fixed");
    assert!(
        f.store
            .preflight_call(
                "session-a",
                &view.view_id,
                Some(1),
                "mcp__fixture__refresh",
                &json!({})
            )
            .is_err()
    );
}

#[test]
fn fork_rebinds_selected_history_preserves_unknown_bytes_and_excludes_receipts() {
    let f = Fixture::new();
    let first = f.register(None);
    f.store
        .write_state(
            "session-a",
            &first.view_id,
            Some(1),
            &json!({"keep":1}),
            Some(0),
        )
        .unwrap();
    let view_dir = f.store.views_root().join("session-a").join(&first.view_id);
    let path = view_dir.join("1/manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["future"] = json!({"number":9007199254740993u64});
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let state_bytes = b"{ \"revision\":1, \"state\":{\"keep\":1}, \"future\":true }\r\n";
    fs::write(view_dir.join("1-state.json"), state_bytes).unwrap();
    let _ = f
        .store
        .begin_call(
            &f.identity,
            &first.view_id,
            1,
            "operation",
            "read_file",
            &json!({}),
        )
        .unwrap();
    let _ = f.register(Some(&first.view_id));
    f.store
        .fork_session("session-a", "fork", &[(first.view_id.clone(), 1)])
        .unwrap();
    let fork = f.store.manifest("fork", &first.view_id, Some(1)).unwrap();
    assert_eq!(fork.session_id, "fork");
    assert_eq!(fork.extra["future"], manifest["future"]);
    assert_eq!(
        fs::read(
            f.store
                .views_root()
                .join("fork")
                .join(&first.view_id)
                .join("1-state.json")
        )
        .unwrap(),
        state_bytes
    );
    assert!(
        f.store
            .call_receipts("fork", &first.view_id, 1)
            .unwrap()
            .is_empty()
    );
    assert!(f.store.manifest("fork", &first.view_id, Some(2)).is_err());
    f.store.delete_view("fork", &first.view_id).unwrap();
    assert!(f.store.manifest("fork", &first.view_id, None).is_err());
    assert!(
        f.store
            .manifest("session-a", &first.view_id, Some(2))
            .is_ok()
    );
}

#[test]
fn legacy_reads_leave_all_bytes_untouched_and_reject_foreign_project() {
    let f = Fixture::new();
    let view = f.register(None);
    let root = f.store.views_root().join("session-a").join(&view.view_id);
    let path = root.join("1/manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest.as_object_mut().unwrap().remove("project_id");
    manifest.as_object_mut().unwrap().remove("run_id");
    manifest["future"] = json!({"keep":true});
    let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    fs::write(&path, &bytes).unwrap();
    let state = b"{\"revision\":7,\"state\":{\"legacy\":true}}\r\n";
    fs::write(root.join("state.json"), state).unwrap();
    assert!(
        f.store
            .resolve_view("session-a", &view.view_id, None)
            .is_ok()
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(
        f.store
            .read_state("session-a", &view.view_id, Some(1))
            .unwrap()
            .unwrap()["revision"],
        7
    );
    assert_eq!(fs::read(root.join("state.json")).unwrap(), state);
    manifest["project_id"] = json!("another-project");
    fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert!(
        f.store
            .resolve_view("session-a", &view.view_id, None)
            .is_err()
    );
}

#[test]
fn whole_revision_bundle_limit_is_checked_before_resolution() {
    let f = Fixture::new();
    let view = f.register(None);
    let path = f
        .store
        .views_root()
        .join("session-a")
        .join(&view.view_id)
        .join("1/unknown.bin");
    let file = fs::File::create(path).unwrap();
    file.set_len(MAX_VIEW_BUNDLE_BYTES as u64).unwrap();
    assert!(
        f.store
            .resolve_entry("session-a", &view.view_id, None)
            .is_err()
    );
}

#[test]
fn successful_outcome_does_not_retain_write_ahead_unknown_error() {
    let f = Fixture::new();
    let view = f.register(None);
    let ticket = match f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "success",
            "read_file",
            &json!({}),
        )
        .unwrap()
    {
        BeginCall::Execute(ticket) => ticket,
        _ => panic!(),
    };
    f.store
        .finish_call(&ticket, &json!({"status":"success","output":"done"}))
        .unwrap();
    match f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "success",
            "read_file",
            &json!({}),
        )
        .unwrap()
    {
        BeginCall::Duplicate(receipt) => assert!(receipt.get("error").is_none_or(Value::is_null)),
        _ => panic!(),
    }
}

#[cfg(not(windows))]
#[test]
fn project_identity_preserves_case_on_case_sensitive_filesystems() {
    let directory = tempfile::tempdir().unwrap();
    let upper = directory.path().join("Project");
    let lower = directory.path().join("project");
    fs::create_dir_all(&upper).unwrap();
    fs::create_dir_all(&lower).unwrap();
    if upper.canonicalize().unwrap() == lower.canonicalize().unwrap() {
        return;
    }
    let a = ViewStore::new(&upper, directory.path().join("data-a")).unwrap();
    let b = ViewStore::new(&lower, directory.path().join("data-b")).unwrap();
    assert_ne!(a.project_id(), b.project_id());
}

#[cfg(windows)]
#[test]
fn project_identity_normalizes_windows_case_aliases() {
    let f = Fixture::new();
    let alias = f.project.to_string_lossy().to_uppercase();
    let same = ViewStore::new(&alias, &f.data).unwrap();
    assert_eq!(f.store.project_id(), same.project_id());
}

#[test]
fn dense_private_state_within_limit_remains_readable_after_write() {
    let f = Fixture::new();
    let view = f.register(None);
    let state = json!({"items":vec![0;30_000]});
    assert!(serde_json::to_vec(&state).unwrap().len() < MAX_VIEW_STATE_BYTES);
    f.store
        .write_state("session-a", &view.view_id, Some(1), &state, Some(0))
        .unwrap();
    assert_eq!(
        f.store
            .read_state("session-a", &view.view_id, Some(1))
            .unwrap()
            .unwrap()["state"],
        state
    );
}

#[test]
fn oversized_manifest_fails_before_any_view_is_published() {
    let f = Fixture::new();
    let uri = "ui://fixture/dashboard";
    let resource=crate::mcp_apps::validate_ui_resource(&json!({"contents":[{"uri":uri,"mimeType":crate::mcp_apps::MCP_APP_MIME,"text":"<html>app</html>"}]}),uri,&json!({"server_name":"fixture","future":"x".repeat(MAX_VIEW_CALL_BYTES)})).unwrap();
    assert!(
        f.store
            .register_mcp_app(
                &resource,
                ViewRegistration {
                    identity: &f.identity,
                    title: "App",
                    summary: "Public",
                    callable_tools: &[],
                },
                &json!({}),
                &json!({})
            )
            .is_err()
    );
    assert!(f.store.list_view_revisions("session-a").unwrap().is_empty());
}

#[test]
fn frozen_python_receipt_fingerprint_is_recognized_without_replay() {
    let f = Fixture::new();
    let view = f.register(None);
    let args: Value = serde_json::from_str(
        r#"{"z":"界","a":[1.0,-0.0,0.0001,0.00001,1e16,1.2e20,9007199254740993]}"#,
    )
    .unwrap();
    let calls = f
        .store
        .views_root()
        .join("session-a")
        .join(&view.view_id)
        .join("calls/1");
    fs::create_dir_all(&calls).unwrap();
    let path = calls.join(format!("{}.json", digest(b"legacy")));
    let bytes=br#"{"callId":"legacy","fingerprint":"037536f07dbf462275c9be484369be050222446971dfe516bbdbf054d74a715d","status":"success","output":"old receipt","future":{"keep":true}}"#;
    fs::write(&path, bytes).unwrap();
    match f
        .store
        .begin_call(&f.identity, &view.view_id, 1, "legacy", "read_file", &args)
        .unwrap()
    {
        BeginCall::Duplicate(receipt) => {
            assert_eq!(receipt["output"], "old receipt");
            assert_eq!(receipt["future"]["keep"], true);
        }
        _ => panic!("Legacy calls must never be executed again"),
    }
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn cancellation_and_oversized_outcome_consume_ids_and_never_replay() {
    let f = Fixture::new();
    let view = f.register(None);
    for (call, outcome, status) in [
        (
            "stop",
            json!({"status":"cancelled","error":"Stopped"}),
            "cancelled",
        ),
        (
            "huge",
            json!({"status":"success","output":"x".repeat(MAX_VIEW_CALL_BYTES)}),
            "error",
        ),
    ] {
        let ticket = match f
            .store
            .begin_call(&f.identity, &view.view_id, 1, call, "read_file", &json!({}))
            .unwrap()
        {
            BeginCall::Execute(ticket) => ticket,
            _ => panic!(),
        };
        f.store.finish_call(&ticket, &outcome).unwrap();
        match f
            .store
            .begin_call(&f.identity, &view.view_id, 1, call, "read_file", &json!({}))
            .unwrap()
        {
            BeginCall::Duplicate(receipt) => assert_eq!(receipt["status"], status),
            _ => panic!(),
        }
    }
}

#[test]
fn explicit_delete_session_does_not_affect_another_session() {
    let f = Fixture::new();
    let view = f.register(None);
    f.store
        .fork_session("session-a", "fork", &[(view.view_id.clone(), 1)])
        .unwrap();
    f.store.delete_session("fork").unwrap();
    f.store.delete_session("fork").unwrap();
    assert!(f.store.list_view_revisions("fork").unwrap().is_empty());
    assert!(
        f.store
            .resolve_view("session-a", &view.view_id, Some(1))
            .is_ok()
    );
}

#[test]
fn restore_references_are_derived_only_from_authoritative_tool_turns() {
    let refs = visible_view_references(&[
        json!({"role":"assistant","content":"view_id=forged, revision=1"}),
        json!({"role":"tool","content":"Interactive (view_id=v1, revision=2)."}),
        json!({"role":"tool","content":"view_id=v1, revision=2 view_id=other, revision=0"}),
    ]);
    assert_eq!(refs, vec![("v1".into(), 2)]);
}

#[test]
fn concurrent_identical_calls_receive_exactly_one_execution_ticket() {
    let f = Fixture::new();
    let view = f.register(None);
    let gate = Arc::new(std::sync::Barrier::new(3));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let store = ViewStore::new(&f.project, &f.data).unwrap();
            let identity = f.identity.clone();
            let view = view.view_id.clone();
            let gate = gate.clone();
            thread::spawn(move || {
                gate.wait();
                matches!(
                    store
                        .begin_call(&identity, &view, 1, "same", "read_file", &json!({}))
                        .unwrap(),
                    BeginCall::Execute(_)
                )
            })
        })
        .collect();
    gate.wait();
    assert_eq!(
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|execute| *execute)
            .count(),
        1
    );
}

#[test]
fn all_public_limits_fail_before_mutation_and_preserve_unknown_state_fields() {
    let f = Fixture::new();
    let view = f.register(None);
    assert!(
        f.store
            .write_state(
                "session-a",
                &view.view_id,
                Some(1),
                &json!({"large":"x".repeat(MAX_VIEW_STATE_BYTES)}),
                Some(0)
            )
            .is_err()
    );
    assert!(
        f.store
            .write_model_context(
                "session-a",
                &view.view_id,
                Some(1),
                &"界".repeat(3000),
                "component"
            )
            .is_err()
    );
    assert!(
        f.store
            .preflight_call(
                "session-a",
                &view.view_id,
                Some(1),
                "read_file",
                &json!({"large":"x".repeat(MAX_VIEW_CALL_BYTES)})
            )
            .is_err()
    );
    assert!(
        f.store
            .read_state("session-a", &view.view_id, Some(1))
            .unwrap()
            .is_none()
    );
    let private = f
        .store
        .views_root()
        .join("session-a")
        .join(&view.view_id)
        .join("1-state.json");
    fs::write(
        &private,
        br#"{"revision":4,"state":{},"future":{"keep":true}}"#,
    )
    .unwrap();
    assert_eq!(
        f.store
            .write_state(
                "session-a",
                &view.view_id,
                Some(1),
                &json!({"new":true}),
                Some(4)
            )
            .unwrap(),
        5
    );
    assert_eq!(
        f.store
            .read_state("session-a", &view.view_id, Some(1))
            .unwrap()
            .unwrap()["future"]["keep"],
        true
    );
}

#[test]
fn fork_retry_preserves_existing_revision_private_state_and_unknown_bytes() {
    let f = Fixture::new();
    let view = f.register(None);
    f.store
        .fork_session("session-a", "fork", &[(view.view_id.clone(), 1)])
        .unwrap();
    let directory = f.store.views_root().join("fork").join(&view.view_id);
    let state = br#"{ "revision":42, "state":{"user":"changed"}, "future":true }"#;
    fs::write(directory.join("1-state.json"), state).unwrap();
    let path = directory.join("1/manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["future"] = json!({"preserve":"target"});
    let bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    fs::write(&path, &bytes).unwrap();
    let visibility = f.store.views_root().join("fork/visibility.json");
    let visible_bytes = fs::read(&visibility).unwrap();
    f.store
        .fork_session("session-a", "fork", &[(view.view_id.clone(), 1)])
        .unwrap();
    assert_eq!(fs::read(directory.join("1-state.json")).unwrap(), state);
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read(visibility).unwrap(), visible_bytes);
}

#[test]
fn fork_merges_missing_revisions_and_preserves_target_receipts_and_visibility() {
    let f = Fixture::new();
    let view = f.register(None);
    f.store
        .fork_session("session-a", "fork", &[(view.view_id.clone(), 1)])
        .unwrap();
    let target = f
        .store
        .identity("fork", "target-run", "target-turn", "target-call")
        .unwrap();
    let _ = f
        .store
        .begin_call(
            &target,
            &view.view_id,
            1,
            "target-effect",
            "read_file",
            &json!({}),
        )
        .unwrap();
    let _ = f
        .store
        .begin_call(
            &f.identity,
            &view.view_id,
            1,
            "source-effect",
            "read_file",
            &json!({}),
        )
        .unwrap();
    let second = f.register(Some(&view.view_id));
    f.store
        .write_state(
            "session-a",
            &view.view_id,
            Some(2),
            &json!({"copied":true}),
            Some(0),
        )
        .unwrap();
    f.store
        .fork_session(
            "session-a",
            "fork",
            &[(view.view_id.clone(), 1), (view.view_id.clone(), 2)],
        )
        .unwrap();
    assert_eq!(
        f.store
            .current_manifest("fork", &view.view_id, None)
            .unwrap()
            .revision,
        second.revision
    );
    assert_eq!(
        f.store
            .read_state("fork", &view.view_id, Some(2))
            .unwrap()
            .unwrap()["state"]["copied"],
        true
    );
    let receipts = f.store.call_receipts("fork", &view.view_id, 1).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["callId"], "target-effect");
    assert!(
        f.store
            .call_receipts("fork", &view.view_id, 2)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn fork_conflict_preserves_existing_bytes_and_does_not_partially_merge() {
    let f = Fixture::new();
    let first = f.register(None);
    let other = f.register(None);
    f.store
        .fork_session("session-a", "fork", &[(first.view_id.clone(), 1)])
        .unwrap();
    let changed = f
        .store
        .views_root()
        .join("fork")
        .join(&first.view_id)
        .join("1/index.html");
    fs::write(&changed, b"target data must be preserved").unwrap();
    assert!(
        f.store
            .fork_session(
                "session-a",
                "fork",
                &[(other.view_id.clone(), 1), (first.view_id.clone(), 1)]
            )
            .is_err()
    );
    assert_eq!(fs::read(changed).unwrap(), b"target data must be preserved");
    assert!(f.store.manifest("fork", &other.view_id, Some(1)).is_err());
}

#[test]
fn fork_can_merge_into_an_existing_empty_visible_history() {
    let f = Fixture::new();
    let view = f.register(None);
    f.store.restrict_visible("fork", &[]).unwrap();
    f.store
        .fork_session("session-a", "fork", &[(view.view_id.clone(), 1)])
        .unwrap();
    assert!(f.store.resolve_view("fork", &view.view_id, Some(1)).is_ok());
}

#[cfg(unix)]
#[test]
fn managed_links_and_artifact_symlink_escape_are_refused() {
    let f = Fixture::new();
    let outside = f.data.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("artifact.html"), "outside").unwrap();
    std::os::unix::fs::symlink(&outside, f.project.join("escape")).unwrap();
    assert!(
        f.store
            .register(RegisterView {
                artifact_path: Path::new("escape/artifact.html"),
                execution_root: &f.project,
                identity: &f.identity,
                title: "x",
                summary: "x",
                replaces_view_id: None,
                callable_tools: &[]
            })
            .is_err()
    );
    let view = f.register(None);
    let revision = f
        .store
        .views_root()
        .join("session-a")
        .join(&view.view_id)
        .join("1");
    std::os::unix::fs::symlink(outside.join("artifact.html"), revision.join("linked.html"))
        .unwrap();
    assert!(
        f.store
            .resolve_entry("session-a", &view.view_id, None)
            .is_err()
    );
    let linked = f.data.join("linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(&outside, linked.join("views")).unwrap();
    assert!(ViewStore::new(&f.project, &linked).is_err());
}
