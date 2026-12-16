use crate::{Kernel, Result, models, modes, skills};
use reverie_protocol::SessionPage;
use serde_json::{Map, Value, json};

impl Kernel {
    pub(crate) fn create_session(
        &mut self,
        name: Option<&str>,
        source_session_id: Option<&str>,
        configuration: Option<&Value>,
    ) -> Result<SessionPage> {
        if self.assistant_mode && (source_session_id.is_some() || configuration.is_some()) {
            return Err("Fresh sessions are not supported for AiO conversations.".into());
        }
        let source = if let Some(id) = source_session_id {
            Some(self.session_store()?.page(id, None, 1)?)
        } else {
            None
        };
        let defaults = self.scoped_effective()?;
        let saved = configuration.or_else(|| {
            source
                .as_ref()
                .and_then(|page| page.metadata.get("runtime_config"))
        });
        let mut snapshot = saved.cloned().unwrap_or_else(|| models::capture(&defaults));
        let pins = if let Some(saved) = saved.filter(|value| value.get("pinned_skills").is_some()) {
            skills::SkillPins::from_saved(saved)?
        } else if let Some(page) = source
            .as_ref()
            .filter(|page| page.metadata.contains_key("pinned_skills"))
        {
            skills::SkillPins::from_saved(&json!(page.metadata))?
        } else {
            self.skill_pins(None)?
        };
        let resolved = models::resolve(&defaults, &snapshot)?;
        let mode = match resolved.get("mode") {
            Some(mode) => mode.as_str().ok_or("Conversation mode must be a name.")?,
            None => "reverie",
        };
        modes::normalize(mode)?;
        snapshot = models::without_secrets(&snapshot);
        snapshot["pinned_skills"] = json!(pins.names);
        snapshot["pinned_skill_bindings"] = json!(pins.bindings);
        // Only durable configuration is inherited; run and context state belong to the source.
        let metadata = Map::from_iter([
            ("runtime_config".into(), snapshot),
            ("pinned_skills".into(), json!(pins.names)),
            ("pinned_skill_bindings".into(), json!(pins.bindings)),
        ]);
        self.session_store()?.create(name, metadata)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, tempfile::TempDir, Kernel) {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        (project, app, kernel)
    }

    fn snapshot(kernel: &Kernel, mode: &str) -> Value {
        let mut value = models::capture(&kernel.scoped_effective().unwrap());
        value["settings"]["mode"] = json!(mode);
        value
    }

    #[test]
    fn session_experimental_switches_are_isolated_and_survive_reopening() {
        let (project, app, mut kernel) = fixture();
        let first = kernel.create_session(None, None, None).unwrap();
        let other = kernel.create_session(None, None, None).unwrap();
        let config_before = std::fs::read(&kernel.config.path).ok();
        for key in ["thinking_tool", "api_compatibility"] {
            let reply = kernel.dispatch(reverie_protocol::Request {
                id: json!(key),
                action: "setSetting".into(),
                payload: json!({"sessionId":first.id,"key":key,"value":true}),
            });
            assert_eq!(reply.kind, "setting.updated", "{reply:?}");
            assert_eq!(kernel.effective_config(Some(&first.id)).unwrap()[key], true);
            assert_eq!(
                kernel.effective_config(Some(&other.id)).unwrap()[key],
                false
            );
        }
        let saved = kernel
            .session_store()
            .unwrap()
            .page(&first.id, None, 1)
            .unwrap();
        let other_saved = kernel
            .session_store()
            .unwrap()
            .page(&other.id, None, 1)
            .unwrap();
        assert_eq!(saved.revision, first.revision + 2);
        assert_eq!(other_saved.revision, other.revision);
        assert_eq!(other_saved.metadata, other.metadata);
        assert_eq!(std::fs::read(&kernel.config.path).ok(), config_before);
        drop(kernel);
        let mut cold = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        let reopened = cold
            .session_store()
            .unwrap()
            .page(&first.id, None, 1)
            .unwrap();
        assert_eq!(reopened.metadata, saved.metadata);
        assert_eq!(reopened.revision, saved.revision);
        for key in ["thinking_tool", "api_compatibility"] {
            assert_eq!(cold.effective_config(Some(&first.id)).unwrap()[key], true);
            assert_eq!(cold.effective_config(Some(&other.id)).unwrap()[key], false);
        }
    }

    #[test]
    fn missing_model_does_not_hide_the_saved_conversation_configuration() {
        let (_project, _app, mut kernel) = fixture();
        kernel
            .config
            .update(|fields| {
                fields.insert(
                    "models".into(),
                    json!([{"model":"saved","profile_id":"saved"}]),
                );
                fields.insert("active_model_source".into(), json!("standard"));
                fields.insert("active_model_index".into(), json!(0));
                Ok(())
            })
            .unwrap();
        let page = kernel.create_session(None, None, None).unwrap();
        kernel
            .config
            .update(|fields| {
                fields.insert("models".into(), json!([]));
                Ok(())
            })
            .unwrap();
        let reply = serde_json::to_value(kernel.dispatch(reverie_protocol::Request {
            id: json!("inspect-missing"),
            action: "getConversationConfig".into(),
            payload: json!({"sessionId":page.id}),
        }))
        .unwrap();
        assert_eq!(reply["type"], "conversation.config", "{reply}");
        assert_eq!(reply["configuration"], page.metadata["runtime_config"]);
        assert_eq!(reply["revision"], page.revision);
        assert!(reply["active_model"].is_null());
        assert!(reply["models"]["active_model"].is_null());
        assert!(!reply["error"].as_str().unwrap().is_empty());
        assert!(
            models::resolve(&kernel.scoped_effective().unwrap(), &reply["configuration"]).is_err()
        );
        let after = kernel
            .session_store()
            .unwrap()
            .page(&page.id, None, 1)
            .unwrap();
        assert_eq!(after.revision, page.revision);
        assert_eq!(after.metadata, page.metadata);
        let invalid = serde_json::to_value(kernel.dispatch(reverie_protocol::Request {
            id:json!("replace-missing"), action:"getConversationConfig".into(),
            payload:json!({"sessionId":page.id,"revision":page.revision,"configuration":reply["configuration"]}),
        })).unwrap();
        assert_eq!(invalid["type"], "error");
        assert_eq!(
            kernel
                .session_store()
                .unwrap()
                .page(&page.id, None, 1)
                .unwrap()
                .revision,
            page.revision
        );
    }

    #[test]
    fn fresh_sessions_keep_one_pin_source_and_do_not_borrow_bindings_for_explicit_names() {
        let (_project, _app, mut kernel) = fixture();
        let binding = json!({"research":{"kind":"local","scope":"User","path":"canonical/research/SKILL.md"}});
        let draft = kernel.project_data_dir.join("desktop/draft-skills.json");
        crate::config::atomic_json(
            &draft,
            &json!({"pinned_skills":["Research"],"pinned_skill_bindings":binding}),
        )
        .unwrap();
        let source = kernel.create_session(None, None, None).unwrap();
        for page in [
            source.clone(),
            kernel.create_session(None, Some(&source.id), None).unwrap(),
        ] {
            assert_eq!(page.metadata["pinned_skill_bindings"], binding);
            assert_eq!(
                page.metadata["runtime_config"]["pinned_skill_bindings"],
                binding
            );
            assert_eq!(
                kernel.skill_pins(Some(&page.id)).unwrap().names,
                ["Research"]
            );
        }
        let mut explicit = snapshot(&kernel, "reverie");
        explicit["pinned_skills"] = json!(["Research"]);
        explicit
            .as_object_mut()
            .unwrap()
            .remove("pinned_skill_bindings");
        let fresh = kernel
            .create_session(None, Some(&source.id), Some(&explicit))
            .unwrap();
        assert_eq!(fresh.metadata["pinned_skill_bindings"], json!({}));
        assert!(
            kernel
                .skill_pins(Some(&fresh.id))
                .unwrap()
                .bindings
                .is_empty()
        );
        assert_eq!(
            kernel
                .session_store()
                .unwrap()
                .page(&source.id, None, 1)
                .unwrap()
                .metadata,
            source.metadata
        );
        let before = kernel.session_store().unwrap().list().unwrap();
        explicit["pinned_skill_bindings"] = json!({"research":{"kind":"untrusted"}});
        assert!(
            kernel
                .create_session(None, Some(&source.id), Some(&explicit))
                .is_err()
        );
        assert_eq!(kernel.session_store().unwrap().list().unwrap(), before);
    }

    #[test]
    fn fresh_inherits_configuration_and_pins_without_history_or_runtime_metadata() {
        let (_project, _app, mut kernel) = fixture();
        let mut configuration = snapshot(&kernel, "writer");
        configuration["pinned_skills"] = json!(["unavailable-writer-skill"]);
        configuration["rules"] = json!("Preserve the source's writing rules.");
        let source = kernel
            .session_store()
            .unwrap()
            .create(
                Some("Source"),
                Map::from_iter([
                    ("runtime_config".into(), configuration.clone()),
                    ("pinned_skills".into(), json!(["stale-metadata-pin"])),
                    ("prompt_run".into(), json!({"state":"interrupted"})),
                    (
                        "context_projection".into(),
                        json!({"summary":"source context"}),
                    ),
                    ("aio_task".into(), json!({"id":"source-task"})),
                ]),
            )
            .unwrap();
        kernel
            .session_store()
            .unwrap()
            .append(
                &source.id,
                "seed",
                &[json!({"role":"user","content":"Original 中文😀"})],
            )
            .unwrap();
        let original = kernel
            .session_store()
            .unwrap()
            .page(&source.id, None, 60)
            .unwrap();
        let fresh = kernel
            .create_session(Some("Fresh"), Some(&source.id), None)
            .unwrap();
        assert_ne!(fresh.id, source.id);
        assert_eq!(fresh.total, 0);
        assert!(fresh.messages.is_empty());
        assert_eq!(fresh.revision, 1);
        assert_eq!(fresh.metadata["runtime_config"], configuration);
        assert_eq!(
            fresh.metadata["pinned_skills"],
            json!(["unavailable-writer-skill"])
        );
        for key in ["prompt_run", "context_projection", "aio_task"] {
            assert!(!fresh.metadata.contains_key(key));
        }
        let source_after = kernel
            .session_store()
            .unwrap()
            .page(&source.id, None, 60)
            .unwrap();
        assert_eq!(source_after.messages, original.messages);
        assert_eq!(source_after.metadata, original.metadata);
        assert_eq!(source_after.revision, original.revision);
    }

    #[test]
    fn explicit_configuration_wins_and_is_redacted_before_persistence_and_restart() {
        let (project, app, mut kernel) = fixture();
        let inherited = snapshot(&kernel, "writer");
        let source = kernel.create_session(None, None, Some(&inherited)).unwrap();
        let mut explicit = snapshot(&kernel, "atlas");
        explicit["pinned_skills"] = json!([]);
        explicit["model_settings"] = json!({"api_key":"not-for-storage","safe":"preserved"});
        let fresh = kernel
            .create_session(None, Some(&source.id), Some(&explicit))
            .unwrap();
        assert_eq!(
            fresh.metadata["runtime_config"]["settings"]["mode"],
            "atlas"
        );
        assert_eq!(fresh.metadata["pinned_skills"], json!([]));
        assert_eq!(
            fresh.metadata["runtime_config"]["model_settings"],
            json!({"safe":"preserved"})
        );
        let id = fresh.id;
        drop(kernel);
        let mut restarted =
            Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        let loaded = restarted
            .session_store()
            .unwrap()
            .page(&id, None, 60)
            .unwrap();
        assert_eq!(loaded.total, 0);
        assert_eq!(
            loaded.metadata["runtime_config"],
            fresh.metadata["runtime_config"]
        );
        assert_eq!(
            restarted.effective_config(Some(&id)).unwrap()["mode"],
            "atlas"
        );
    }

    #[test]
    fn fresh_uses_defaults_and_draft_pins_when_no_saved_configuration_exists() {
        let (_project, _app, mut kernel) = fixture();
        let draft = kernel.project_data_dir.join("desktop/draft-skills.json");
        std::fs::create_dir_all(draft.parent().unwrap()).unwrap();
        std::fs::write(&draft, br#"["Draft skill"]"#).unwrap();
        let expected = kernel.scoped_effective().unwrap()["mode"].clone();
        let fresh = kernel.create_session(None, None, None).unwrap();
        assert_eq!(
            fresh.metadata["runtime_config"]["settings"]["mode"],
            expected
        );
        assert_eq!(fresh.metadata["pinned_skills"], json!(["Draft skill"]));
        let legacy = kernel
            .session_store()
            .unwrap()
            .create(None, Map::new())
            .unwrap();
        let from_legacy = kernel.create_session(None, Some(&legacy.id), None).unwrap();
        assert_eq!(
            from_legacy.metadata["pinned_skills"],
            json!(["Draft skill"])
        );
    }

    #[test]
    fn fresh_legacy_configuration_without_mode_uses_reverie_without_rewriting_defaults() {
        for split in [false, true] {
            let (_project, _app, mut kernel) = fixture();
            let inventory = json!([{"model":"legacy-model","profile_id":"legacy-profile"}]);
            let mut defaults = json!({"active_model_source":"standard","active_model_index":0});
            if split {
                let profile = kernel
                    .config
                    .path
                    .parent()
                    .unwrap()
                    .join("Providers/standard.json");
                crate::config::atomic_json(
                    &profile,
                    &json!({"provider_id":"standard","models":inventory}),
                )
                .unwrap();
                defaults["provider_files"] = json!({"standard":"standard.json"});
            } else {
                defaults["models"] = inventory;
            }
            crate::config::atomic_json(&kernel.config.path, &defaults).unwrap();
            let original = std::fs::read(&kernel.config.path).unwrap();
            let fresh = kernel.create_session(None, None, None).unwrap();
            assert_eq!(
                fresh.metadata["runtime_config"]["model_ref"]["profile_id"],
                "legacy-profile"
            );
            let effective = kernel.effective_config(Some(&fresh.id)).unwrap();
            assert_eq!(kernel.workspace(&effective)["mode"], "reverie");
            assert_eq!(std::fs::read(&kernel.config.path).unwrap(), original);
        }
    }

    #[test]
    fn fresh_saved_snapshot_without_mode_retains_legacy_configuration_and_source() {
        let (_project, _app, mut kernel) = fixture();
        crate::config::atomic_json(&kernel.config.path, &json!({"models":[]})).unwrap();
        let mut configuration = models::capture(&kernel.scoped_effective().unwrap());
        configuration["rules"] = json!("Preserve legacy rules.");
        assert!(configuration["settings"].get("mode").is_none());
        let source = kernel
            .session_store()
            .unwrap()
            .create(
                None,
                Map::from_iter([("runtime_config".into(), configuration.clone())]),
            )
            .unwrap();
        for explicit in [false, true] {
            let fresh = kernel
                .create_session(None, Some(&source.id), explicit.then_some(&configuration))
                .unwrap();
            assert_eq!(fresh.metadata["runtime_config"], configuration);
            let effective = kernel.effective_config(Some(&fresh.id)).unwrap();
            assert_eq!(kernel.workspace(&effective)["mode"], "reverie");
        }
        let retained = kernel
            .session_store()
            .unwrap()
            .page(&source.id, None, 1)
            .unwrap();
        assert_eq!(retained.metadata, source.metadata);
        assert_eq!(retained.revision, source.revision);
    }

    #[test]
    fn fresh_explicit_invalid_modes_still_reject_without_creating_conversations() {
        let (_project, _app, mut kernel) = fixture();
        let defaults = kernel.scoped_effective().unwrap();
        let configuration = models::capture(&defaults);
        let before = kernel.session_store().unwrap().list().unwrap();
        for mode in [
            Value::Null,
            json!(true),
            json!(1),
            json!([]),
            json!({}),
            json!("unknown-mode"),
        ] {
            let mut invalid_defaults = defaults.clone();
            invalid_defaults["mode"] = mode.clone();
            crate::config::atomic_json(&kernel.config.path, &invalid_defaults).unwrap();
            assert!(kernel.create_session(None, None, None).is_err());
            crate::config::atomic_json(&kernel.config.path, &defaults).unwrap();
            let mut invalid_configuration = configuration.clone();
            invalid_configuration["settings"]["mode"] = mode;
            assert!(
                kernel
                    .create_session(None, None, Some(&invalid_configuration))
                    .is_err()
            );
            assert_eq!(kernel.session_store().unwrap().list().unwrap(), before);
        }
    }

    #[test]
    fn public_creation_uses_the_same_source_and_configuration_contract() {
        let (_project, _app, mut kernel) = fixture();
        let source_configuration = snapshot(&kernel, "writer");
        let source = kernel
            .create_session(None, None, Some(&source_configuration))
            .unwrap();
        let mut explicit = snapshot(&kernel, "atlas");
        explicit["pinned_skills"] = json!(["Research"]);
        let response = serde_json::to_value(kernel.dispatch(reverie_protocol::Request {
            id: json!("public-fresh"),
            action: "createSession".into(),
            payload: json!({"name":"Fresh public","sourceSessionId":source.id,"configuration":explicit}),
        }))
        .unwrap();
        assert_eq!(response["type"], "session.created", "{response}");
        assert_ne!(response["session"]["id"], source.id);
        assert_eq!(response["session"]["name"], "Fresh public");
        assert_eq!(response["session"]["total"], 0);
        assert_eq!(response["session"]["metadata"]["runtime_config"], explicit);
        let retained = kernel
            .session_store()
            .unwrap()
            .page(&source.id, None, 1)
            .unwrap();
        assert_eq!(retained.metadata["runtime_config"], source_configuration);
    }

    #[test]
    fn invalid_source_configuration_mode_and_pins_do_not_create_conversations() {
        let (_project, _app, mut kernel) = fixture();
        let source = kernel.create_session(None, None, None).unwrap();
        let before = kernel.session_store().unwrap().list().unwrap();
        assert!(
            kernel
                .create_session(None, Some("missing-source"), None)
                .is_err()
        );
        let mut invalid = snapshot(&kernel, "unknown-mode");
        assert!(
            kernel
                .create_session(None, Some(&source.id), Some(&invalid))
                .is_err()
        );
        invalid = snapshot(&kernel, "writer");
        invalid["model_ref"] =
            json!({"source":"standard","model":"missing-model","profile_id":"missing-profile"});
        assert!(
            kernel
                .create_session(None, Some(&source.id), Some(&invalid))
                .is_err()
        );
        for pins in [
            json!(["a", "b", "c", "d", "e"]),
            json!([42]),
            json!([""]),
            json!({}),
        ] {
            invalid = snapshot(&kernel, "writer");
            invalid["pinned_skills"] = pins;
            assert!(
                kernel
                    .create_session(None, Some(&source.id), Some(&invalid))
                    .is_err()
            );
        }
        assert!(
            kernel
                .create_session(None, None, Some(&Value::Null))
                .is_err()
        );
        assert_eq!(kernel.session_store().unwrap().list().unwrap(), before);
    }

    #[test]
    fn source_is_scoped_to_project_and_fresh_extensions_are_rejected_for_aio() {
        let (_project, _app, mut kernel) = fixture();
        let source = kernel.create_session(None, None, None).unwrap();
        let other = tempfile::tempdir().unwrap();
        kernel
            .configure_project(other.path().to_str().unwrap())
            .unwrap();
        assert!(kernel.create_session(None, Some(&source.id), None).is_err());
        kernel
            .configure_assistant(&json!({"assistantId":"aio"}))
            .unwrap();
        assert!(kernel.create_session(None, None, None).is_ok());
        let configuration = snapshot(&kernel, "aio");
        assert!(
            kernel
                .create_session(None, None, Some(&configuration))
                .is_err()
        );
        assert!(kernel.create_session(None, Some(&source.id), None).is_err());
    }
}
