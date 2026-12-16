use super::{AgentPlan, package};
use crate::{
    Result,
    subagents::{SubagentDefinition, SubagentSpec},
};
use serde_json::{Value, json};

/// Provenance only; the host retains the captured native lease and tool policy.
pub(crate) fn subagent_definition(
    plan: &AgentPlan,
    model_ref: &Value,
    child_mode: &str,
) -> Result<SubagentDefinition> {
    if !model_ref.is_object() || model_ref.as_object().unwrap().is_empty() {
        return Err("A host-resolved Subagent model reference is required.".into());
    }
    let id = format!(
        "plugin-{}",
        package::digest(plan.definition.qualified_name.as_bytes())
    );
    let spec = SubagentSpec::from_value(
        &json!({"id":id,"name":plan.definition.qualified_name,
            "mode":child_mode,"model_ref":model_ref}),
        &id,
    )?;
    Ok(SubagentDefinition {
        spec,
        source: json!({"kind":"plugin","identity":plan.definition.identity.public(),
            "qualified_name":plan.definition.qualified_name,"body":plan.definition.body,
            "configuration":plan.definition.configuration}),
    })
}

#[cfg(test)]
mod tests {
    use super::subagent_definition;
    use crate::{
        Result,
        plugins::{
            PluginLease, PluginStore,
            components::{AgentPlan, ComponentScope, agent_definitions, resolve_agent},
        },
        subagents::{AgentDefinitions, Roster, SubagentDefinition, SubagentOwner},
    };
    use reverie_protocol::{
        ActivatePluginRequest, PluginControlRequest, PluginSourceKind, PluginSourceRequest,
        PreparePluginRequest,
    };
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{collections::BTreeSet, fs, path::PathBuf, sync::Arc};
    use tokio_util::sync::CancellationToken;

    struct Fixture {
        _directory: tempfile::TempDir,
        app: PathBuf,
        source: PathBuf,
        plugin_name: String,
        store: PluginStore,
    }

    impl Fixture {
        async fn new(plugin_name: &str, configuration: &Value, body: &str) -> Self {
            let root = std::env::var_os("REVERIE_PLUGIN_COMPONENT_TEST_ROOT")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    std::env::current_dir()
                        .unwrap()
                        .join(".runtime/plugin-agent-definition-tests")
                });
            fs::create_dir_all(&root).unwrap();
            let directory = tempfile::tempdir_in(root).unwrap();
            let app = directory.path().join("app");
            let source = directory.path().join("source");
            fs::create_dir_all(source.join("agents")).unwrap();
            let store = PluginStore::new(&app).unwrap();
            let fixture = Self {
                _directory: directory,
                app,
                source,
                plugin_name: plugin_name.into(),
                store,
            };
            let candidate = fixture.install("1.0.0", configuration, body, None).await;
            fixture.control(
                "setPluginTrust",
                json!({"pluginId":candidate["plugin_id"],"trusted":true,
                    "candidate_sha256":candidate["candidate"]["sha256"],
                    "approval_profile_sha256":candidate["candidate"]["approval_profile_sha256"]}),
            );
            fixture.control(
                "setPluginEnabled",
                json!({"pluginId":candidate["plugin_id"],"enabled":true}),
            );
            fixture
        }

        fn control(&self, action: &str, value: Value) {
            let request: PluginControlRequest = serde_json::from_value(value).unwrap();
            self.store.control(action, request).unwrap();
        }

        async fn install(
            &self,
            version: &str,
            configuration: &Value,
            body: &str,
            id: Option<&str>,
        ) -> Value {
            fs::write(
                self.source.join("plugin.json"),
                serde_json::to_vec(
                    &json!({"name":self.plugin_name,"version":version,"license":"MIT"}),
                )
                .unwrap(),
            )
            .unwrap();
            fs::write(
                self.source.join("LICENSE"),
                "MIT; first-party adapter fixture.\n",
            )
            .unwrap();
            fs::write(
                self.source.join("agents/reviewer.md"),
                format!(
                    "---\n{}\n---\n{body}",
                    serde_json::to_string(configuration).unwrap()
                ),
            )
            .unwrap();
            let candidate = self
                .store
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
                .unwrap();
            self.store
                .activate(ActivatePluginRequest {
                    plugin_id: candidate["plugin_id"].as_str().unwrap().into(),
                    candidate_sha256: candidate["candidate"]["sha256"].as_str().unwrap().into(),
                    approved_sha256: Some(
                        candidate["candidate"]["sha256"].as_str().unwrap().into(),
                    ),
                    approved_profile_sha256: Some(
                        candidate["candidate"]["approval_profile_sha256"]
                            .as_str()
                            .unwrap()
                            .into(),
                    ),
                    expected_revision: None,
                })
                .unwrap();
            candidate
        }

        fn plan(&self) -> (Arc<PluginLease>, AgentPlan) {
            let owner = self.store.leases(&self.app, &|| false).unwrap().remove(0);
            let owners = [owner.clone()];
            let definition = agent_definitions(&owners, "reverie").unwrap().remove(0);
            let scope = ComponentScope {
                mode: "reverie".into(),
                available_tools: BTreeSet::from(["read_file".into(), "create_file".into()]),
                ..ComponentScope::default()
            };
            let plan = resolve_agent(&owners, &definition.qualified_name, &scope)
                .unwrap()
                .unwrap();
            (owner, plan)
        }
    }

    fn reference() -> Value {
        json!({"source":"custom","index":7,"model":"host-selected-model",
            "display_name":"Host B","profile_id":"host-profile","provider_id":"host-provider"})
    }

    #[tokio::test]
    async fn portable_identity_uses_the_full_qualified_utf8_name_deterministically() {
        let fixture = Fixture::new("adapter", &json!({"name":"reviewer"}), "Review.\n").await;
        let (_, plan) = fixture.plan();
        let first = subagent_definition(&plan, &reference(), "reverie").unwrap();
        let second = subagent_definition(&plan, &reference(), "reverie").unwrap();
        let expected = format!(
            "plugin-{}",
            Sha256::digest(plan.definition.qualified_name.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        assert_eq!(first.spec.id, expected);
        assert_eq!(first.spec.id.len(), 71);
        assert!(first.spec.id.is_ascii());
        assert_eq!(first.spec.name, plan.definition.qualified_name);
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            serde_json::to_value(&second).unwrap()
        );
        assert!(first.spec.created_at.is_empty());
        assert!(first.spec.updated_at.is_empty());
    }

    #[tokio::test]
    async fn unicode_and_long_names_keep_the_complete_display_and_portable_id() {
        let plugin_name = "扩展🦀".repeat(64);
        let agent_name = "审阅员🧪".repeat(64);
        let fixture = Fixture::new(&plugin_name, &json!({"name":agent_name}), "Unicode.\n").await;
        let (_, plan) = fixture.plan();
        assert!(plan.definition.qualified_name.len() > 128);
        let definition = subagent_definition(&plan, &reference(), "reverie").unwrap();
        assert_eq!(definition.spec.name, plan.definition.qualified_name);
        assert_eq!(definition.spec.id.len(), 71);
        assert!(
            definition
                .spec
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        );
        assert_eq!(definition.source["identity"]["plugin_name"], plugin_name);
        assert_eq!(definition.source["identity"]["name"], agent_name);
    }

    #[tokio::test]
    async fn a_new_package_version_changes_provenance_but_keeps_the_qualified_id() {
        let configuration = json!({"name":"reviewer","tools":[]});
        let fixture = Fixture::new("adapter", &configuration, "Original version.\n").await;
        let (old_owner, old_plan) = fixture.plan();
        let old = subagent_definition(&old_plan, &reference(), "reverie").unwrap();
        fixture
            .install(
                "2.0.0",
                &configuration,
                "New version.\n",
                Some(&old_owner.id),
            )
            .await;
        let (new_owner, new_plan) = fixture.plan();
        let new = subagent_definition(&new_plan, &reference(), "reverie").unwrap();
        assert_eq!(
            old_plan.definition.qualified_name,
            new_plan.definition.qualified_name
        );
        assert_eq!(old.spec.id, new.spec.id);
        assert_eq!(old.source["identity"]["version"], "1.0.0");
        assert_eq!(new.source["identity"]["version"], "2.0.0");
        assert_ne!(
            old.source["identity"]["package_sha256"],
            new.source["identity"]["package_sha256"]
        );
        assert_ne!(
            old.source["identity"]["content_sha256"],
            new.source["identity"]["content_sha256"]
        );
        assert_eq!(old.source["body"], "Original version.\n");
        assert_eq!(new.source["body"], "New version.\n");
        assert!(Arc::ptr_eq(&old_plan.definition.owner, &old_owner));
        assert!(Arc::ptr_eq(&new_plan.definition.owner, &new_owner));
        assert!(!Arc::ptr_eq(&old_owner, &new_owner));
    }

    #[tokio::test]
    async fn exact_provenance_preserves_body_configuration_and_the_original_native_plan() {
        let configuration = json!({"name":"reviewer","tools":[],"model":"unselected-plugin-hint",
            "memory":{"unknown-field":[null,{"scopes":["untrusted-data"],"owner":"not-authority"}]}});
        let body = "  原文🙂\r\nroot=${CLAUDE_PLUGIN_ROOT}\n\tEND  \n";
        let fixture = Fixture::new("adapter", &configuration, body).await;
        let (owner, plan) = fixture.plan();
        assert_ne!(plan.system_prompt, plan.definition.body);
        let definition = subagent_definition(&plan, &reference(), "reverie").unwrap();
        assert_eq!(
            definition.source,
            json!({"kind":"plugin","identity":plan.definition.identity.public(),
            "qualified_name":plan.definition.qualified_name,"body":body,"configuration":configuration})
        );
        assert_eq!(plan.definition.body, body);
        assert_eq!(plan.definition.configuration, configuration);
        assert_eq!(plan.tools.allow.as_deref(), Some(&[][..]));
        assert!(plan.tools.tools.is_empty());
        assert!(Arc::ptr_eq(&plan.definition.owner, &owner));
        assert_eq!(
            plan.requested_model.as_deref(),
            Some("unselected-plugin-hint")
        );
        for key in ["owner", "scopes", "permissions", "slots", "grant", "tools"] {
            assert!(definition.source.get(key).is_none());
        }
    }

    #[tokio::test]
    async fn the_host_reference_and_supported_child_mode_are_used_without_model_selection() {
        let fixture = Fixture::new(
            "adapter",
            &json!({"name":"reviewer","model":"unselected-plugin-hint"}),
            "Review.\n",
        )
        .await;
        let (_, plan) = fixture.plan();
        let model_ref = reference();
        for (requested, expected) in [
            ("reverie", "reverie"),
            ("computer-controller", "reverie"),
            ("writer", "writer"),
            ("atlas", "reverie-atlas"),
            ("gamer", "reverie-gamer"),
        ] {
            let definition = subagent_definition(&plan, &model_ref, requested).unwrap();
            assert_eq!(definition.spec.model_ref, model_ref);
            assert_eq!(definition.spec.mode, expected);
        }
        assert_eq!(
            plan.requested_model.as_deref(),
            Some("unselected-plugin-hint")
        );
        assert_eq!(model_ref, reference());
    }

    #[tokio::test]
    async fn invalid_or_empty_references_are_rejected_without_any_implicit_fallback() {
        let fixture = Fixture::new(
            "adapter",
            &json!({"name":"reviewer","model":"configured-hint"}),
            "Review.\n",
        )
        .await;
        let (_, plan) = fixture.plan();
        for invalid in [
            Value::Null,
            json!({}),
            json!([]),
            json!([reference()]),
            json!("inherit"),
            json!(false),
            json!(7),
        ] {
            assert!(
                subagent_definition(&plan, &invalid, "reverie").is_err(),
                "{invalid}"
            );
        }
    }

    #[tokio::test]
    async fn unsupported_child_modes_are_rejected_by_the_existing_spec_contract() {
        let fixture = Fixture::new("adapter", &json!({"name":"reviewer"}), "Review.\n").await;
        let (_, plan) = fixture.plan();
        for mode in ["aio", "full_control", "unknown-workflow"] {
            assert!(
                subagent_definition(&plan, &reference(), mode).is_err(),
                "{mode}"
            );
        }
    }

    struct Definitions(SubagentDefinition);
    impl AgentDefinitions for Definitions {
        fn definitions(&self, _owner: &SubagentOwner) -> Result<Vec<SubagentDefinition>> {
            Ok(vec![self.0.clone()])
        }
    }

    #[tokio::test]
    async fn an_existing_roster_collision_is_rejected_without_renaming() {
        let fixture = Fixture::new("adapter", &json!({"name":"reviewer"}), "Review.\n").await;
        let (_, plan) = fixture.plan();
        let definition = subagent_definition(&plan, &reference(), "reverie").unwrap();
        let configured_id = definition.spec.id.to_ascii_uppercase();
        let mut roster = Roster::from_config(&json!({"subagents":{"agents":[{
            "id":configured_id,"name":"existing configured agent","model_ref":reference()}]}}))
        .unwrap();
        let before = roster.section();
        let owner = SubagentOwner::new(&fixture.app, &fixture.app, None, "parent", "run").unwrap();
        assert!(
            roster
                .add_definitions(&Definitions(definition), &owner)
                .is_err()
        );
        assert_eq!(roster.section(), before);
        assert_eq!(roster.specs().len(), 1);
        assert_eq!(roster.specs()[0].id, configured_id);
    }
}
