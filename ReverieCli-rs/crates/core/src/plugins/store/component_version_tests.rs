use super::*;
use reverie_protocol::{PluginSourceKind, PluginSourceRequest, PreparePluginRequest};
use std::cell::Cell;
use tokio_util::sync::CancellationToken;

struct Fixture {
    directory: tempfile::TempDir,
    app: PathBuf,
    source: PathBuf,
    project: PathBuf,
    store: PluginStore,
    first: Value,
}

impl Fixture {
    async fn new() -> Self {
        let root = std::env::current_dir()
            .unwrap()
            .join(".runtime/component-version-tests");
        fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let app = directory.path().join("app");
        let source = directory.path().join("source");
        let project = directory.path().join("project");
        fs::create_dir_all(&project).unwrap();
        let store = PluginStore::new(&app).unwrap();
        let mut fixture = Self {
            directory,
            app,
            source,
            project,
            store,
            first: Value::Null,
        };
        fixture.first = fixture
            .prepare("original fixed command 中文😀", "read", None)
            .await;
        fixture.activate(&fixture.first, None);
        fixture.control(
            "setPluginTrust",
            json!({"pluginId":fixture.id(),"trusted":true,
            "candidate_sha256":fixture.hash(),"approval_profile_sha256":fixture.profile()}),
        );
        fixture.control(
            "setPluginEnabled",
            json!({"pluginId":fixture.id(),"enabled":true}),
        );
        fixture
    }

    fn id(&self) -> &str {
        self.first["plugin_id"].as_str().unwrap()
    }
    fn hash(&self) -> &str {
        self.first["candidate"]["sha256"].as_str().unwrap()
    }
    fn profile(&self) -> &str {
        self.first["candidate"]["approval_profile_sha256"]
            .as_str()
            .unwrap()
    }
    fn acquire(&self) -> Result<Arc<PluginLease>> {
        self.store.lease_component_version(
            &self.project,
            self.id(),
            self.hash(),
            self.profile(),
            &|| false,
        )
    }
    fn lock_file(&self) -> fs::File {
        fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(
                package::managed_directory(&self.store.root, "leases")
                    .unwrap()
                    .join(format!("{}-{}.lock", self.id(), self.hash())),
            )
            .unwrap()
    }
    fn control(&self, action: &str, payload: Value) {
        self.store
            .control(action, serde_json::from_value(payload).unwrap())
            .unwrap();
    }
    fn activate(&self, candidate: &Value, profile: Option<String>) {
        self.store
            .activate(ActivatePluginRequest {
                plugin_id: candidate["plugin_id"].as_str().unwrap().into(),
                candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
                approved_sha256: Some(candidate["candidate"]["sha256"].as_str().unwrap().into()),
                approved_profile_sha256: profile,
                expected_revision: None,
            })
            .unwrap();
    }
    async fn prepare(&self, body: &str, permission: &str, id: Option<&str>) -> Value {
        fs::create_dir_all(self.source.join("commands")).unwrap();
        fs::write(
            self.source.join("LICENSE"),
            "MIT; first-party fixed-version fixture.\n",
        )
        .unwrap();
        fs::write(
            self.source.join("plugin.json"),
            serde_json::to_vec(&json!({"name":"fixed-version-fixture",
            "version":"1.0.0","license":"MIT","permissions":[permission]}))
            .unwrap(),
        )
        .unwrap();
        fs::write(self.source.join("commands/sample.md"), format!("---\nname: sample\ndescription: fixed version fixture\nallowed-tools: []\n---\n{body}\n")).unwrap();
        self.store
            .prepare(
                &self.app,
                PreparePluginRequest {
                    source: PluginSourceRequest {
                        kind: PluginSourceKind::Directory,
                        location: Some(self.source.to_string_lossy().into()),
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
}

#[tokio::test]
async fn exact_component_version_reacquires_current_with_real_shared_lock_and_original_bytes() {
    let fixture = Fixture::new().await;
    let registry = fixture.store.root.join("active.json");
    let before = fs::read(&registry).unwrap();
    let lease = fixture.acquire().unwrap();
    assert_eq!(lease.sha256(), fixture.hash());
    assert_eq!(lease.approval_profile_sha256(), fixture.profile());
    assert_eq!(
        lease.root,
        fixture
            .store
            .version_root(fixture.id(), fixture.hash())
            .unwrap()
            .join("package")
    );
    assert_eq!(lease.application_root, fixture.store.app);
    assert!(
        lease
            .text("commands/sample.md")
            .unwrap()
            .contains("original fixed command")
    );
    let lock = fixture.lock_file();
    assert!(
        lock.try_lock().is_err(),
        "The returned exact lease must hold the existing shared file lock."
    );
    drop(lease);
    lock.try_lock().unwrap();
    assert_eq!(fs::read(registry).unwrap(), before);
}

#[tokio::test]
async fn exact_component_version_cold_store_keeps_old_registered_source_after_same_profile_update()
{
    let fixture = Fixture::new().await;
    let next = fixture
        .prepare("new current command", "read", Some(fixture.id()))
        .await;
    assert_eq!(
        next["candidate"]["approval_profile_sha256"],
        fixture.profile()
    );
    fixture.activate(&next, None);
    let cold = PluginStore::new(&fixture.app).unwrap();
    let old = cold
        .lease_component_version(
            &fixture.project,
            fixture.id(),
            fixture.hash(),
            fixture.profile(),
            &|| false,
        )
        .unwrap();
    assert_eq!(old.sha256(), fixture.hash());
    assert_eq!(old.approval_profile_sha256(), fixture.profile());
    assert!(
        old.text("commands/sample.md")
            .unwrap()
            .contains("original fixed command")
    );
    let current = cold.leases(&fixture.project, &|| false).unwrap();
    assert_eq!(
        current[0].sha256(),
        next["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(
        current[0]
            .text("commands/sample.md")
            .unwrap()
            .contains("new current command")
    );
}

#[tokio::test]
async fn exact_component_version_refuses_revoked_or_unregistered_source_without_latest_fallback() {
    for mode in [
        "global",
        "project",
        "trust",
        "remove",
        "no-current",
        "unregistered",
    ] {
        let fixture = Fixture::new().await;
        let next = fixture
            .prepare("other current command", "read", Some(fixture.id()))
            .await;
        fixture.activate(&next, None);
        match mode {
            "global" => fixture.control(
                "setPluginEnabled",
                json!({"pluginId":fixture.id(),"enabled":false}),
            ),
            "project" => fixture.control(
                "setPluginEnabled",
                json!({"pluginId":fixture.id(),"enabled":false,"projectRoot":fixture.project}),
            ),
            "trust" => fixture.control(
                "setPluginTrust",
                json!({"pluginId":fixture.id(),"trusted":false}),
            ),
            "remove" => fixture.control(
                "removePlugin",
                json!({"pluginId":fixture.id(),"confirmed":true}),
            ),
            _ => fixture
                .store
                .change(None, &|| false, |registry| {
                    let installed = registry.plugins.get_mut(fixture.id()).unwrap();
                    if mode == "no-current" {
                        installed.current = None;
                    } else {
                        installed.previous = None;
                        installed.versions.remove(fixture.hash());
                    }
                    Ok(())
                })
                .unwrap(),
        }
        assert!(fixture.acquire().is_err(), "{mode}");
        assert!(
            fixture
                .store
                .version_root(fixture.id(), fixture.hash())
                .unwrap()
                .join("package")
                .is_dir()
        );
    }
}

#[tokio::test]
async fn exact_component_version_uses_existing_effective_project_override() {
    let fixture = Fixture::new().await;
    fixture.control(
        "setPluginEnabled",
        json!({"pluginId":fixture.id(),"enabled":false}),
    );
    fixture.control(
        "setPluginEnabled",
        json!({"pluginId":fixture.id(),"enabled":true,"projectRoot":fixture.project}),
    );
    fixture.acquire().unwrap();
    let other = fixture.directory.path().join("other-project");
    fs::create_dir(&other).unwrap();
    assert!(
        fixture
            .store
            .lease_component_version(
                &other,
                fixture.id(),
                fixture.hash(),
                fixture.profile(),
                &|| false
            )
            .is_err()
    );
}

#[tokio::test]
async fn exact_component_version_refuses_wrong_or_changed_approved_profile() {
    let fixture = Fixture::new().await;
    assert!(
        fixture
            .store
            .lease_component_version(
                &fixture.project,
                fixture.id(),
                fixture.hash(),
                &"0".repeat(64),
                &|| false
            )
            .is_err()
    );
    let next = fixture
        .prepare("different profile", "write", Some(fixture.id()))
        .await;
    let profile = next["candidate"]["approval_profile_sha256"]
        .as_str()
        .unwrap();
    assert_ne!(profile, fixture.profile());
    fixture.activate(&next, Some(profile.into()));
    assert!(fixture.acquire().is_err());
    assert!(
        fixture
            .store
            .lease_component_version(
                &fixture.project,
                fixture.id(),
                fixture.hash(),
                profile,
                &|| false
            )
            .is_err(),
        "The expected current profile must not rewrite the old version's actual profile."
    );
}

#[tokio::test]
async fn exact_component_version_refuses_descriptor_package_and_manifest_changes() {
    for target in [
        "version.json",
        "package/commands/sample.md",
        "package/plugin.json",
    ] {
        let fixture = Fixture::new().await;
        let path = fixture
            .store
            .version_root(fixture.id(), fixture.hash())
            .unwrap()
            .join(target);
        let before = fs::read(&path).unwrap();
        let mut changed = before.clone();
        changed.push(b' ');
        fs::write(&path, changed).unwrap();
        assert!(fixture.acquire().is_err(), "{target}");
        fs::write(&path, before).unwrap();
        fixture.acquire().unwrap();
    }
}

#[tokio::test]
async fn exact_component_version_refuses_foreign_application_and_invalid_identity() {
    let fixture = Fixture::new().await;
    let other = PluginStore::new(&fixture.directory.path().join("other-app")).unwrap();
    assert!(
        other
            .lease_component_version(
                &fixture.project,
                fixture.id(),
                fixture.hash(),
                fixture.profile(),
                &|| false
            )
            .is_err()
    );
    for (id, hash, profile) in [
        ("../foreign", fixture.hash(), fixture.profile()),
        (fixture.id(), "../latest", fixture.profile()),
        (fixture.id(), fixture.hash(), "../profile"),
    ] {
        assert!(
            fixture
                .store
                .lease_component_version(&fixture.project, id, hash, profile, &|| false)
                .is_err()
        );
    }
}

#[tokio::test]
async fn exact_component_version_refuses_exclusive_lock_and_releases_cancelled_acquisition() {
    let fixture = Fixture::new().await;
    let lock = fixture.lock_file();
    lock.try_lock().unwrap();
    assert!(fixture.acquire().is_err());
    drop(lock);
    assert!(
        fixture
            .store
            .lease_component_version(
                &fixture.project,
                fixture.id(),
                fixture.hash(),
                fixture.profile(),
                &|| true
            )
            .is_err()
    );
    let calls = Cell::new(0);
    assert!(
        fixture
            .store
            .lease_component_version(
                &fixture.project,
                fixture.id(),
                fixture.hash(),
                fixture.profile(),
                &|| {
                    calls.set(calls.get() + 1);
                    calls.get() >= 2
                }
            )
            .is_err()
    );
    assert!(calls.get() >= 2);
    let lock = fixture.lock_file();
    lock.try_lock().unwrap();
    drop(lock);
    fixture.acquire().unwrap();
}

#[tokio::test]
async fn exact_component_version_rechecks_revocation_during_original_content_verification() {
    let fixture = Fixture::new().await;
    let calls = Cell::new(0);
    let result = fixture.store.lease_component_version(
        &fixture.project,
        fixture.id(),
        fixture.hash(),
        fixture.profile(),
        &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 3 {
                fixture.control(
                    "setPluginEnabled",
                    json!({"pluginId":fixture.id(),"enabled":false,"projectRoot":fixture.project}),
                );
            }
            false
        },
    );
    assert!(calls.get() >= 3);
    assert!(result.is_err());
    let lock = fixture.lock_file();
    lock.try_lock().unwrap();
}

#[tokio::test]
async fn exact_component_version_rejects_descriptor_rebinding_after_capture() {
    let fixture = Fixture::new().await;
    let descriptor = fixture
        .store
        .version_root(fixture.id(), fixture.hash())
        .unwrap()
        .join("version.json");
    let original = fs::read(&descriptor).unwrap();
    let mut changed = original.clone();
    changed.push(b' ');
    let calls = Cell::new(0);
    let result = fixture.store.lease_component_version(
        &fixture.project,
        fixture.id(),
        fixture.hash(),
        fixture.profile(),
        &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                fs::write(&descriptor, &changed).unwrap();
                fixture
                    .store
                    .change(None, &|| false, |registry| {
                        registry
                            .plugins
                            .get_mut(fixture.id())
                            .unwrap()
                            .versions
                            .insert(fixture.hash().into(), package::digest(&changed));
                        Ok(())
                    })
                    .unwrap();
            }
            false
        },
    );
    assert!(calls.get() >= 2);
    assert!(
        result.is_err(),
        "A new registration digest cannot replace the descriptor already captured by this acquisition."
    );
    assert_eq!(
        fs::read(descriptor).unwrap(),
        changed,
        "The verifier must preserve observed bytes rather than repair them."
    );
}

#[tokio::test]
async fn exact_component_version_allows_concurrent_same_profile_activation_without_switching() {
    let fixture = Fixture::new().await;
    let next = fixture
        .prepare("concurrent replacement", "read", Some(fixture.id()))
        .await;
    let calls = Cell::new(0);
    let owner = fixture
        .store
        .lease_component_version(
            &fixture.project,
            fixture.id(),
            fixture.hash(),
            fixture.profile(),
            &|| {
                calls.set(calls.get() + 1);
                if calls.get() == 3 {
                    fixture.activate(&next, None);
                }
                false
            },
        )
        .unwrap();
    assert!(calls.get() >= 3);
    assert_eq!(owner.sha256(), fixture.hash());
    assert_eq!(owner.approval_profile_sha256(), fixture.profile());
    assert!(
        owner
            .text("commands/sample.md")
            .unwrap()
            .contains("original fixed command")
    );
    assert_eq!(
        fixture.store.leases(&fixture.project, &|| false).unwrap()[0].sha256(),
        next["candidate"]["sha256"].as_str().unwrap()
    );
}
