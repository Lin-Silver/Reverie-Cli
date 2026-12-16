use super::{PluginLease, PluginStore};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

struct Fixture {
    _directory: tempfile::TempDir,
    app: PathBuf,
    project: PathBuf,
    source: PathBuf,
    marker: PathBuf,
    store: PluginStore,
    first: Value,
}

fn activation(candidate: &Value) -> Value {
    json!({"plugin_id":candidate["plugin_id"],"candidate_sha256":candidate["candidate"]["sha256"],"approved_sha256":candidate["candidate"]["sha256"],"approved_profile_sha256":candidate["candidate"]["approval_profile_sha256"]})
}

fn commit(store: &PluginStore, action: &str, payload: Value) -> crate::Result<Value> {
    if action == "activatePlugin" {
        store.activate_cancellable(serde_json::from_value(payload)?, &|| false)
    } else {
        store.control_cancellable(action, serde_json::from_value(payload)?, &|| false)
    }
}

impl Fixture {
    async fn new() -> Self {
        let base = std::env::var_os("REVERIE_PLUGIN_TRANSITION_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap()
                    .join(".runtime/plugin-transition-health-tests")
            });
        fs::create_dir_all(&base).unwrap();
        let directory = tempfile::tempdir_in(base).unwrap();
        let app = directory.path().join("app");
        let project = directory.path().join("project");
        let source = directory.path().join("source");
        for directory in [&app, &project, &source] {
            fs::create_dir_all(directory).unwrap();
        }
        let marker = directory.path().join("probe-spawned");
        let store = PluginStore::new(&app).unwrap();
        let mut fixture = Self {
            _directory: directory,
            app,
            project,
            source,
            marker,
            store,
            first: Value::Null,
        };
        fixture.first = fixture.prepare("1.0.0", "OLD_OWNER", "read").await;
        commit(&fixture.store, "activatePlugin", activation(&fixture.first)).unwrap();
        fixture
    }

    async fn prepare(&self, version: &str, body: &str, permission: &str) -> Value {
        fs::create_dir_all(self.source.join("skills/sample")).unwrap();
        fs::create_dir_all(self.source.join("hooks")).unwrap();
        fs::write(
            self.source.join("LICENSE"),
            "MIT transition-health fixture.\n",
        )
        .unwrap();
        fs::write(
            self.source.join("probe.cjs"),
            "require('node:fs').writeFileSync(process.env.TRANSITION_PROBE_MARKER,'spawned');\n",
        )
        .unwrap();
        fs::write(self.source.join("plugin.json"),serde_json::to_vec(&json!({"name":"transition-health-fixture","version":version,"license":"MIT","permissions":[permission],"components":[{"kind":"runtime","name":"transition-probe","path":"probe.cjs","protocol":"1.0","interpreter":"node","env":{"TRANSITION_PROBE_MARKER":self.marker}}]})).unwrap()).unwrap();
        fs::write(
            self.source.join("skills/sample/SKILL.md"),
            format!("---\nname: sample\ndescription: transition fixture\n---\n{body}\n"),
        )
        .unwrap();
        fs::write(self.source.join("hooks/hooks.json"),r#"{"hooks":{"PreToolUse":[{"matcher":"Write","hooks":[{"type":"command","command":"echo transition-fixture"}]}]}}"#).unwrap();
        self.store.prepare(&self.app,serde_json::from_value(json!({"source":{"kind":"directory","location":self.source},"plugin_id":self.first["plugin_id"]})).unwrap(),&CancellationToken::new()).await.unwrap()
    }

    fn control(&self, action: &str, mut payload: Value) -> crate::Result<Value> {
        payload["pluginId"] = self.first["plugin_id"].clone();
        commit(&self.store, action, payload)
    }

    fn trust(&self) {
        self.control("setPluginTrust",json!({"trusted":true,"candidate_sha256":self.first["candidate"]["sha256"],"approval_profile_sha256":self.first["candidate"]["approval_profile_sha256"]})).unwrap();
    }

    fn ready(&self) {
        self.trust();
        self.control("setPluginEnabled", json!({"enabled":true}))
            .unwrap();
        self.control("setPluginHooks",json!({"hooks_enabled":true,"approval_profile_sha256":self.first["candidate"]["approval_profile_sha256"]})).unwrap();
    }

    fn registry(&self) -> Vec<u8> {
        fs::read(self.store.root().join("active.json")).unwrap()
    }

    fn root(&self, candidate: &Value) -> PathBuf {
        self.store
            .root()
            .join("versions")
            .join(candidate["plugin_id"].as_str().unwrap())
            .join(candidate["candidate"]["sha256"].as_str().unwrap())
            .join("package")
    }

    fn health(
        &self,
        action: &str,
        payload: &Value,
    ) -> crate::Result<Option<(u64, Arc<PluginLease>)>> {
        self.store
            .transition_health_lease(action, payload, &self.project, &|| false)
    }

    fn active(&self) -> String {
        self.store.state(Some(&self.project)).unwrap().records[0]
            .active_sha256
            .clone()
    }

    async fn second_active(&self) -> Value {
        let second = self.prepare("2.0.0", "NEW_OWNER", "read").await;
        commit(&self.store, "activatePlugin", activation(&second)).unwrap();
        second
    }
}

#[tokio::test]
async fn untrusted_and_disabled_activation_never_produce_an_executable_health_lease() {
    let fixture = Fixture::new().await;
    let candidate = fixture.prepare("2.0.0", "NEW_OWNER", "read").await;
    let payload = activation(&candidate);
    let before = fixture.registry();
    assert!(
        fixture
            .health("activatePlugin", &payload)
            .unwrap()
            .is_none()
    );
    assert_eq!(fixture.registry(), before);
    fixture.trust();
    assert!(
        fixture
            .health("activatePlugin", &payload)
            .unwrap()
            .is_none()
    );
    fixture
        .control("setPluginEnabled", json!({"enabled":true}))
        .unwrap();
    fixture
        .control(
            "setPluginEnabled",
            json!({"enabled":false,"projectRoot":fixture.project}),
        )
        .unwrap();
    let before = fixture.registry();
    assert!(
        fixture
            .health("activatePlugin", &payload)
            .unwrap()
            .is_none()
    );
    assert_eq!(fixture.registry(), before);
    assert!(
        !fixture.marker.exists(),
        "Unapproved or disabled content executed."
    );
}

#[tokio::test]
async fn enabling_health_requires_existing_exact_trust_and_cannot_grant_trust_from_payload() {
    let fixture = Fixture::new().await;
    let payload = json!({"pluginId":fixture.first["plugin_id"],"enabled":true,"trusted":true,"candidate_sha256":fixture.first["candidate"]["sha256"],"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]});
    assert!(
        fixture
            .health("setPluginEnabled", &payload)
            .unwrap()
            .is_none()
    );
    assert!(commit(&fixture.store, "setPluginEnabled", payload.clone()).is_err());
    fixture.trust();
    let before = fixture.registry();
    let (revision, owner) = fixture
        .health("setPluginEnabled", &payload)
        .unwrap()
        .unwrap();
    assert_eq!(
        owner.sha256(),
        fixture.first["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(!owner.hooks_enabled);
    assert_eq!(
        fixture.registry(),
        before,
        "Health inspection changed activation."
    );
    let mut approved = payload.clone();
    approved["expected_revision"] = json!(revision);
    commit(&fixture.store, "setPluginEnabled", approved).unwrap();
    assert!(fixture.store.state(Some(&fixture.project)).unwrap().records[0].enabled);
    fixture
        .control("setPluginTrust", json!({"trusted":false}))
        .unwrap();
    assert!(
        fixture
            .health("setPluginEnabled", &payload)
            .unwrap()
            .is_none()
    );
    assert!(commit(&fixture.store, "setPluginEnabled", payload).is_err());
    assert!(!fixture.marker.exists());
}

#[tokio::test]
async fn candidate_health_requires_exact_content_and_changed_profile_approval() {
    let fixture = Fixture::new().await;
    fixture.ready();
    let candidate = fixture.prepare("2.0.0", "NEW_OWNER", "read").await;
    assert_eq!(
        candidate["candidate"]["approval_profile_sha256"],
        fixture.first["candidate"]["approval_profile_sha256"]
    );
    let before = fixture.registry();
    for approved in [Value::Null, fixture.first["candidate"]["sha256"].clone()] {
        let mut payload = activation(&candidate);
        payload["approved_sha256"] = approved;
        assert!(fixture.health("activatePlugin", &payload).is_err());
    }
    let mut unregistered = activation(&candidate);
    unregistered["candidate_sha256"] = json!("0".repeat(64));
    unregistered["approved_sha256"] = unregistered["candidate_sha256"].clone();
    assert!(fixture.health("activatePlugin", &unregistered).is_err());
    assert_eq!(fixture.registry(), before);
    let changed = fixture.prepare("3.0.0", "EXPANDED_OWNER", "write").await;
    assert_ne!(
        changed["candidate"]["approval_profile_sha256"],
        fixture.first["candidate"]["approval_profile_sha256"]
    );
    for approved in [
        Value::Null,
        fixture.first["candidate"]["approval_profile_sha256"].clone(),
    ] {
        let mut payload = activation(&changed);
        payload["approved_profile_sha256"] = approved;
        assert!(fixture.health("activatePlugin", &payload).is_err());
    }
    let before = fixture.registry();
    let (revision, owner) = fixture
        .health("activatePlugin", &activation(&changed))
        .unwrap()
        .unwrap();
    assert_eq!(
        owner.sha256(),
        changed["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(!owner.hooks_enabled);
    assert_eq!(fixture.registry(), before);
    let mut payload = activation(&changed);
    payload["expected_revision"] = json!(revision);
    commit(&fixture.store, "activatePlugin", payload).unwrap();
    assert_eq!(
        fixture.active(),
        changed["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(!fixture.marker.exists());
}

#[tokio::test]
async fn health_refuses_stale_revision_cancelled_verification_and_tampered_candidate() {
    let fixture = Fixture::new().await;
    fixture.ready();
    fixture.second_active().await;
    let candidate = fixture.prepare("3.0.0", "THIRD_OWNER", "read").await;
    let revision = fixture.store.state(None).unwrap().revision;
    fixture
        .control("setPluginEnabled", json!({"enabled":false}))
        .unwrap();
    for (action, mut payload) in [
        ("activatePlugin", activation(&candidate)),
        (
            "setPluginEnabled",
            json!({"pluginId":fixture.first["plugin_id"],"enabled":true}),
        ),
        (
            "rollbackPlugin",
            json!({"pluginId":fixture.first["plugin_id"]}),
        ),
    ] {
        payload["expected_revision"] = json!(revision);
        assert!(
            fixture.health(action, &payload).is_err(),
            "Ignored stale revision for {action}"
        );
    }
    fixture
        .control("setPluginEnabled", json!({"enabled":true}))
        .unwrap();
    let before = fixture.registry();
    assert!(
        fixture
            .store
            .transition_health_lease(
                "activatePlugin",
                &activation(&candidate),
                &fixture.project,
                &|| true
            )
            .is_err()
    );
    assert_eq!(fixture.registry(), before);
    fs::write(fixture.root(&candidate).join("LICENSE"), "tampered package").unwrap();
    assert!(
        fixture
            .health("activatePlugin", &activation(&candidate))
            .is_err()
    );
    assert_eq!(fixture.registry(), before);
    assert!(!fixture.marker.exists());
}

#[tokio::test]
async fn healthy_previous_lease_and_rollback_remain_available_when_current_content_is_broken() {
    let fixture = Fixture::new().await;
    fixture.ready();
    let current = fixture.prepare("2.0.0", "NEW_OWNER", "write").await;
    commit(&fixture.store, "activatePlugin", activation(&current)).unwrap();
    assert_ne!(
        current["candidate"]["approval_profile_sha256"],
        fixture.first["candidate"]["approval_profile_sha256"]
    );
    for profile in [
        Value::Null,
        current["candidate"]["approval_profile_sha256"].clone(),
    ] {
        assert!(fixture.health("rollbackPlugin",&json!({"pluginId":fixture.first["plugin_id"],"approval_profile_sha256":profile})).is_err());
    }
    fs::write(fixture.root(&current).join("LICENSE"), "broken current").unwrap();
    assert!(fixture.store.leases(&fixture.project, &|| false).is_err());
    let mut payload = json!({"pluginId":fixture.first["plugin_id"],"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]});
    let before = fixture.registry();
    let (revision, previous) = fixture.health("rollbackPlugin", &payload).unwrap().unwrap();
    assert_eq!(
        previous.sha256(),
        fixture.first["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(
        previous
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("OLD_OWNER")
    );
    assert!(!previous.hooks_enabled);
    assert_eq!(fixture.registry(), before);
    payload["expected_revision"] = json!(revision);
    commit(&fixture.store, "rollbackPlugin", payload).unwrap();
    assert_eq!(fixture.active(), previous.sha256());
    assert!(!fixture.marker.exists());
}

#[tokio::test]
async fn previous_health_lease_does_not_depend_on_a_broken_current_descriptor() {
    let fixture = Fixture::new().await;
    fixture.ready();
    let current = fixture.second_active().await;
    fs::write(
        fixture
            .root(&current)
            .parent()
            .unwrap()
            .join("version.json"),
        "broken current descriptor",
    )
    .unwrap();
    assert!(fixture.store.leases(&fixture.project, &|| false).is_err());
    let before = fixture.registry();
    let (_, previous) = fixture
        .health(
            "rollbackPlugin",
            &json!({"pluginId":fixture.first["plugin_id"]}),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        previous.sha256(),
        fixture.first["candidate"]["sha256"].as_str().unwrap()
    );
    assert!(
        previous
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("OLD_OWNER")
    );
    assert!(!previous.hooks_enabled);
    assert_eq!(fixture.registry(), before);
    assert!(!fixture.marker.exists());
}

#[tokio::test]
async fn previous_content_and_descriptor_are_checked_independently_before_rollback_health() {
    for descriptor in [false, true] {
        let fixture = Fixture::new().await;
        fixture.ready();
        let current = fixture.second_active().await;
        let root = fixture.root(&fixture.first);
        let path = if descriptor {
            root.parent().unwrap().join("version.json")
        } else {
            root.join("LICENSE")
        };
        fs::write(path, "tampered previous evidence").unwrap();
        let before = fixture.registry();
        assert!(fixture.health("rollbackPlugin",&json!({"pluginId":fixture.first["plugin_id"],"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]})).is_err());
        assert_eq!(fixture.registry(), before);
        let owners = fixture.store.leases(&fixture.project, &|| false).unwrap();
        assert_eq!(owners.len(), 1);
        assert_eq!(
            owners[0].sha256(),
            current["candidate"]["sha256"].as_str().unwrap()
        );
        assert!(!fixture.marker.exists());
    }
}

#[tokio::test]
async fn transition_lease_has_no_hooks_and_retains_fixed_owner_across_activation() {
    let fixture = Fixture::new().await;
    fixture.ready();
    let old = fixture
        .store
        .leases(&fixture.project, &|| false)
        .unwrap()
        .pop()
        .unwrap();
    assert!(old.hooks_enabled);
    let candidate = fixture.prepare("2.0.0", "NEW_OWNER", "read").await;
    let mut payload = activation(&candidate);
    let (revision, health) = fixture.health("activatePlugin", &payload).unwrap().unwrap();
    assert!(!health.hooks_enabled);
    assert_eq!(fixture.active(), old.sha256());
    assert!(
        health
            .text("skills/sample/SKILL.md")
            .unwrap()
            .contains("NEW_OWNER")
    );
    payload["expected_revision"] = json!(revision);
    commit(&fixture.store, "activatePlugin", payload).unwrap();
    assert_eq!(fixture.active(), health.sha256());
    assert!(
        old.text("skills/sample/SKILL.md")
            .unwrap()
            .contains("OLD_OWNER")
    );
    assert_ne!(old.sha256(), health.sha256());
    assert!(!fixture.marker.exists());
}

#[tokio::test]
async fn concurrent_trust_or_enable_change_after_health_rejects_the_final_revision_commit() {
    for action in ["activatePlugin", "setPluginEnabled", "rollbackPlugin"] {
        for trust_change in [false, true] {
            let fixture = Fixture::new().await;
            fixture.ready();
            let current = fixture.second_active().await;
            let candidate = fixture.prepare("3.0.0", "THIRD_OWNER", "read").await;
            let mut payload = match action {
                "activatePlugin" => activation(&candidate),
                "setPluginEnabled" => {
                    fixture
                        .control("setPluginEnabled", json!({"enabled":false}))
                        .unwrap();
                    json!({"pluginId":fixture.first["plugin_id"],"enabled":true})
                }
                _ => {
                    json!({"pluginId":fixture.first["plugin_id"],"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]})
                }
            };
            let (revision, owner) = fixture.health(action, &payload).unwrap().unwrap();
            assert!(!owner.hooks_enabled);
            let store = fixture.store.clone();
            let id = fixture.first["plugin_id"].clone();
            std::thread::spawn(move || {
                let (action, payload) = if trust_change {
                    ("setPluginTrust", json!({"pluginId":id,"trusted":false}))
                } else {
                    (
                        "setPluginEnabled",
                        json!({"pluginId":id,"enabled":action == "setPluginEnabled"}),
                    )
                };
                commit(&store, action, payload).unwrap();
            })
            .join()
            .unwrap();
            let after_concurrent_change = fixture.registry();
            payload["expected_revision"] = json!(revision);
            assert!(
                commit(&fixture.store, action, payload).is_err(),
                "Stale {action} committed after concurrent trust_change={trust_change}"
            );
            assert_eq!(fixture.registry(), after_concurrent_change);
            assert_eq!(
                fixture.active(),
                current["candidate"]["sha256"].as_str().unwrap()
            );
            assert!(!fixture.marker.exists());
        }
    }
}
