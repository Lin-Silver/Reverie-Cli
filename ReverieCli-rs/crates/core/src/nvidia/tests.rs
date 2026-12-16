use super::*;
use crate::{Kernel, Result, config, models};
use serde_json::Map;

fn fixture(split: bool) -> (tempfile::TempDir, Kernel, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let kernel = Kernel::with_app_root(project, dir.path().join("app")).unwrap();
    let profile = kernel
        .config
        .path
        .parent()
        .unwrap()
        .join("Providers/nvidia.json");
    let mut root = json!({"mode":"reverie","auto_index":false,"active_model_source":"standard",
        "models":[{"model":"original","profile_id":"original-profile","api_key":"manual-fixture"}],
        "modelscope":{"api_key":"modelscope-fixture","private":"keep other source"},
        "nvidia":{"private":"keep provider metadata"}});
    if split {
        root.as_object_mut().unwrap().remove("nvidia");
        root["provider_files"] = json!({"nvidia":"nvidia.json"});
        config::atomic_json(
            &profile,
            &json!({"provider_id":"nvidia",
            "chat":{"private":"keep provider metadata"},"other":{"keep":true}}),
        )
        .unwrap();
    }
    config::atomic_json(&kernel.config.path, &root).unwrap();
    (dir, kernel, profile)
}

#[test]
fn nvidia_management_saves_inline_and_split_configuration_without_exposing_keys() -> Result<()> {
    for split in [false, true] {
        let (_dir, mut kernel, profile) = fixture(split);
        let (_, reply) = kernel.handle(
            "setProviderConfig",
            &json!({"source":"nvidia","patch":{
            "api_key":"nvidia-management-secret","api_url":"http://127.0.0.1:7001/nvidia/v1",
            "endpoint":"/custom/chat","timeout":70,"max_tokens":5000,"reasoning_budget":-1}}),
        )?;
        assert!(!reply.to_string().contains("nvidia-management-secret"));
        let effective = kernel.config.effective()?;
        assert_eq!(effective["active_model_source"], "standard");
        assert_eq!(effective["nvidia"]["api_key"], "nvidia-management-secret");
        assert_eq!(effective["nvidia"]["private"], "keep provider metadata");
        assert_eq!(effective["modelscope"]["api_key"], "modelscope-fixture");
        let (_, revealed) = kernel.handle(
            "revealProviderSecret",
            &json!({"kind":"provider","source":"nvidia"}),
        )?;
        assert_eq!(revealed["value"], "nvidia-management-secret");
        kernel.handle(
            "setProviderConfig",
            &json!({"source":"nvidia","patch":{"api_key":""}}),
        )?;
        assert_eq!(
            kernel.config.effective()?["nvidia"]["api_key"],
            "nvidia-management-secret"
        );
        kernel.handle(
            "setProviderConfig",
            &json!({"source":"nvidia","patch":{},"clearFields":["api_key"]}),
        )?;
        assert_eq!(kernel.config.effective()?["nvidia"]["api_key"], "");
        if split {
            assert!(kernel.config.load()?.get("nvidia").is_none());
            let saved: Value = serde_json::from_slice(&std::fs::read(&profile)?)?;
            assert_eq!(saved["other"], json!({"keep":true}));
            assert_eq!(saved["chat"]["timeout"], 70);
        }
    }
    Ok(())
}

#[test]
fn nvidia_selection_preserves_session_settings_and_resolves_current_credentials_after_restart()
-> Result<()> {
    let (_dir, mut kernel, _) = fixture(false);
    let original = models::capture(&kernel.config.effective()?);
    let page = kernel.session_store()?.create(
        Some("independent"),
        Map::from_iter([
            ("runtime_config".into(), original),
            ("private".into(), json!({"keep":["中文","😀"]})),
        ]),
    )?;
    let payload = json!({"source":"nvidia","modelId":"minimaxai/minimax-m3.1-flash",
        "reasoning":"xhigh","sessionId":page.id});
    let (_, reply) = kernel.handle("selectModel", &payload)?;
    assert_eq!(reply["selected"]["model"], "minimaxai/minimax-m3.1-flash");
    assert_eq!(
        kernel.config.effective()?["active_model_source"],
        "standard"
    );
    assert!(models::active(&kernel.effective_config(Some(&page.id))?).is_none());
    kernel.handle("setProviderConfig", &json!({"source":"nvidia","patch":{"api_key":"fresh-fixture","max_tokens":1234,"timeout":99}}))?;
    kernel.handle("selectModel", &json!({"source":"nvidia","modelId":"meta/muse-glimmer-30b","reasoning":"minimal","sessionId":page.id}))?;
    let saved = kernel.session_store()?.page(&page.id, None, 1)?;
    assert_eq!(saved.metadata["private"], json!({"keep":["中文","😀"]}));
    assert_eq!(
        saved.metadata["runtime_config"]["provider_settings"]["max_tokens"],
        16384
    );
    assert_eq!(
        saved.metadata["runtime_config"]["provider_settings"]["timeout"],
        60
    );
    assert!(
        !saved.metadata["runtime_config"]
            .to_string()
            .contains("fixture")
    );
    let mut restarted =
        Kernel::with_app_root(kernel.project_root.clone(), kernel.app_root.clone())?;
    let model = models::active(&restarted.effective_config(Some(&page.id))?).unwrap();
    assert_eq!(model["api_key"], "fresh-fixture");
    assert_eq!(model["max_tokens"], 16384);
    assert_eq!(model["extra_body"]["reasoning_effort"], "minimal");
    Ok(())
}

#[test]
fn nvidia_activation_freezes_legacy_defaults_before_switching_inline_and_split_sources()
-> Result<()> {
    for split in [false, true] {
        let (_dir, mut kernel, _) = fixture(split);
        let legacy = kernel.session_store()?.create(Some("legacy"), Map::new())?;
        let before = std::fs::read(&kernel.config.path)?;
        assert!(
            kernel
                .handle(
                    "selectModel",
                    &json!({"source":"nvidia","modelId":"missing/model"})
                )
                .is_err()
        );
        assert_eq!(std::fs::read(&kernel.config.path)?, before);
        assert!(
            kernel
                .session_store()?
                .page(&legacy.id, None, 1)?
                .metadata
                .get("runtime_config")
                .is_none()
        );
        kernel.handle(
            "selectModel",
            &json!({"source":"nvidia","modelId":"openai/gpt-oss-20b","reasoning":"low"}),
        )?;
        assert_eq!(kernel.config.effective()?["active_model_source"], "nvidia");
        let saved = kernel.session_store()?.page(&legacy.id, None, 1)?;
        assert_eq!(
            saved.metadata["runtime_config"]["model_ref"]["profile_id"],
            "original-profile"
        );
        assert_eq!(
            models::active(&kernel.effective_config(Some(&legacy.id))?).unwrap()["model"],
            "original"
        );
        let fresh = kernel.create_session(Some("new default"), None, None)?;
        assert_eq!(
            fresh.metadata["runtime_config"]["model_ref"]["source"],
            "nvidia"
        );
        assert_eq!(
            fresh.metadata["runtime_config"]["model_ref"]["model"],
            "openai/gpt-oss-20b"
        );
    }
    Ok(())
}

#[test]
fn nvidia_management_rejects_invalid_settings_atomically_and_preserves_split_identity() -> Result<()>
{
    let (_dir, mut kernel, profile) = fixture(true);
    kernel.handle(
        "setProviderConfig",
        &json!({"source":"nvidia","patch":{"api_key":"keep-fixture"}}),
    )?;
    for patch in [
        json!({"api_url":"file:///tmp/local"}),
        json!({"api_url":"https://user:pass@example.test/v1"}),
        json!({"api_url":"https://example.test/v1?key=secret"}),
        json!({"endpoint":"file:///tmp/local"}),
        json!({"timeout":1}),
        json!({"max_tokens":0}),
        json!({"reasoning_budget":-2}),
        json!({"api_key_env":"bad-name"}),
        json!({"unknown":true}),
    ] {
        let before = std::fs::read(&profile)?;
        assert!(
            kernel
                .handle(
                    "setProviderConfig",
                    &json!({"source":"nvidia","patch":patch})
                )
                .is_err(),
            "{patch}"
        );
        assert_eq!(std::fs::read(&profile)?, before);
    }
    config::atomic_json(
        &profile,
        &json!({"provider_id":"modelscope","chat":{"api_key":"foreign-fixture"}}),
    )?;
    let before = std::fs::read(&profile)?;
    assert!(
        kernel
            .handle(
                "setProviderConfig",
                &json!({"source":"nvidia","patch":{"api_key":"overwrite"}})
            )
            .is_err()
    );
    assert_eq!(std::fs::read(&profile)?, before);
    Ok(())
}

#[test]
fn nvidia_pinned_reviewer_uses_its_own_profile_and_output_cap() {
    use crate::approval_review::{ModelMode, ReviewConfig, select_model};
    let cfg = json!({"nvidia":{"api_key":"reviewer-fixture","selected_model_id":"meta/muse-glimmer-30b"}});
    let main = json!({"model":"main-model","provider":"openai-chat","base_url":"http://127.0.0.1/v1","api_key":"main-fixture","extra_body":{"main":true}});
    let review = ReviewConfig {
        model_mode: ModelMode::Custom,
        source: "nvidia".into(),
        model: "minimaxai/minimax-m3.1-flash".into(),
        max_tokens: 700,
        ..Default::default()
    };
    let selection = select_model(&cfg, &main, &review, None);
    let model = selection.request_model(&review).unwrap();
    assert_eq!(model["model"], "minimaxai/minimax-m3.1-flash");
    assert_eq!(model["api_key"], "reviewer-fixture");
    assert_eq!(model["max_tokens"], 700);
    assert_eq!(model["temperature"], 0);
    assert_eq!(
        model["extra_body"],
        json!({"chat_template_kwargs":{"reasoning_effort":"high"}})
    );
    assert!(selection.note.is_empty());
}

#[test]
fn nvidia_settings_reject_malformed_endpoints_without_partially_clearing_keys() {
    for payload in [
        json!({"patch":{"endpoint":"https://"}}),
        json!({"patch":{"endpoint":"https://user:pass@example.test/chat"}}),
        json!({"patch":{"endpoint":"relative/chat?api_key=private"}}),
        json!({"patch":{"api_key":123}}),
        json!({"patch":{},"clearFields":["api_key","other"]}),
    ] {
        let mut cfg = json!({"api_key":"preserved","metadata":{"keep":true}});
        let original = cfg.clone();
        assert!(patch(&mut cfg, &payload).is_err(), "{payload}");
        assert_eq!(cfg, original);
    }
    let mut cfg = json!({"api_key":"preserved"});
    patch(&mut cfg, &json!({"patch":{"endpoint":" default "}})).unwrap();
    assert_eq!(cfg["endpoint"], "");
    patch(
        &mut cfg,
        &json!({"patch":{"endpoint":" https://example.test/custom/chat "}}),
    )
    .unwrap();
    assert_eq!(cfg["endpoint"], "https://example.test/custom/chat");
}
