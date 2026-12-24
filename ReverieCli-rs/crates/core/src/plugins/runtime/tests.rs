use super::*;
use crate::plugins::PluginStore;
use reverie_protocol::{
    ActivatePluginRequest, PluginSourceKind, PluginSourceRequest, PreparePluginRequest,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

fn directory() -> tempfile::TempDir {
    let root = std::env::var_os("REVERIE_PLUGIN_RUNTIME_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap().join(".runtime/prt"));
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn node() -> PathBuf {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|path| path.join(name))
        .find(|path| path.is_file())
        .expect("Native runtime process integration tests require installed Node.js.")
}

struct Fixture {
    app: tempfile::TempDir,
    _source: tempfile::TempDir,
    store: PluginStore,
    lease: Arc<PluginLease>,
}

impl Fixture {
    async fn new(behavior: &str) -> Self {
        Self::configured(json!({"interpreter":node(),"env":{"FIXTURE_CASE":behavior,"API_TOKEN":"installed-secret"}})).await
    }
    async fn configured(configuration: Value) -> Self {
        Self::versioned("1.0.0", configuration, None).await
    }
    async fn versioned(version: &str, configuration: Value, registration: Option<Value>) -> Self {
        let app = directory();
        let source = directory();
        fs::write(
            source.path().join("fixture.cjs"),
            include_str!("fixture.cjs"),
        )
        .unwrap();
        if let Some(registration) = registration {
            fs::write(
                source.path().join("registration.json"),
                serde_json::to_vec(&registration).unwrap(),
            )
            .unwrap();
            fs::create_dir(source.path().join("resources")).unwrap();
            fs::write(source.path().join("resources/anchor"), "Skill resource").unwrap();
        }
        if let Some(cwd) = configuration["cwd"].as_str() {
            fs::create_dir_all(source.path().join(cwd)).unwrap();
            fs::write(source.path().join(cwd).join("anchor"), "cwd fixture").unwrap();
        }
        let mut component = json!({"kind":"runtime","name":"fixture-runtime","path":"fixture.cjs","protocol":"1.0"});
        for (name, value) in configuration.as_object().unwrap() {
            component[name] = value.clone();
        }
        fs::write(
            source.path().join("plugin.json"),
            serde_json::to_vec(
                &json!({"id":"fixture-runtime","version":version,"components":[component]}),
            )
            .unwrap(),
        )
        .unwrap();
        fs::write(
            source.path().join("LICENSE"),
            "MIT fixture for Reverie tests\n",
        )
        .unwrap();
        let store = PluginStore::new(app.path()).unwrap();
        let candidate = store
            .prepare(
                app.path(),
                PreparePluginRequest {
                    source: PluginSourceRequest {
                        kind: PluginSourceKind::Directory,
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
        store
            .activate(ActivatePluginRequest {
                plugin_id: candidate["plugin_id"].as_str().unwrap().into(),
                candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
                approved_sha256: Some(candidate["candidate"]["sha256"].as_str().unwrap().into()),
                approved_profile_sha256: None,
                expected_revision: None,
            })
            .unwrap();
        assert!(
            store.leases(app.path(), &|| false).unwrap().is_empty(),
            "Installation does not itself authorize a runtime."
        );
        store.control("setPluginTrust", serde_json::from_value(json!({"pluginId":candidate["plugin_id"],"trusted":true,"candidate_sha256":candidate["candidate"]["sha256"],"approval_profile_sha256":candidate["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
        store
            .control(
                "setPluginEnabled",
                serde_json::from_value(json!({"pluginId":candidate["plugin_id"],"enabled":true}))
                    .unwrap(),
            )
            .unwrap();
        let lease = store.leases(app.path(), &|| false).unwrap().pop().unwrap();
        Self {
            app,
            _source: source,
            store,
            lease,
        }
    }
    async fn runtime(&self) -> Arc<PluginRuntime> {
        PluginRuntime::probe_approved(
            self.lease.clone(),
            "fixture-runtime",
            &CancellationToken::new(),
        )
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn approved_node_process_receives_frozen_argv_and_unicode_json() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    assert!(!runtime.public_metadata().to_string().contains("-secret"));
    assert_eq!(runtime.public_metadata()["version"], "1.0.0");
    let arguments = json!({"text":"中文 quoted \"text\"; $(not-a-shell) 🦀"});
    let result = runtime
        .call_approved("echo", &arguments, "reverie", &CancellationToken::new())
        .await
        .unwrap();
    assert!(result.success);
    assert_eq!(result.output, "echo complete");
    assert_eq!(result.data["args"], arguments);
    assert_eq!(result.data["argv"][0], "-RC-CALL");
    assert_eq!(result.data["argv"][1], "echo");
    assert_eq!(
        serde_json::from_str::<Value>(result.data["argv"][2].as_str().unwrap()).unwrap(),
        arguments
    );
    assert_eq!(
        Path::new(result.data["root"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        fixture.lease.root.canonicalize().unwrap()
    );
    assert_eq!(result.data["root"], result.data["idRoot"]);
    assert!(Arc::ptr_eq(runtime.owner(), &fixture.lease));
}

#[tokio::test]
async fn generated_runtime_resources_use_managed_data_without_mutating_the_fixed_package() {
    let fixture = Fixture::configured(
        json!({"interpreter":node(),"legacy_root":"data","env":{"FIXTURE_CASE":"generated_skill"}}),
    )
    .await;
    let before = super::super::package::inspect(&fixture.lease.root, &|| false).unwrap();
    let runtime = fixture.runtime().await;
    assert_eq!(
        fixture
            .store
            .leases(fixture.app.path(), &|| false)
            .unwrap()
            .len(),
        1,
        "A generated Skill must not poison subsequent strict installed-version leases."
    );
    assert_eq!(
        super::super::package::inspect(&fixture.lease.root, &|| false)
            .unwrap()
            .sha256,
        before.sha256
    );
    let result = runtime
        .call_approved(
            "echo",
            &json!({"text":"data roots"}),
            "reverie",
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let root = Path::new(result.data["root"].as_str().unwrap());
    assert_eq!(root, Path::new(result.data["dataRoot"].as_str().unwrap()));
    assert_eq!(result.data["root"], result.data["idRoot"]);
    assert_ne!(
        root.canonicalize().unwrap(),
        fixture.lease.root.canonicalize().unwrap()
    );
    assert_eq!(
        Path::new(result.data["packageRoot"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        fixture.lease.root.canonicalize().unwrap()
    );
    assert!(root.starts_with(crate::config::canonical_project(fixture.app.path()).unwrap()));
    assert!(
        root.components()
            .any(|part| part.as_os_str() == fixture.lease.sha256())
    );
    let resource = root.join("skills/generated/reference.txt");
    assert_eq!(
        fs::read_to_string(&resource).unwrap(),
        "Generated resource, not execution permission.\n"
    );
    let definitions = runtime.skill_definitions("reverie").unwrap();
    assert_eq!(
        Path::new(definitions[0]["metadata"]["resource_dir"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        resource.parent().unwrap().canonicalize().unwrap()
    );
    let marker = root.join("user-business-data");
    fs::write(&marker, "must remain").unwrap();
    let second_owner = fixture
        .store
        .leases(fixture.app.path(), &|| false)
        .unwrap()
        .pop()
        .unwrap();
    let second =
        PluginRuntime::probe_approved(second_owner, "fixture-runtime", &CancellationToken::new())
            .await
            .unwrap();
    assert_eq!(
        second.skill_definitions("reverie").unwrap()[0]["metadata"]["resource_dir"],
        definitions[0]["metadata"]["resource_dir"]
    );
    assert_eq!(fs::read_to_string(&marker).unwrap(), "must remain");
    assert!(
        PluginRuntime::probe_approved(
            fixture.lease.clone(),
            "skills/generated/reference.txt",
            &CancellationToken::new()
        )
        .await
        .is_err()
    );
    fixture
        .store
        .control(
            "removePlugin",
            serde_json::from_value(json!({"pluginId":fixture.lease.id,"confirmed":true})).unwrap(),
        )
        .unwrap();
    assert!(
        fixture
            .store
            .leases(fixture.app.path(), &|| false)
            .unwrap()
            .is_empty()
    );
    assert!(fixture.lease.root.is_dir());
    assert_eq!(fs::read_to_string(marker).unwrap(), "must remain");
}

#[tokio::test]
async fn managed_data_root_wait_is_cancellable_before_a_runtime_process_starts() {
    let fixture = Fixture::configured(
        json!({"interpreter":node(),"legacy_root":"data","env":{"FIXTURE_CASE":"generated_skill"}}),
    )
    .await;
    let data = super::data::ManagedData::prepare(
        &fixture.lease,
        &json!("data"),
        &CancellationToken::new(),
    )
    .unwrap();
    let held = data.lock(&CancellationToken::new()).await.unwrap();
    let cancel = CancellationToken::new();
    let child_cancel = cancel.clone();
    let owner = fixture.lease.clone();
    let task = tokio::spawn(async move {
        PluginRuntime::probe_approved(owner, "fixture-runtime", &child_cancel).await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!task.is_finished());
    cancel.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert!(outcome.is_err());
    assert!(!data.root.join("skills/generated").exists());
    drop(held);
    assert_eq!(
        fixture
            .store
            .leases(fixture.app.path(), &|| false)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn managed_data_paths_are_version_neutral_in_registration_but_mapping_is_explicit() {
    let configuration =
        json!({"interpreter":node(),"legacy_root":"data","env":{"FIXTURE_CASE":"generated_skill"}});
    let first = Fixture::versioned("1.0.0", configuration.clone(), None).await;
    let second = Fixture::versioned("2.0.0", configuration, Some(json!({"version":"2.0.0"}))).await;
    let one = first.runtime().await;
    let two = second.runtime().await;
    assert_eq!(
        one.registration_profile_sha256().unwrap(),
        two.registration_profile_sha256().unwrap()
    );
    assert_ne!(
        one.skill_definitions("reverie").unwrap()[0]["metadata"]["resource_dir"],
        two.skill_definitions("reverie").unwrap()[0]["metadata"]["resource_dir"]
    );
    let plain = Fixture::configured(json!({"interpreter":node()})).await;
    assert_ne!(
        one.registration_profile_sha256().unwrap(),
        plain.runtime().await.registration_profile_sha256().unwrap()
    );
}

#[tokio::test]
async fn invalid_runtime_data_mapping_is_refused_before_handshake() {
    for mapping in [json!("outside"), json!(true), json!({"path":"../escape"})] {
        let fixture =
            Fixture::configured(json!({"interpreter":node(),"legacy_root":mapping})).await;
        let result = PluginRuntime::probe_approved(
            fixture.lease.clone(),
            "fixture-runtime",
            &CancellationToken::new(),
        )
        .await;
        assert!(
            result.is_err(),
            "A manifest cannot select an arbitrary legacy root mapping."
        );
        assert_eq!(
            fixture
                .store
                .leases(fixture.app.path(), &|| false)
                .unwrap()
                .len(),
            1
        );
    }
}

#[tokio::test]
async fn cached_catalog_filters_modes_preserves_collision_provenance_and_never_executes() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    // After probe metadata reads must not re-execute the now changed script.
    fs::write(
        fixture.lease.root.join("fixture.cjs"),
        "throw new Error('must not execute');",
    )
    .unwrap();
    let mut names = BTreeSet::from(["rc_fixture_runtime_echo".into()]);
    let definitions = runtime.tool_definitions("reverie", &mut names).unwrap();
    assert!(
        !serde_json::to_string(&definitions)
            .unwrap()
            .contains("installed-secret")
    );
    let echo = definitions
        .iter()
        .find(|item| item["command_name"] == "echo")
        .unwrap();
    assert_eq!(echo["name"], "rc_fixture_runtime_echo_2");
    assert_eq!(echo["plugin_id"], fixture.lease.id);
    assert_eq!(echo["plugin_sha256"], fixture.lease.sha256());
    assert_eq!(echo["qualified_name"], "fixture_runtime.echo");
    assert!(
        !definitions
            .iter()
            .any(|item| item["command_name"] == "gamer_only" || item["command_name"] == "hidden")
    );
    assert!(
        runtime
            .tool_definitions("writer", &mut BTreeSet::new())
            .unwrap()
            .is_empty()
    );
    assert!(
        runtime
            .tool_definitions("gamer", &mut BTreeSet::new())
            .unwrap()
            .iter()
            .any(|item| item["command_name"] == "gamer_only")
    );
    let skills = runtime.skill_definitions("reverie").unwrap();
    assert_eq!(skills[0]["name"], "fixture-skill");
    assert!(
        !serde_json::to_string(&skills)
            .unwrap()
            .contains("installed-secret")
    );
    let servers = runtime.mcp_definitions("reverie").unwrap();
    assert!(Arc::ptr_eq(&servers[0].owner, &fixture.lease));
    assert_eq!(
        servers[0].configuration["env"]["ACCESS_TOKEN"],
        "installed-secret"
    );
    assert!(servers[0].configuration["trust"].is_null());
    assert!(servers[0].configuration["trusted"].is_null());
    assert!(
        !servers[0]
            .public_metadata()
            .to_string()
            .contains("installed-secret")
    );
}

#[tokio::test]
async fn command_schema_and_modes_are_checked_before_spawn() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    let cancel = CancellationToken::new();
    assert!(
        runtime
            .call_approved("echo", &json!({"text":2}), "reverie", &cancel)
            .await
            .unwrap_err()
            .to_string()
            .contains("schema")
    );
    assert!(
        runtime
            .call_approved(
                "echo",
                &json!({"text":"x","extra":true}),
                "reverie",
                &cancel
            )
            .await
            .is_err()
    );
    assert!(
        runtime
            .call_approved("echo", &json!([]), "reverie", &cancel)
            .await
            .is_err()
    );
    assert!(
        runtime
            .call_approved("echo", &json!({"text":"x"}), "writer", &cancel)
            .await
            .unwrap_err()
            .to_string()
            .contains("mode")
    );
    assert!(
        runtime
            .call_approved("gamer_only", &json!({}), "reverie", &cancel)
            .await
            .is_err()
    );
    assert!(
        runtime
            .call_approved("missing", &json!({}), "reverie", &cancel)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn handshake_rejects_wrong_protocol_identity_version_schema_and_secret_metadata() {
    for behavior in [
        "bad_protocol",
        "bad_identity",
        "bad_version",
        "bad_schema",
        "metadata_secret",
        "resource_escape",
        "bad_json",
        "too_large",
        "collision",
    ] {
        let fixture = Fixture::new(behavior).await;
        let result = PluginRuntime::probe_approved(
            fixture.lease.clone(),
            "fixture-runtime",
            &CancellationToken::new(),
        )
        .await;
        assert!(
            result.is_err(),
            "Accepted invalid handshake case {behavior}"
        );
    }
}

#[tokio::test]
async fn changed_approved_file_is_refused_before_any_command() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    fs::write(fixture.lease.root.join("LICENSE"), "tampered").unwrap();
    assert!(
        runtime
            .call_approved(
                "echo",
                &json!({"text":"x"}),
                "reverie",
                &CancellationToken::new()
            )
            .await
            .unwrap_err()
            .to_string()
            .contains("changed")
    );
}

#[tokio::test]
async fn source_entry_requires_approved_matching_installed_interpreter() {
    for configuration in [
        json!({}),
        json!({"interpreter":"missing-fixture-node"}),
        json!({"interpreter":"python"}),
    ] {
        let fixture = Fixture::configured(configuration).await;
        assert!(
            PluginRuntime::probe_approved(
                fixture.lease.clone(),
                "fixture-runtime",
                &CancellationToken::new()
            )
            .await
            .is_err()
        );
    }
}

#[tokio::test]
async fn numeric_protocol_version_is_not_an_absent_protocol_default() {
    let fixture = Fixture::new("bad_protocol_type").await;
    assert!(
        PluginRuntime::probe_approved(
            fixture.lease.clone(),
            "fixture-runtime",
            &CancellationToken::new()
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn numeric_plugin_identity_is_not_an_absent_identity_default() {
    let fixture = Fixture::new("bad_identity_type").await;
    assert!(
        PluginRuntime::probe_approved(
            fixture.lease.clone(),
            "fixture-runtime",
            &CancellationToken::new()
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn declared_failure_plain_text_and_nonzero_preserve_legacy_result_semantics() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    let cancel = CancellationToken::new();
    let failure = runtime
        .call_approved("failure", &json!({}), "reverie", &cancel)
        .await
        .unwrap();
    assert!(!failure.success);
    assert_eq!(failure.output, "declared failure");
    assert_eq!(failure.error, "fixture failed");
    assert_eq!(failure.data, json!({"retryable":false}));
    let text = runtime
        .call_approved("text", &json!({}), "reverie", &cancel)
        .await
        .unwrap();
    assert!(text.success);
    assert_eq!(text.output, "plain legacy output");
    let nonzero = runtime
        .call_approved("nonzero", &json!({}), "reverie", &cancel)
        .await
        .unwrap();
    assert!(
        nonzero.success,
        "The frozen RC contract uses an explicit JSON success field before native exit status."
    );
    for command in ["bad_json", "too_large", "stderr_large", "invalid_utf8"] {
        assert!(
            runtime
                .call_approved(command, &json!({}), "reverie", &cancel)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn registered_components_keep_the_approved_runtime_mode_restrictions() {
    let fixture =
        Fixture::configured(json!({"interpreter":node(),"include_modes":["gamer"]})).await;
    let runtime = fixture.runtime().await;
    assert!(
        runtime
            .tool_definitions("reverie", &mut BTreeSet::new())
            .unwrap()
            .is_empty()
    );
    let tools = runtime
        .tool_definitions("gamer", &mut BTreeSet::new())
        .unwrap();
    let echo = tools
        .iter()
        .find(|tool| tool["command_name"] == "echo")
        .unwrap();
    assert_eq!(echo["include_modes"], json!(["reverie-gamer"]));
    let skills = runtime.skill_definitions("gamer").unwrap();
    assert_eq!(skills[0]["include_modes"], json!(["reverie-gamer"]));
    let servers = runtime.mcp_definitions("gamer").unwrap();
    assert_eq!(
        servers[0].configuration["includeModes"],
        json!(["reverie-gamer"])
    );
    assert!(
        servers[0].configuration["excludeModes"]
            .as_array()
            .unwrap()
            .contains(&json!("writer"))
    );
}

fn registration_payload(version: &str) -> Value {
    json!({
        "version":version,"description":"Release notes.","system_prompt":"Instructions.","tool_call_hint":"Use commands.",
        "include_modes":["reverie","gamer"],"exclude_modes":["writer"],
        "commands":[{"name":"Echo","description":"Command description.","guidance":"Guidance.","example":"Example.",
            "parameters":{"type":"object","properties":{"text":{"type":"string","description":"Text annotation."},"description":{"type":"string","enum":["execution-data"]},"payload":{"const":{"description":"constant-data"},"default":{"description":"default-data"}}},"required":["text"],"additionalProperties":false}}],
        "skills":[{"name":"fixture-skill","description":"Skill description.","body":"Skill instructions.","metadata":{"resource_dir":"$PLUGIN_ROOT","allowed_tools":["rc_fixture_runtime_echo"],"run_policy":{"approval":"ordinary"}}}],
        "mcp_servers":[{"name":"fixture-mcp","description":"Server description.","config":{"command":node(),"args":["$PLUGIN_ROOT/fixture.cjs"],"cwd":"$PLUGIN_ROOT","url":"https://example.test/mcp?api_key=query-secret","env":{"ACCESS_TOKEN":"installed-secret","REVERIE_PLUGIN_ROOT":"$PLUGIN_ROOT"},"headers":{"Authorization":"Bearer header-secret"},"unknown_execution":{"description":"sensitive-policy","cache":"initial"}}}]
    })
}

async fn registration_runtime(version: &str, payload: Value) -> (Fixture, Arc<PluginRuntime>) {
    let fixture = Fixture::versioned(
        version,
        json!({"interpreter":node(),"env":{"API_TOKEN":"installed-secret"}}),
        Some(payload),
    )
    .await;
    let runtime = fixture.runtime().await;
    (fixture, runtime)
}

#[tokio::test]
async fn registration_profile_ignores_only_version_prose_and_fixed_install_prefix() {
    let mut first_payload = registration_payload("1.0.0");
    for field in ["commands", "skills", "mcp_servers"] {
        let mut added = first_payload[field][0].clone();
        added["name"] = json!("other-component");
        first_payload[field].as_array_mut().unwrap().push(added);
    }
    let mut second_payload = first_payload.clone();
    let (first, first_runtime) = registration_runtime("1.0.0", first_payload).await;
    second_payload["version"] = json!("2.0.0");
    second_payload["description"] = json!("New release notes.");
    second_payload["display_name"] = json!("New display name.");
    second_payload["system_prompt"] = json!("Revised instructions.");
    second_payload["tool_call_hint"] = json!("Revised hint.");
    second_payload["commands"][0]["description"] = json!("Revised command description.");
    second_payload["commands"][0]["guidance"] = json!("Revised guidance.");
    second_payload["commands"][0]["example"] = json!("Revised example.");
    second_payload["commands"][0]["parameters"]["properties"]["text"]["description"] =
        json!("Revised schema annotation.");
    second_payload["skills"][0]["description"] = json!("Revised Skill description.");
    second_payload["skills"][0]["body"] = json!("Revised Skill instructions.");
    second_payload["mcp_servers"][0]["description"] = json!("Revised server description.");
    second_payload["include_modes"] = json!(["reverie-gamer", "reverie"]);
    second_payload["commands"][0]["expose_as_tool"] = json!(true);
    for field in ["commands", "skills", "mcp_servers"] {
        second_payload[field].as_array_mut().unwrap().reverse();
    }
    let (second, second_runtime) = registration_runtime("2.0.0", second_payload).await;
    assert_ne!(first.lease.root, second.lease.root);
    assert_ne!(first.lease.sha256(), second.lease.sha256());
    assert_eq!(
        first_runtime.registration_profile_sha256().unwrap(),
        second_runtime.registration_profile_sha256().unwrap()
    );
}

#[tokio::test]
async fn registration_profile_detects_execution_and_unredacted_private_configuration_changes() {
    let (_, runtime) = registration_runtime("1.0.0", registration_payload("1.0.0")).await;
    let original = runtime.registration_profile_sha256().unwrap();
    for (path, value) in [
        ("/commands/0/name", json!("ECHO")),
        (
            "/commands/0/parameters/properties/text/type",
            json!("integer"),
        ),
        (
            "/commands/0/parameters/properties/description/enum/0",
            json!("changed-data"),
        ),
        (
            "/commands/0/parameters/properties/payload/const/description",
            json!("changed-constant-data"),
        ),
        (
            "/commands/0/parameters/properties/payload/default/description",
            json!("changed-default-data"),
        ),
        ("/commands/0/expose_as_tool", json!(false)),
        ("/commands/0/include_modes", json!(["gamer"])),
        (
            "/commands/0/unknown_execution",
            json!({"cache":"new-execution-field"}),
        ),
        (
            "/mcp_servers/0/config/url",
            json!("https://different.test/mcp?api_key=query-secret"),
        ),
        (
            "/mcp_servers/0/config/env/ACCESS_TOKEN",
            json!("replacement-secret"),
        ),
        (
            "/mcp_servers/0/config/url",
            json!("https://example.test/mcp?api_key=replacement-query-secret"),
        ),
        (
            "/mcp_servers/0/config/headers/Authorization",
            json!("Bearer replacement-secret"),
        ),
        (
            "/mcp_servers/0/config/unknown_execution/description",
            json!("changed-sensitive-policy"),
        ),
        (
            "/mcp_servers/0/config/unknown_execution/cache",
            json!("new-target"),
        ),
        ("/mcp_servers/0/include_modes", json!(["gamer"])),
        ("/skills/0/include_modes", json!(["gamer"])),
        (
            "/skills/0/metadata/resource_dir",
            json!("$PLUGIN_ROOT/resources"),
        ),
        ("/skills/0/metadata/allowed_tools/0", json!("new_tool")),
        ("/skills/0/metadata/run_policy/approval", json!("expanded")),
        ("/include_modes", json!(["gamer"])),
        ("/runtime_family", json!("different-family")),
    ] {
        let mut payload = registration_payload("1.0.0");
        let (parent, name) = path.rsplit_once('/').unwrap();
        let parent = payload.pointer_mut(parent).unwrap();
        if let Some(values) = parent.as_array_mut() {
            values[name.parse::<usize>().unwrap()] = value;
        } else {
            parent[name] = value;
        }
        let (_fixture, candidate) = registration_runtime("1.0.0", payload).await;
        assert_ne!(
            original,
            candidate.registration_profile_sha256().unwrap(),
            "Ignored execution change at {path}"
        );
    }
    for field in ["commands", "mcp_servers"] {
        let mut payload = registration_payload("1.0.0");
        let mut added = payload[field][0].clone();
        added["name"] = json!("new-component");
        payload[field].as_array_mut().unwrap().push(added);
        let (_fixture, candidate) = registration_runtime("1.0.0", payload).await;
        assert_ne!(
            original,
            candidate.registration_profile_sha256().unwrap(),
            "Ignored a new {field} registration"
        );
    }
}

#[tokio::test]
async fn registration_profile_keeps_unknown_component_policy_and_never_executes_or_rechecks_files()
{
    let payload = registration_payload("1.0.0");
    let (fixture, runtime) = registration_runtime("1.0.0", payload.clone()).await;
    let original = runtime.registration_profile_sha256().unwrap();
    assert_eq!(original.len(), 64);
    assert!(
        original
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    for secret in ["installed-secret", "header-secret", "query-secret"] {
        assert!(!original.contains(secret));
    }
    fs::write(
        fixture.lease.root.join("fixture.cjs"),
        "throw Error('must not execute');",
    )
    .unwrap();
    assert_eq!(original, runtime.registration_profile_sha256().unwrap());
    for configuration in [
        json!({"interpreter":node(),"env":{"API_TOKEN":"changed-runtime-secret"}}),
        json!({"interpreter":node(),"env":{"API_TOKEN":"installed-secret"},"timeout_ms":1000}),
        json!({"interpreter":node(),"env":{"API_TOKEN":"installed-secret"},"optional_cache":{"new_execution":"must-review"}}),
    ] {
        let candidate = Fixture::versioned("1.0.0", configuration, Some(payload.clone())).await;
        assert_ne!(
            original,
            candidate
                .runtime()
                .await
                .registration_profile_sha256()
                .unwrap()
        );
    }
}

async fn started(heartbeat: &Path) {
    let started = tokio::time::timeout(Duration::from_secs(5), async {
        while !heartbeat.exists() || !heartbeat.with_extension("child").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(
        started.is_ok(),
        "Runtime fixture did not start in 5s: heartbeat={}, parent={:?}, child={:?}",
        heartbeat.exists(),
        fs::read_to_string(heartbeat.with_extension("parent")),
        fs::read_to_string(heartbeat.with_extension("child"))
    );
}

#[tokio::test]
async fn cancellation_stops_parent_and_owned_descendant_before_returning() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    let heartbeat = fixture.app.path().join("heartbeat");
    let cancel = CancellationToken::new();
    let task_runtime = runtime.clone();
    let task_cancel = cancel.clone();
    let task_path = heartbeat.clone();
    let task = tokio::spawn(async move {
        task_runtime
            .call_approved(
                "wait",
                &json!({"heartbeat":task_path}),
                "reverie",
                &task_cancel,
            )
            .await
    });
    started(&heartbeat).await;
    cancel.cancel();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancel")
    );
    let after = fs::read(&heartbeat).unwrap();
    tokio::time::sleep(Duration::from_millis(140)).await;
    assert_eq!(
        fs::read(heartbeat).unwrap(),
        after,
        "Owned descendant continued writing after cancellation returned."
    );
}

#[tokio::test]
async fn dropping_call_future_stops_owned_descendant() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    let heartbeat = fixture.app.path().join("abort-heartbeat");
    let task_path = heartbeat.clone();
    let task = tokio::spawn(async move {
        runtime
            .call_approved(
                "wait",
                &json!({"heartbeat":task_path}),
                "reverie",
                &CancellationToken::new(),
            )
            .await
    });
    started(&heartbeat).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    let after = fs::read(&heartbeat).unwrap();
    tokio::time::sleep(Duration::from_millis(140)).await;
    assert_eq!(fs::read(heartbeat).unwrap(), after);
}

#[tokio::test]
async fn approved_timeout_stops_owned_descendant_without_a_cancellation_signal() {
    // Allow enough startup headroom for two nested Node.js processes under parallel Windows test load.
    let fixture = Fixture::configured(json!({"interpreter":node(),"timeout_ms":2500})).await;
    let runtime = fixture.runtime().await;
    let heartbeat = fixture.app.path().join("timeout-heartbeat");
    let task_path = heartbeat.clone();
    let task = tokio::spawn(async move {
        runtime
            .call_approved(
                "wait",
                &json!({"heartbeat":task_path}),
                "reverie",
                &CancellationToken::new(),
            )
            .await
    });
    let child = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(initial) = fs::read_to_string(&heartbeat)
                && initial.starts_with("started\n")
                && let Some(pid) = initial.lines().nth(1)
                && let Ok(pid) = pid.parse::<u32>()
            {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("The child must publish its initial heartbeat and PID together.");
    assert!(child > 0);
    assert!(
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    let after = fs::read(&heartbeat).unwrap();
    assert!(
        after.starts_with(b"started\n"),
        "The child must publish its initial heartbeat before announcing its PID."
    );
    tokio::time::sleep(Duration::from_millis(140)).await;
    assert_eq!(fs::read(heartbeat).unwrap(), after);
}

#[tokio::test]
async fn completed_parent_stops_descendant_that_keeps_output_pipes_open() {
    let fixture = Fixture::configured(json!({"interpreter":node(),"timeout_ms":1000})).await;
    let runtime = fixture.runtime().await;
    let heartbeat = fixture.app.path().join("orphan-heartbeat");
    let result = runtime
        .call_approved(
            "orphan",
            &json!({"heartbeat":heartbeat}),
            "reverie",
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(result.success);
    assert_eq!(result.output, "parent complete");
    let after = fs::read(&heartbeat).unwrap();
    tokio::time::sleep(Duration::from_millis(140)).await;
    assert_eq!(
        fs::read(heartbeat).unwrap(),
        after,
        "Parent completion leaked a descendant process."
    );
}

#[tokio::test]
async fn runtime_data_does_not_authorize_new_entry_and_does_not_weaken_store_inventory() {
    let fixture = Fixture::new("normal").await;
    let runtime = fixture.runtime().await;
    fs::write(
        fixture.lease.root.join("generated-cache.txt"),
        "runtime data",
    )
    .unwrap();
    assert!(
        runtime
            .call_approved(
                "echo",
                &json!({"text":"x"}),
                "reverie",
                &CancellationToken::new()
            )
            .await
            .unwrap()
            .success
    );
    assert!(
        fixture.store.leases(fixture.app.path(), &|| false).is_err(),
        "Store inventory remains strict about new package files."
    );
    assert!(
        PluginRuntime::probe_approved(
            fixture.lease.clone(),
            "generated-cache.txt",
            &CancellationToken::new()
        )
        .await
        .is_err()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn long_windows_working_directory_has_an_explicit_prelaunch_failure() {
    let fixture =
        Fixture::configured(json!({"interpreter":node(),"cwd":"nested".repeat(20)})).await;
    let error = PluginRuntime::probe_approved(
        fixture.lease.clone(),
        "fixture-runtime",
        &CancellationToken::new(),
    )
    .await
    .err()
    .expect("The Windows native CWD limit must be detected before launch.");
    assert!(error.to_string().contains("working directory"), "{error}");
}
