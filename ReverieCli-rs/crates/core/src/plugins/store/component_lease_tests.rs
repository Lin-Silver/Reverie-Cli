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
            .join(".runtime/component-lease-tests");
        fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let app = directory.path().join("app");
        let source = directory.path().join("source");
        let project = directory.path().join("project");
        fs::create_dir_all(&project).unwrap();
        write_source(&source, "original body 中文😀", "read");
        let store = PluginStore::new(&app).unwrap();
        let first = prepare(&store, &app, &source, None).await;
        activate(&store, &first, None);
        store
            .control(
                "setPluginTrust",
                control(json!({"pluginId":first["plugin_id"],"trusted":true,
                    "candidate_sha256":first["candidate"]["sha256"],
                    "approval_profile_sha256":first["candidate"]["approval_profile_sha256"]})),
            )
            .unwrap();
        store
            .control(
                "setPluginEnabled",
                control(json!({"pluginId":first["plugin_id"],"enabled":true})),
            )
            .unwrap();
        Self {
            directory,
            app,
            source,
            project,
            store,
            first,
        }
    }

    fn owner(&self) -> Arc<PluginLease> {
        let owners = self.store.leases(&self.project, &|| false).unwrap();
        assert_eq!(owners.len(), 1);
        owners.into_iter().next().unwrap()
    }

    async fn update(&self, body: &str, permission: &str) -> Value {
        write_source(&self.source, body, permission);
        prepare(
            &self.store,
            &self.app,
            &self.source,
            self.first["plugin_id"].as_str(),
        )
        .await
    }
}

fn write_source(source: &Path, body: &str, permission: &str) {
    fs::create_dir_all(source.join("skills/sample")).unwrap();
    fs::write(source.join("LICENSE"), "MIT; first-party lease fixture.\n").unwrap();
    fs::write(
        source.join("plugin.json"),
        serde_json::to_vec(&json!({"name":"component-lease-fixture","version":"1.0.0",
            "license":"MIT","permissions":[permission]}))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        source.join("skills/sample/SKILL.md"),
        format!("---\nname: sample\ndescription: lease fixture\n---\n{body}\n"),
    )
    .unwrap();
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

fn activate(store: &PluginStore, candidate: &Value, profile: Option<String>) {
    store
        .activate(ActivatePluginRequest {
            plugin_id: candidate["plugin_id"].as_str().unwrap().into(),
            candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
            approved_sha256: Some(candidate["candidate"]["sha256"].as_str().unwrap().into()),
            approved_profile_sha256: profile,
            expected_revision: None,
        })
        .unwrap();
}

fn control(value: Value) -> PluginControlRequest {
    serde_json::from_value(value).unwrap()
}

#[tokio::test]
async fn current_component_lease_verification_is_read_only_and_cancellable() {
    let fixture = Fixture::new().await;
    let owner = fixture.owner();
    let registry = fixture.store.root.join("active.json");
    let descriptor = owner.root.parent().unwrap().join("version.json");
    let before = [
        fs::read(&registry).unwrap(),
        fs::read(&descriptor).unwrap(),
        fs::read(owner.root.join("skills/sample/SKILL.md")).unwrap(),
    ];
    for _ in 0..2 {
        fixture
            .store
            .verify_component_lease(&fixture.project, &owner, &|| false)
            .unwrap();
    }
    assert!(
        fixture
            .store
            .verify_component_lease(&fixture.project, &owner, &|| true)
            .is_err()
    );
    assert_eq!(fs::read(registry).unwrap(), before[0]);
    assert_eq!(fs::read(descriptor).unwrap(), before[1]);
    assert_eq!(
        fs::read(owner.root.join("skills/sample/SKILL.md")).unwrap(),
        before[2]
    );
}

#[tokio::test]
async fn same_profile_update_keeps_the_original_component_lease_fixed() {
    let fixture = Fixture::new().await;
    let owner = fixture.owner();
    let original_hash = owner.sha256().to_owned();
    let next = fixture.update("next version body", "read").await;
    assert_eq!(
        next["candidate"]["approval_profile_sha256"],
        fixture.first["candidate"]["approval_profile_sha256"]
    );
    activate(&fixture.store, &next, None);
    fixture
        .store
        .verify_component_lease(&fixture.project, &owner, &|| false)
        .unwrap();
    let current = fixture.owner();
    assert_ne!(current.sha256(), original_hash);
    assert_eq!(owner.sha256(), original_hash);
    assert!(
        owner
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("original body")
    );
    assert!(
        current
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("next version")
    );
}

#[tokio::test]
async fn component_lease_refuses_global_project_trust_and_removal_revocation() {
    for mode in ["global", "project", "trust", "remove"] {
        let fixture = Fixture::new().await;
        let owner = fixture.owner();
        let id = &fixture.first["plugin_id"];
        let (action, payload) = match mode {
            "global" => ("setPluginEnabled", json!({"pluginId":id,"enabled":false})),
            "project" => (
                "setPluginEnabled",
                json!({"pluginId":id,"enabled":false,"projectRoot":fixture.project}),
            ),
            "trust" => ("setPluginTrust", json!({"pluginId":id,"trusted":false})),
            "remove" => ("removePlugin", json!({"pluginId":id,"confirmed":true})),
            _ => unreachable!(),
        };
        fixture.store.control(action, control(payload)).unwrap();
        assert!(
            fixture
                .store
                .verify_component_lease(&fixture.project, &owner, &|| false)
                .is_err(),
            "{mode} revocation must deny the next component call"
        );
        assert!(
            owner.root.is_dir(),
            "Revocation must not delete the held version"
        );
    }
}

#[tokio::test]
async fn component_lease_respects_existing_project_override_semantics() {
    let fixture = Fixture::new().await;
    let owner = fixture.owner();
    let id = &fixture.first["plugin_id"];
    fixture
        .store
        .control(
            "setPluginEnabled",
            control(json!({"pluginId":id,"enabled":false})),
        )
        .unwrap();
    fixture
        .store
        .control(
            "setPluginEnabled",
            control(json!({"pluginId":id,"enabled":true,"projectRoot":fixture.project})),
        )
        .unwrap();
    fixture
        .store
        .verify_component_lease(&fixture.project, &owner, &|| false)
        .unwrap();
    let other = fixture.directory.path().join("other-project");
    fs::create_dir(&other).unwrap();
    assert!(
        fixture
            .store
            .verify_component_lease(&other, &owner, &|| false)
            .is_err()
    );
}

#[tokio::test]
async fn approved_different_profile_revokes_the_previous_component_lease() {
    let fixture = Fixture::new().await;
    let owner = fixture.owner();
    let next = fixture.update("new approved profile", "write").await;
    let profile = next["candidate"]["approval_profile_sha256"]
        .as_str()
        .unwrap();
    assert_ne!(profile, owner.version.profile);
    activate(&fixture.store, &next, Some(profile.to_owned()));
    assert!(
        fixture
            .store
            .verify_component_lease(&fixture.project, &owner, &|| false)
            .is_err()
    );
    let current = fixture.owner();
    fixture
        .store
        .verify_component_lease(&fixture.project, &current, &|| false)
        .unwrap();
}

#[tokio::test]
async fn component_lease_refuses_foreign_application_and_substituted_package_root() {
    let fixture = Fixture::new().await;
    let mut owner = fixture.owner();
    let other = PluginStore::new(&fixture.directory.path().join("other-app")).unwrap();
    assert!(
        other
            .verify_component_lease(&fixture.project, &owner, &|| false)
            .is_err()
    );
    Arc::get_mut(&mut owner).unwrap().root = fixture.source.clone();
    assert!(
        fixture
            .store
            .verify_component_lease(&fixture.project, &owner, &|| false)
            .is_err()
    );
}

#[tokio::test]
async fn component_lease_refuses_descriptor_and_original_package_byte_changes() {
    for descriptor in [false, true] {
        let fixture = Fixture::new().await;
        let owner = fixture.owner();
        let target = if descriptor {
            owner.root.parent().unwrap().join("version.json")
        } else {
            owner.root.join("skills/sample/SKILL.md")
        };
        let original = fs::read(&target).unwrap();
        let mut altered = original.clone();
        altered.push(b' ');
        fs::write(&target, altered).unwrap();
        assert!(
            fixture
                .store
                .verify_component_lease(&fixture.project, &owner, &|| false)
                .is_err()
        );
        fs::write(target, original).unwrap();
        fixture
            .store
            .verify_component_lease(&fixture.project, &owner, &|| false)
            .unwrap();
    }
}

#[tokio::test]
async fn component_lease_refuses_unregistered_version_and_rebound_descriptor_digest() {
    for rebind in [false, true] {
        let fixture = Fixture::new().await;
        let owner = fixture.owner();
        let next = fixture.update("current body", "read").await;
        activate(&fixture.store, &next, None);
        if rebind {
            let descriptor = owner.root.parent().unwrap().join("version.json");
            let mut bytes = fs::read(&descriptor).unwrap();
            bytes.push(b' ');
            fs::write(descriptor, &bytes).unwrap();
            fixture
                .store
                .change(None, &|| false, |registry| {
                    registry
                        .plugins
                        .get_mut(&owner.id)
                        .unwrap()
                        .versions
                        .insert(owner.sha256().into(), package::digest(&bytes));
                    Ok(())
                })
                .unwrap();
        } else {
            fixture
                .store
                .change(None, &|| false, |registry| {
                    let installed = registry.plugins.get_mut(&owner.id).unwrap();
                    installed.previous = None;
                    installed.versions.remove(owner.sha256());
                    Ok(())
                })
                .unwrap();
        }
        assert!(
            fixture
                .store
                .verify_component_lease(&fixture.project, &owner, &|| false)
                .is_err()
        );
    }
}

#[tokio::test]
async fn concurrent_same_profile_activation_keeps_the_held_component_version() {
    let fixture = Fixture::new().await;
    let owner = fixture.owner();
    let next = fixture.update("concurrent update body", "read").await;
    assert_eq!(
        next["candidate"]["approval_profile_sha256"],
        fixture.first["candidate"]["approval_profile_sha256"]
    );
    let calls = Cell::new(0);
    fixture
        .store
        .verify_component_lease(&fixture.project, &owner, &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                activate(&fixture.store, &next, None);
            }
            false
        })
        .unwrap();
    assert!(calls.get() >= 2);
    assert_eq!(
        owner.sha256(),
        fixture.first["candidate"]["sha256"].as_str().unwrap()
    );
    assert_ne!(fixture.owner().sha256(), owner.sha256());
    assert!(
        owner
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("original body")
    );
}

#[tokio::test]
async fn component_lease_rechecks_revocation_after_content_verification() {
    let fixture = Fixture::new().await;
    let owner = fixture.owner();
    let calls = Cell::new(0);
    let result = fixture
        .store
        .verify_component_lease(&fixture.project, &owner, &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                fixture.store.control(
                "setPluginEnabled",
                control(json!({"pluginId":owner.id,"enabled":false,"projectRoot":fixture.project})),
            ).unwrap();
            }
            false
        });
    assert!(
        calls.get() >= 2,
        "The actual package verifier must reach the revocation point"
    );
    assert!(
        result.is_err(),
        "A changed registry must not authorize a stale component check"
    );
}
