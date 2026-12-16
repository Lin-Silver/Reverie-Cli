use super::PluginStore;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use tokio_util::sync::CancellationToken;

struct Fixture {
    _directory: tempfile::TempDir,
    app: PathBuf,
    project: PathBuf,
    source: PathBuf,
    store: PluginStore,
    first: Value,
    second: Value,
}

impl Fixture {
    async fn new() -> Self {
        let base = std::env::var_os("REVERIE_PLUGIN_ROLLBACK_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap()
                    .join(".runtime/plugin-rollback-descriptor-tests")
            });
        fs::create_dir_all(&base).unwrap();
        let directory = tempfile::tempdir_in(base).unwrap();
        let app = directory.path().join("app");
        let project = directory.path().join("project");
        let source = directory.path().join("source");
        for directory in [&app, &project, &source] {
            fs::create_dir_all(directory).unwrap();
        }
        let store = PluginStore::new(&app).unwrap();
        let mut fixture = Self {
            _directory: directory,
            app,
            project,
            source,
            store,
            first: Value::Null,
            second: Value::Null,
        };
        fixture.first = fixture.prepare("1.0.0", "HEALTHY_PREVIOUS").await;
        fixture.activate(&fixture.first);
        fixture
            .control(
                "setPluginTrust",
                json!({"trusted":true,"candidate_sha256":fixture.first["candidate"]["sha256"],"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]}),
            )
            .unwrap();
        fixture
            .control("setPluginEnabled", json!({"enabled":true}))
            .unwrap();
        fixture.second = fixture.prepare("2.0.0", "CURRENT").await;
        assert_eq!(
            fixture.first["candidate"]["approval_profile_sha256"],
            fixture.second["candidate"]["approval_profile_sha256"]
        );
        fixture.activate(&fixture.second);
        fixture
    }

    async fn prepare(&self, version: &str, body: &str) -> Value {
        fs::create_dir_all(self.source.join("skills/sample")).unwrap();
        fs::write(self.source.join("LICENSE"), "MIT rollback fixture.\n").unwrap();
        fs::write(
            self.source.join("plugin.json"),
            serde_json::to_vec(&json!({"name":"rollback-descriptor-fixture","version":version,"license":"MIT","skills":"./skills","permissions":["files.read"]})).unwrap(),
        )
        .unwrap();
        fs::write(
            self.source.join("skills/sample/SKILL.md"),
            format!("---\nname: sample\ndescription: rollback fixture\n---\n{body}\n"),
        )
        .unwrap();
        self.store
            .prepare(
                &self.app,
                serde_json::from_value(json!({"source":{"kind":"directory","location":self.source},"plugin_id":self.first["plugin_id"]})).unwrap(),
                &CancellationToken::new(),
            )
            .await
            .unwrap()
    }

    fn activate(&self, candidate: &Value) {
        self.store
            .activate_cancellable(
                serde_json::from_value(json!({"plugin_id":candidate["plugin_id"],"candidate_sha256":candidate["candidate"]["sha256"],"approved_sha256":candidate["candidate"]["sha256"],"approved_profile_sha256":candidate["candidate"]["approval_profile_sha256"]})).unwrap(),
                &|| false,
            )
            .unwrap();
    }

    fn control(&self, action: &str, mut payload: Value) -> crate::Result<Value> {
        payload["pluginId"] = self.first["plugin_id"].clone();
        self.store
            .control_cancellable(action, serde_json::from_value(payload)?, &|| false)
    }

    fn version_root(&self, candidate: &Value) -> PathBuf {
        self.store
            .root()
            .join("versions")
            .join(candidate["plugin_id"].as_str().unwrap())
            .join(candidate["candidate"]["sha256"].as_str().unwrap())
    }

    fn registry_bytes(&self) -> Vec<u8> {
        fs::read(self.store.root().join("active.json")).unwrap()
    }

    fn registry(&self) -> Value {
        serde_json::from_slice(&self.registry_bytes()).unwrap()
    }
}

#[tokio::test]
async fn healthy_previous_rollback_returns_success_when_old_current_descriptor_is_corrupt() {
    let fixture = Fixture::new().await;
    let id = fixture.first["plugin_id"].as_str().unwrap();
    let healthy = fixture.version_root(&fixture.first);
    let damaged = fixture.version_root(&fixture.second);
    let healthy_descriptor = fs::read(healthy.join("version.json")).unwrap();
    let healthy_body = fs::read(healthy.join("package/skills/sample/SKILL.md")).unwrap();
    let damaged_body = fs::read(damaged.join("package/skills/sample/SKILL.md")).unwrap();
    let corrupt = b"{\"synthetic_corrupt_current_descriptor\":true}\n";
    fs::write(damaged.join("version.json"), corrupt).unwrap();
    let before = fixture.registry();
    let before_bytes = fixture.registry_bytes();
    assert!(fixture.store.state(Some(&fixture.project)).is_err());
    assert_eq!(fixture.registry_bytes(), before_bytes);
    let payload = json!({"pluginId":id,"expected_revision":before["revision"],"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]});
    let (revision, owner) = fixture
        .store
        .transition_health_lease("rollbackPlugin", &payload, &fixture.project, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(revision, before["revision"].as_u64().unwrap());
    assert_eq!(owner.sha256(), fixture.first["candidate"]["sha256"]);
    assert!(!owner.hooks_enabled);
    let result = fixture.control("rollbackPlugin", payload);
    let after = fixture.registry();
    assert_eq!(
        after["revision"].as_u64().unwrap(),
        before["revision"].as_u64().unwrap() + 1
    );
    assert_eq!(
        after["plugins"][id]["current"],
        fixture.first["candidate"]["sha256"]
    );
    assert_eq!(
        after["plugins"][id]["previous"],
        fixture.second["candidate"]["sha256"]
    );
    assert_eq!(
        after["plugins"][id]["versions"],
        before["plugins"][id]["versions"]
    );
    assert_eq!(
        fs::read(healthy.join("version.json")).unwrap(),
        healthy_descriptor
    );
    assert_eq!(
        fs::read(healthy.join("package/skills/sample/SKILL.md")).unwrap(),
        healthy_body
    );
    assert_eq!(fs::read(damaged.join("version.json")).unwrap(), corrupt);
    assert_eq!(
        fs::read(damaged.join("package/skills/sample/SKILL.md")).unwrap(),
        damaged_body
    );
    let owners = fixture.store.leases(&fixture.project, &|| false).unwrap();
    assert_eq!(owners.len(), 1);
    assert_eq!(owners[0].sha256(), fixture.first["candidate"]["sha256"]);
    let response = result.expect(
        "A committed recovery must return success, even with the damaged old descriptor retained.",
    );
    assert_eq!(
        response["plugins"]["records"][0]["active_sha256"],
        fixture.first["candidate"]["sha256"]
    );
    let state = fixture.store.state(Some(&fixture.project)).unwrap();
    assert_eq!(
        state.records[0].active_sha256,
        fixture.first["candidate"]["sha256"]
    );
    let retained = state.records[0]
        .candidates
        .iter()
        .find(|candidate| candidate.sha256 == fixture.second["candidate"]["sha256"])
        .expect("Keep the damaged retained version visible by its fixed identity.");
    assert_eq!(retained.verification, "invalid_descriptor");
    assert_eq!(retained.source["status"], "unavailable");
    assert_eq!(retained.approval["available"], false);
    assert!(
        retained.approval["error"]
            .as_str()
            .unwrap()
            .contains("Extension version record changed")
    );
    assert!(retained.approval_profile_sha256.is_empty());
    assert!(retained.components.is_empty());
    assert!(retained.approval_required);
}

#[tokio::test]
async fn corrupt_previous_descriptor_never_commits_or_becomes_an_executable_lease() {
    let fixture = Fixture::new().await;
    let damaged = fixture.version_root(&fixture.first).join("version.json");
    let corrupt = b"{\"synthetic_corrupt_previous_descriptor\":true}\n";
    fs::write(&damaged, corrupt).unwrap();
    let before = fixture.registry_bytes();
    let revision = fixture.registry()["revision"].clone();
    let payload = json!({"pluginId":fixture.first["plugin_id"],"expected_revision":revision,"approval_profile_sha256":fixture.first["candidate"]["approval_profile_sha256"]});
    let health = fixture.store.transition_health_lease(
        "rollbackPlugin",
        &payload,
        &fixture.project,
        &|| false,
    );
    assert!(health.is_err());
    assert_eq!(fixture.registry_bytes(), before);
    let error = fixture.control("rollbackPlugin", payload).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Extension version record changed")
    );
    assert_eq!(fixture.registry_bytes(), before);
    assert_eq!(fs::read(damaged).unwrap(), corrupt);
    let owners = fixture.store.leases(&fixture.project, &|| false).unwrap();
    assert_eq!(owners.len(), 1);
    assert_eq!(owners[0].sha256(), fixture.second["candidate"]["sha256"]);
}
