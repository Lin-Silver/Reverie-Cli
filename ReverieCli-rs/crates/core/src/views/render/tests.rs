use super::*;
use serde_json::json;
use std::{collections::BTreeSet, fs, path::PathBuf};

struct Fixture {
    store: ViewStore,
    _directory: tempfile::TempDir,
    project: PathBuf,
    data: PathBuf,
    execution: PathBuf,
    identity: ViewIdentity,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::var_os("REVERIE_RENDER_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap()
                    .join(".runtime/render-view-tests")
            });
        fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let project = directory.path().join("project");
        let execution = project.join("execution");
        let data = directory.path().join("private-data");
        fs::create_dir_all(&execution).unwrap();
        let store = ViewStore::new(&project, &data).unwrap();
        let identity = store
            .identity("session", "real-run", "real-turn", "real-call")
            .unwrap();
        Self {
            store,
            _directory: directory,
            project,
            data,
            execution,
            identity,
        }
    }
    fn render(&self, args: Value) -> Result<RenderedView> {
        render_approved(&self.store, &self.identity, &self.execution, &args)
    }
    fn args(&self) -> Value {
        json!({"artifact_path":"answer.html","title":"本地交互","summary":"调整参数并查看结果。"})
    }
}

#[test]
fn schema_and_aliases_preserve_the_old_public_inputs_without_identity_fields() {
    let tool = definition();
    assert_eq!(tool["type"], "function");
    assert_eq!(tool["function"]["name"], "render_view");
    let parameters = &tool["function"]["parameters"];
    assert_eq!(
        parameters["required"],
        json!(["artifact_path", "title", "summary"])
    );
    assert_eq!(
        parameters["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "artifact_path".into(),
            "title".into(),
            "summary".into(),
            "replaces_view_id".into(),
            "callable_tools".into()
        ])
    );
    assert_eq!(
        parameters["properties"]["callable_tools"]["items"]["type"],
        "string"
    );
    assert!(
        tool["function"]["description"]
            .as_str()
            .unwrap()
            .contains("reverie/view-state")
    );
    assert_eq!(ALIASES, &["show_view", "interactive_view"]);
    assert_eq!(VIEW_READY_EVENT, "view_ready");
}

#[test]
fn committed_bytes_and_kernel_identity_precede_safe_result_and_ready_payload() {
    let fixture = Fixture::new();
    let html = b"\xef\xbb\xbf<!doctype html>\r\n<html><p>PRIVATE_HTML_MARKER</p></html>\r\n";
    fs::write(fixture.execution.join("answer.html"), html).unwrap();
    let mut args = fixture.args();
    for name in [
        "session_id",
        "run_id",
        "turn_id",
        "tool_call_id",
        "project_id",
        "owner",
    ] {
        args[name] = json!("forged-owner");
    }
    args["_meta"] = json!({"secret":"PRIVATE_META_MARKER"});
    args["callable_tools"] = json!(["read_file", "read_file"]);
    let rendered = fixture.render(args).unwrap();
    assert!(rendered.tool_result.success);
    assert_eq!(rendered.tool_result.status, "success");
    assert!(rendered.tool_result.error.is_none());
    let view = &rendered.tool_result.data["view"];
    let id = view["view_id"].as_str().unwrap();
    assert_eq!(view["revision"], 1);
    assert_eq!(view["session_id"], "session");
    assert_eq!(view["turn_id"], "real-turn");
    let restarted = ViewStore::new(&fixture.project, &fixture.data).unwrap();
    let persisted = restarted.resolve_entry("session", id, Some(1)).unwrap();
    assert_eq!(fs::read(&persisted.entry_path).unwrap(), html);
    assert_eq!(persisted.manifest.run_id.as_deref(), Some("real-run"));
    assert_eq!(persisted.manifest.tool_call_id, "real-call");
    assert_eq!(persisted.manifest.callable_tools, vec!["read_file"]);
    let mut expected = persisted.manifest.model_reference();
    expected["session_id"] = json!("session");
    expected["turn_id"] = json!("real-turn");
    assert_eq!(*view, expected);
    let mut ready = rendered.view_ready.clone();
    let committed = ready
        .as_object_mut()
        .unwrap()
        .remove("committed_at")
        .unwrap();
    chrono::DateTime::parse_from_rfc3339(committed.as_str().unwrap()).unwrap();
    assert_eq!(ready, expected);
    let public = format!(
        "{}{}",
        serde_json::to_string(&rendered.tool_result).unwrap(),
        rendered.view_ready
    );
    for forbidden in [
        "PRIVATE_HTML_MARKER",
        "PRIVATE_META_MARKER",
        "forged-owner",
        "answer.html",
        "private-data",
        "callable_tools",
        "_meta",
        "entry_path",
    ] {
        assert!(!public.contains(forbidden), "leaked {forbidden}");
    }
    assert!(
        rendered
            .tool_result
            .output
            .contains(&format!("view_id={id}, revision=1"))
    );
}

#[test]
fn replacement_keeps_revision_history_and_refuses_other_session_ownership() {
    let fixture = Fixture::new();
    fs::write(fixture.execution.join("answer.html"), "<html>first</html>").unwrap();
    let first = fixture.render(fixture.args()).unwrap();
    let id = first.tool_result.data["view"]["view_id"].as_str().unwrap();
    fs::write(fixture.execution.join("answer.html"), "<html>second</html>").unwrap();
    let mut args = fixture.args();
    args["replaces_view_id"] = json!(id);
    let second = fixture.render(args.clone()).unwrap();
    assert_eq!(second.tool_result.data["view"]["view_id"], id);
    assert_eq!(second.tool_result.data["view"]["revision"], 2);
    assert_eq!(second.view_ready["replaces_view_id"], id);
    assert_eq!(
        fs::read(
            fixture
                .store
                .resolve_entry("session", id, Some(1))
                .unwrap()
                .entry_path
        )
        .unwrap(),
        b"<html>first</html>"
    );
    assert_eq!(
        fs::read(
            fixture
                .store
                .resolve_entry("session", id, Some(2))
                .unwrap()
                .entry_path
        )
        .unwrap(),
        b"<html>second</html>"
    );
    let foreign = fixture
        .store
        .identity("other-session", "run", "turn", "call")
        .unwrap();
    assert!(render_approved(&fixture.store, &foreign, &fixture.execution, &args).is_err());
    assert!(
        fixture
            .store
            .list_view_revisions("other-session")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn store_boundaries_and_argument_errors_return_no_publishable_view() {
    let fixture = Fixture::new();
    fs::write(
        fixture.project.join("outside.html"),
        "outside execution root",
    )
    .unwrap();
    fs::write(fixture.execution.join("answer.txt"), "wrong suffix").unwrap();
    fs::write(fixture.execution.join("invalid.html"), [0xff, 0xfe]).unwrap();
    for path in [
        "../outside.html",
        "answer.txt",
        "invalid.html",
        "missing.html",
    ] {
        let mut args = fixture.args();
        args["artifact_path"] = json!(path);
        assert!(fixture.render(args).is_err(), "accepted {path}");
    }
    for args in [
        json!(null),
        json!({}),
        json!({"artifact_path":"","title":"x","summary":"x"}),
        json!({"artifact_path":"answer.html","title":4,"summary":"x"}),
    ] {
        assert!(fixture.render(args).is_err());
    }
    assert!(
        fixture
            .store
            .list_view_revisions("session")
            .unwrap()
            .is_empty()
    );
    fs::write(fixture.execution.join("answer.html"), "<html>safe</html>").unwrap();
    let other = Fixture::new();
    assert!(
        render_approved(
            &fixture.store,
            &other.identity,
            &fixture.execution,
            &fixture.args()
        )
        .is_err()
    );
    assert!(
        fixture
            .store
            .list_view_revisions("session")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn legacy_single_tool_and_fail_closed_nonlist_values_remain_component_ceilings() {
    let fixture = Fixture::new();
    fs::write(fixture.execution.join("answer.html"), "<html>safe</html>").unwrap();
    for (value, expected) in [
        (json!("read_file"), vec!["read_file"]),
        (json!({"unexpected":true}), vec![]),
    ] {
        let mut args = fixture.args();
        args["callable_tools"] = value;
        let result = fixture.render(args).unwrap();
        let id = result.tool_result.data["view"]["view_id"].as_str().unwrap();
        assert_eq!(
            fixture
                .store
                .manifest("session", id, Some(1))
                .unwrap()
                .callable_tools,
            expected
        );
    }
}

#[test]
fn browser_storage_warnings_use_inline_javascript_and_keep_the_result_shape() {
    let fixture = Fixture::new();
    fs::write(fixture.execution.join("answer.html"),r#"<button>Go</button><script>localStorage.setItem('x','1'); sessionStorage . getItem ('x');</script>"#).unwrap();
    let rendered = fixture.render(fixture.args()).unwrap();
    let warnings = rendered.tool_result.data["authoring_warnings"]
        .as_array()
        .unwrap();
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].as_str().unwrap().contains("localStorage"));
    assert!(warnings[1].as_str().unwrap().contains("sessionStorage"));
    assert!(
        rendered
            .tool_result
            .output
            .contains("\nAuthoring warnings: ")
    );
    assert!(rendered.view_ready.get("authoring_warnings").is_none());
    assert_eq!(desktop_authoring_warnings(&rendered.authoring).len(), 2);
}

#[test]
fn advisory_html_scan_ignores_comments_external_and_data_scripts() {
    let facts = warnings::inspect(
        r#"<!-- <button>fake</button><script>localStorage.getItem('x')</script> --><style>.x::after{content:'<input>'}</style><script src='x.js'>sessionStorage.clear()</script><script type='application/json'>localStorage.getItem('x')</script><SCRIPT type='text/javascript; charset=utf-8'>const x='<input>';localStorage . removeItem ('x');</SCRIPT>"#,
    );
    assert_eq!(
        facts.browser_storage,
        BTreeSet::from(["localStorage".into()])
    );
    assert!(!facts.has_controls);
}

#[test]
fn desktop_hints_are_pure_explicit_and_never_selected_by_model_arguments() {
    let fixture = Fixture::new();
    fs::write(fixture.execution.join("answer.html"), "<input>").unwrap();
    let mut args = fixture.args();
    args["runtime_surface"] = json!("desktop");
    let rendered = fixture.render(args).unwrap();
    assert!(
        rendered
            .tool_result
            .data
            .get("authoring_warnings")
            .is_none()
    );
    assert_eq!(desktop_authoring_warnings(&rendered.authoring).len(), 2);
    let complete = warnings::inspect(
        r#"<select></select><script>const capability='actual';send('ui/initialize');send('reverie/view-state');</script>"#,
    );
    assert!(desktop_authoring_warnings(&complete).is_empty());
    let empty = warnings::inspect(
        r#"<button></button><script>send('ui/initialize');send('reverie/view-state');send({capability:''});</script>"#,
    );
    assert_eq!(desktop_authoring_warnings(&empty).len(), 1);
}
