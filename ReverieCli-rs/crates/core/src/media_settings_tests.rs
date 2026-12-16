use super::*;

fn store(root: &std::path::Path, value: &Value) -> ConfigStore {
    let path = root.join("config.json");
    fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    ConfigStore::at(path)
}

#[test]
fn preview_does_not_initialize_missing_configuration() {
    let temp = tempfile::tempdir().unwrap();
    let store = ConfigStore::at(temp.path().join("missing/config.json"));
    assert_eq!(inspect(&store).unwrap()["migration"]["required"], false);
    assert!(!store.path.parent().unwrap().exists());
}

#[test]
fn migration_preserves_original_bytes_unknowns_and_independent_connections() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(
        temp.path(),
        &json!({"unknown":{"bytes":"中文\r\n😀"},
        "text_to_image":{"active_source":"aihubmix","extra":[1,2],"aihubmix":{"api_key":"image-secret","default_model":"image"}},
        "agnes":{"api_key":"video-secret"},"text_to_video":{"active_source":"agnes","agnes":{"default_model":"video"}}}),
    );
    let original = fs::read(&store.path).unwrap();
    let preview = inspect(&store).unwrap();
    assert!(!serde_json::to_string(&preview).unwrap().contains("secret"));
    let digest = preview["migration"]["config_digest"].as_str().unwrap();
    assert!(migrate(&store, digest, false).is_err());
    assert_eq!(fs::read(&store.path).unwrap(), original);
    let result = migrate(&store, digest, true).unwrap();
    assert_eq!(result["migration"]["required"], false);
    let saved = store.load().unwrap();
    assert_eq!(saved["text_to_image"]["api_key"], "image-secret");
    assert_eq!(saved["text_to_video"]["api_key"], "video-secret");
    assert_eq!(saved["text_to_video"]["api_format"], "agnes");
    assert_eq!(
        saved["text_to_image"]["legacy_configuration"]["extra"],
        json!([1, 2])
    );
    assert_eq!(saved["unknown"]["bytes"], "中文\r\n😀");
    let backups = fs::read_dir(temp.path().join("backups"))
        .unwrap()
        .collect::<std::io::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(backups[0].path()).unwrap(), original);
    let current = result["migration"]["config_digest"].as_str().unwrap();
    assert!(migrate(&store, current, true).is_ok());
    assert_eq!(
        fs::read_dir(temp.path().join("backups")).unwrap().count(),
        1
    );
}

#[test]
fn stale_preview_and_invalid_patch_leave_config_and_backup_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(temp.path(), &json!({"unknown":true}));
    let digest = inspect(&store).unwrap()["migration"]["config_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    let original = fs::read(&store.path).unwrap();
    for edits in [
        json!({"unexpected":true}),
        json!({"enabled":"true"}),
        json!({"api_format":"agnes"}),
        json!({"api_key":"bad\r\nheader"}),
        json!({"base_url":"https://user:password@fixture.invalid/v1"}),
    ] {
        assert!(
            patch(
                &store,
                "text_to_image",
                edits.as_object().unwrap(),
                &[],
                &digest
            )
            .is_err()
        );
        assert_eq!(fs::read(&store.path).unwrap(), original);
        assert!(!temp.path().join("backups").exists());
    }
    fs::write(&store.path, b"{\"unknown\":true }\n").unwrap();
    let after = fs::read(&store.path).unwrap();
    assert!(
        patch(
            &store,
            "text_to_image",
            json!({"default_model":"next"}).as_object().unwrap(),
            &[],
            &digest
        )
        .is_err()
    );
    assert_eq!(fs::read(&store.path).unwrap(), after);
    assert!(!temp.path().join("backups").exists());
}

#[test]
fn patch_preserves_omitted_secret_and_unknown_fields_and_requires_explicit_clear() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(
        temp.path(),
        &json!({"text_to_image":{"enabled":false,"api_key":"saved-secret","unknown":{"retain":true}}}),
    );
    for value in [json!(null), json!("")] {
        let digest = inspect(&store).unwrap()["migration"]["config_digest"]
            .as_str()
            .unwrap()
            .to_owned();
        patch(
            &store,
            "text_to_image",
            json!({"api_key":value,"default_model":"chosen"})
                .as_object()
                .unwrap(),
            &[],
            &digest,
        )
        .unwrap();
        assert_eq!(
            store.load().unwrap()["text_to_image"]["api_key"],
            "saved-secret"
        );
        assert_eq!(
            store.load().unwrap()["text_to_image"]["unknown"]["retain"],
            true
        );
    }
    let digest = inspect(&store).unwrap()["migration"]["config_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    patch(
        &store,
        "text_to_image",
        &Map::new(),
        &["api_key".into()],
        &digest,
    )
    .unwrap();
    assert_eq!(store.load().unwrap()["text_to_image"]["api_key"], "");
}

#[test]
fn explicit_legacy_conversion_retains_unsupported_diagnostics_and_original_data() {
    let temp = tempfile::tempdir().unwrap();
    let original =
        json!({"text_to_image":{"active_source":"local","local":{"checkpoint":"user-owned"}}});
    let store = store(temp.path(), &original);
    let digest = inspect(&store).unwrap()["migration"]["config_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(patch(&store, "text_to_image", &Map::new(), &[], &digest).is_err());
    let result = migrate(&store, &digest, true).unwrap();
    assert_eq!(result["text_to_image"]["enabled"], false);
    assert!(
        result["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["code"] == "legacy_local_unsupported")
    );
    assert_eq!(
        store.load().unwrap()["text_to_image"]["legacy_configuration"],
        original["text_to_image"]
    );
}

#[test]
fn competing_config_writers_have_one_digest_winner_and_preserve_unknown_data() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(
        temp.path(),
        &json!({"unknown":{"keep":true},"text_to_image":{"enabled":false}}),
    );
    let digest = inspect(&store).unwrap()["migration"]["config_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    let start = std::sync::Arc::new(std::sync::Barrier::new(2));
    let mut jobs = Vec::new();
    for model in ["first", "second"] {
        let path = store.path.clone();
        let digest = digest.clone();
        let start = start.clone();
        jobs.push(std::thread::spawn(move || {
            start.wait();
            patch(
                &ConfigStore::at(path),
                "text_to_image",
                json!({"default_model":model}).as_object().unwrap(),
                &[],
                &digest,
            )
            .is_ok()
        }));
    }
    assert_eq!(
        jobs.into_iter()
            .map(|job| usize::from(job.join().unwrap()))
            .sum::<usize>(),
        1
    );
    let saved = store.load().unwrap();
    assert_eq!(saved["unknown"]["keep"], true);
    assert!(
        ["first", "second"]
            .iter()
            .any(|model| saved["text_to_image"]["default_model"] == *model)
    );
    assert_eq!(
        fs::read_dir(temp.path().join("backups")).unwrap().count(),
        1
    );
}

#[test]
fn scope_activation_automatically_converts_compatible_config_once_with_exact_backup() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(
        temp.path(),
        &json!({"text_to_image":{"active_source":"aihubmix","aihubmix":{"api_key":"synthetic","default_model":"original"}}}),
    );
    let original = fs::read(&store.path).unwrap();
    assert!(auto_migrate(&store).unwrap());
    assert_eq!(
        store.load().unwrap()["text_to_image"]["default_model"],
        "original"
    );
    assert_eq!(
        store.load().unwrap()["text_to_image"]["api_format"],
        "openai"
    );
    assert!(!auto_migrate(&store).unwrap());
    let files = fs::read_dir(temp.path().join("backups"))
        .unwrap()
        .collect::<io::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(files[0].path()).unwrap(), original);
}

#[test]
fn automatic_conversion_resolves_only_declared_profile_and_binds_its_changes() {
    let temp = tempfile::tempdir().unwrap();
    let store = store(
        temp.path(),
        &json!({"provider_files":{"agnes":"Agnes.json"},"text_to_video":{"active_source":"agnes","agnes":{"default_model":"same-model"}}}),
    );
    fs::create_dir(temp.path().join("Providers")).unwrap();
    let profile = temp.path().join("Providers/Agnes.json");
    fs::write(
        &profile,
        br#"{"provider_id":"agnes","chat":{"api_key":"original-key"}}"#,
    )
    .unwrap();
    let preview = inspect(&store).unwrap();
    let digest = preview["migration"]["config_digest"].as_str().unwrap();
    fs::write(
        &profile,
        br#"{"provider_id":"agnes","chat":{"api_key":"changed-key"}}"#,
    )
    .unwrap();
    assert!(migrate(&store, digest, true).is_err());
    assert!(auto_migrate(&store).unwrap());
    assert_eq!(
        store.load().unwrap()["text_to_video"]["api_key"],
        "changed-key"
    );
    assert_eq!(
        store.load().unwrap()["text_to_video"]["default_model"],
        "same-model"
    );
    assert_eq!(
        fs::read(&profile).unwrap(),
        br#"{"provider_id":"agnes","chat":{"api_key":"changed-key"}}"#
    );
}
