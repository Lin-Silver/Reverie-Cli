use super::*;
use reverie_protocol::PreparePluginRequest;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture {
    _directory: tempfile::TempDir,
    app: PathBuf,
    project: PathBuf,
    source: PathBuf,
    store: PluginStore,
    initial: Value,
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn quiet() -> UpdateNotify {
    Arc::new(|_| {})
}

impl Fixture {
    async fn new() -> Self {
        let base = std::env::var_os("REVERIE_PLUGIN_RUNTIME_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join(".runtime/plugin-updates")
            });
        fs::create_dir_all(&base).unwrap();
        let directory = tempfile::tempdir_in(base).unwrap();
        let app = directory.path().join("app");
        let project = directory.path().join("project");
        let source = directory.path().join("source");
        for path in [&app, &project, &source.join("skills/sample")] {
            fs::create_dir_all(path).unwrap();
        }
        git(&source, &["init", "--initial-branch=main"]);
        let store = PluginStore::new(&app).unwrap();
        let mut fixture = Self {
            _directory: directory,
            app,
            project,
            source,
            store,
            initial: Value::Null,
        };
        fixture.commit("VERSION_ONE", "read");
        fixture.initial = fixture
            .store
            .prepare(
                &fixture.app,
                PreparePluginRequest {
                    source: serde_json::from_value(json!({"kind":"git","location":fixture.source}))
                        .unwrap(),
                    plugin_id: None,
                    operation_id: None,
                    expected_revision: None,
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let first = &fixture.initial;
        fixture.store.activate(serde_json::from_value(json!({"plugin_id":first["plugin_id"],"candidate_sha256":first["candidate"]["sha256"]})).unwrap()).unwrap();
        fixture.store.control("setPluginTrust",serde_json::from_value(json!({"pluginId":first["plugin_id"],"trusted":true,"candidate_sha256":first["candidate"]["sha256"],"approval_profile_sha256":first["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
        fixture.store.control("setPluginEnabled",serde_json::from_value(json!({"pluginId":first["plugin_id"],"projectRoot":fixture.project,"enabled":true})).unwrap()).unwrap();
        fixture
    }
    fn commit(&self, body: &str, permission: &str) {
        fs::write(
            self.source.join("plugin.json"),
            serde_json::to_vec(
                &json!({"name":"auto-update-fixture","license":"MIT","permissions":[permission]}),
            )
            .unwrap(),
        )
        .unwrap();
        fs::write(self.source.join("LICENSE"), "MIT first-party fixture.\n").unwrap();
        fs::write(
            self.source.join("skills/sample/SKILL.md"),
            format!("---\nname: sample\ndescription: fixture\n---\n{body}\n"),
        )
        .unwrap();
        git(&self.source, &["add", "."]);
        git(
            &self.source,
            &[
                "-c",
                "user.name=Reverie fixture",
                "-c",
                "user.email=fixture@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                body,
            ],
        );
    }
    fn active(&self) -> String {
        self.store.state(Some(&self.project)).unwrap().records[0]
            .active_sha256
            .clone()
    }
    async fn check(&self, health: &UpdateHealth, cancel: &CancellationToken) -> Value {
        self.store
            .check_updates(&self.app, &self.project, health, &quiet(), cancel)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn automatic_update_checks_preserve_corrupt_active_content_and_registry_bytes() {
    let fixture = Fixture::new().await;
    let id = fixture.initial["plugin_id"].as_str().unwrap();
    let hash = fixture.active();
    let file = fixture
        .store
        .root()
        .join("versions")
        .join(id)
        .join(&hash)
        .join("package/skills/sample/SKILL.md");
    fs::write(&file, b"CORRUPT_CURRENT").unwrap();
    let registry = fixture.store.root().join("active.json");
    let before = fs::read(&registry).unwrap();
    let called = Arc::new(AtomicUsize::new(0));
    let observed = called.clone();
    let health: UpdateHealth = Arc::new(move |_, _| {
        observed.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Ok(())))
    });
    let result = fixture.check(&health, &CancellationToken::new()).await;
    assert_eq!(result["checks"][0]["status"], "failed", "{result}");
    assert!(
        result["checks"][0]["error"]
            .as_str()
            .unwrap()
            .contains("no longer matches its verified content"),
        "{result}"
    );
    assert_eq!(called.load(Ordering::SeqCst), 0);
    assert_eq!(
        fs::read(&registry).unwrap(),
        before,
        "An automatic check must not rewrite activation metadata when current content is corrupt."
    );
    assert_eq!(fs::read(&file).unwrap(), b"CORRUPT_CURRENT");
    assert_eq!(fixture.active(), hash);
}

#[tokio::test]
async fn refresh_checks_verified_git_and_only_activates_after_successful_health() {
    let fixture = Fixture::new().await;
    let old = fixture.active();
    let lease = fixture
        .store
        .leases(&fixture.project, &|| false)
        .unwrap()
        .pop()
        .unwrap();
    fixture.commit("VERSION_TWO", "read");
    let count = Arc::new(AtomicUsize::new(0));
    let capture = count.clone();
    let store = fixture.store.clone();
    let project = fixture.project.clone();
    let expected_old = old.clone();
    let health: UpdateHealth = Arc::new(move |owner, _cancel| {
        assert_eq!(
            store.state(Some(&project)).unwrap().records[0].active_sha256,
            expected_old
        );
        assert!(
            owner
                .text("skills/sample/SKILL.md")
                .unwrap()
                .contains("VERSION_TWO")
        );
        capture.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    });
    let result = fixture.check(&health, &CancellationToken::new()).await;
    assert_eq!(result["checks"][0]["status"], "activated");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_ne!(fixture.active(), old);
    assert!(
        lease
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("VERSION_ONE")
    );
    assert_eq!(
        fixture.check(&health, &CancellationToken::new()).await["checks"][0]["status"],
        "unchanged"
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn changed_profile_and_unverified_directory_never_start_candidate_health() {
    let fixture = Fixture::new().await;
    let old = fixture.active();
    let health: UpdateHealth = Arc::new(|_, _| panic!("Unapproved candidate must not execute."));
    fixture.commit("EXPANDED_PERMISSION", "write");
    assert_eq!(
        fixture.check(&health, &CancellationToken::new()).await["checks"][0]["status"],
        "awaiting_approval"
    );
    assert_eq!(fixture.active(), old);
    let candidate = fixture
        .store
        .prepare(
            &fixture.app,
            PreparePluginRequest {
                source: serde_json::from_value(
                    json!({"kind":"directory","location":fixture.source}),
                )
                .unwrap(),
                plugin_id: None,
                operation_id: None,
                expected_revision: None,
            },
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        candidate["candidate"]["approval_required"]
            .as_bool()
            .unwrap()
    );
    let id = &candidate["plugin_id"];
    fixture.store.activate(serde_json::from_value(json!({"plugin_id":id,"candidate_sha256":candidate["candidate"]["sha256"],"approved_sha256":candidate["candidate"]["sha256"]})).unwrap()).unwrap();
    fixture.store.control("setPluginTrust",serde_json::from_value(json!({"pluginId":id,"trusted":true,"candidate_sha256":candidate["candidate"]["sha256"],"approval_profile_sha256":candidate["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
    fixture
        .store
        .control(
            "setPluginEnabled",
            serde_json::from_value(
                json!({"pluginId":id,"projectRoot":fixture.project,"enabled":true}),
            )
            .unwrap(),
        )
        .unwrap();
    fixture.commit("UNVERIFIED_CONTENT", "write");
    let result = fixture.check(&health, &CancellationToken::new()).await;
    assert!(
        result["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["status"] == "awaiting_approval")
    );
}

#[tokio::test]
async fn failed_health_preserves_active_and_cancel_or_revision_change_prevent_commit() {
    let fixture = Fixture::new().await;
    let old = fixture.active();
    fixture.commit("VERSION_TWO", "read");
    let failure: UpdateHealth =
        Arc::new(|_, _| Box::pin(async { Err("Controlled handshake failed.".into()) }));
    let result = fixture.check(&failure, &CancellationToken::new()).await;
    assert_eq!(result["checks"][0]["status"], "failed");
    assert_eq!(result["checks"][0]["previous_retained"], true);
    assert_eq!(fixture.active(), old);
    let cancel = CancellationToken::new();
    let cancelled = cancel.clone();
    let health: UpdateHealth = Arc::new(move |_, _| {
        cancelled.cancel();
        Box::pin(async { Ok(()) })
    });
    assert_eq!(
        fixture.check(&health, &cancel).await["checks"][0]["status"],
        "cancelled_before_activation"
    );
    assert_eq!(fixture.active(), old);
    let store = fixture.store.clone();
    let id = fixture.initial["plugin_id"].clone();
    let health: UpdateHealth = Arc::new(move |_, _| {
        store
            .control(
                "setPluginAutoUpdate",
                serde_json::from_value(json!({"pluginId":id,"auto_update":false})).unwrap(),
            )
            .unwrap();
        Box::pin(async { Ok(()) })
    });
    let result = fixture.check(&health, &CancellationToken::new()).await;
    assert_eq!(result["checks"][0]["status"], "failed");
    assert_eq!(fixture.active(), old);
    assert!(
        fixture.check(&failure, &CancellationToken::new()).await["checks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn disabled_project_and_overlapping_checks_do_not_launch() {
    let fixture = Fixture::new().await;
    fixture.commit("VERSION_TWO", "read");
    fixture.store.control("setPluginEnabled",serde_json::from_value(json!({"pluginId":fixture.initial["plugin_id"],"projectRoot":fixture.project,"enabled":false})).unwrap()).unwrap();
    let health: UpdateHealth = Arc::new(|_, _| panic!("Disabled project must not execute."));
    assert_eq!(
        fixture.check(&health, &CancellationToken::new()).await["checks"][0]["status"],
        "awaiting_project_enable"
    );
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(fixture.store.root().join("auto-update.lock"))
        .unwrap();
    lock.lock().unwrap();
    let overlapping = fixture.check(&health, &CancellationToken::new()).await;
    assert_eq!(overlapping["status"], "already_checking");
    assert_eq!(
        overlapping["plugins"]["records"][0]["id"],
        fixture.initial["plugin_id"]
    );
}

#[tokio::test]
async fn stop_after_activation_preserves_the_committed_result() {
    let fixture = Fixture::new().await;
    let old = fixture.active();
    fixture.commit("VERSION_TWO", "read");
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    let notify: UpdateNotify = Arc::new(move |event| {
        if event["status"] == "activated" {
            stopped.cancel();
        }
    });
    let health: UpdateHealth = Arc::new(|_, _| Box::pin(async { Ok(()) }));
    let result = fixture
        .store
        .check_updates(&fixture.app, &fixture.project, &health, &notify, &cancel)
        .await
        .unwrap();
    assert!(cancel.is_cancelled());
    assert_eq!(result["checks"][0]["status"], "activated");
    assert_ne!(fixture.active(), old);
}

#[tokio::test]
async fn changed_runtime_registration_keeps_candidate_waiting_for_review() {
    let fixture = Fixture::new().await;
    let old = fixture.active();
    fixture.commit("VERSION_TWO", "read");
    let health: UpdateHealth =
        Arc::new(|_, _| Box::pin(async { Err(HealthReviewRequired.into()) }));
    let result = fixture.check(&health, &CancellationToken::new()).await;
    assert_eq!(result["checks"][0]["status"], "awaiting_approval");
    assert!(
        result["checks"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("connection targets")
    );
    assert_ne!(result["checks"][0]["candidate_sha256"], old);
    assert_eq!(fixture.active(), old);
}
