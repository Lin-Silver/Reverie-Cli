use super::*;

fn fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    for (scope, body) in [("user", "USER_BODY"), ("workspace", "WORKSPACE_BODY")] {
        let path = directory.path().join(scope).join("shared");
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("SKILL.md"),
            format!("---\nname: shared\ndescription: source binding fixture\n---\n{body}"),
        )
        .unwrap();
    }
    directory
}

fn catalog(root: &Path) -> SkillCatalog {
    SkillCatalog::scan(
        vec![
            Root {
                path: root.join("user"),
                label: "user".into(),
                scope: "User",
            },
            Root {
                path: root.join("workspace"),
                label: "workspace".into(),
                scope: "Workspace",
            },
        ],
        "reverie",
    )
}

fn selected(catalog: &SkillCatalog) -> SkillPins {
    SkillPins {
        names: vec!["shared".into()],
        bindings: BTreeMap::from([(
            "shared".into(),
            catalog.pin_binding("shared").unwrap().unwrap(),
        )]),
    }
}

#[test]
fn missing_selected_source_does_not_pin_or_load_the_same_name_fallback() {
    let directory = fixture();
    let original = catalog(directory.path());
    let pins = selected(&original);
    assert!(
        original
            .state_bound("reverie", &pins)
            .records
            .iter()
            .any(|row| row.scope == "User" && row.pinned)
    );
    fs::remove_file(directory.path().join("user/shared/SKILL.md")).unwrap();
    let refreshed = catalog(directory.path());
    let state = refreshed.state_bound("reverie", &pins);
    assert_eq!(state.pinned.names, ["shared"]);
    assert_eq!(state.pinned.keys, ["shared"]);
    assert_eq!(state.pinned.unresolved, ["shared"]);
    assert!(state.records.iter().all(|row| !row.pinned));
    let error = refreshed.guidance_bound(&pins, "work").unwrap_err();
    assert!(error.to_string().contains("unavailable"));
    assert!(error.to_string().contains("no matching source binding"));
    assert_eq!(
        refreshed.inspect_bound("shared", &pins).unwrap()["pinned"],
        false
    );
    assert_eq!(
        refreshed.inspect_bound("shared", &pins).unwrap()["body"],
        "WORKSPACE_BODY"
    );
}

#[test]
fn legacy_names_remain_unresolved_until_explicitly_reselected() {
    let directory = fixture();
    let catalog = catalog(directory.path());
    let mut pins = SkillPins::from_saved(&json!(["shared"])).unwrap();
    let state = catalog.state_bound("reverie", &pins);
    assert_eq!(state.pinned.names, ["shared"]);
    assert_eq!(state.pinned.keys, ["shared"]);
    assert!(state.records.iter().all(|row| !row.pinned));
    assert_eq!(
        catalog.state_bound("reverie", &pins).pinned.unresolved,
        ["shared"]
    );
    assert!(catalog.guidance_bound(&pins, "work").is_err());
    pins.bindings.insert(
        "shared".into(),
        catalog.pin_binding("shared").unwrap().unwrap(),
    );
    let (instructions, loaded) = catalog.guidance_bound(&pins, "work").unwrap();
    assert!(instructions.contains("USER_BODY"));
    assert_eq!(loaded[0]["complete"], true);
    assert!(
        catalog
            .state_bound("reverie", &pins)
            .pinned
            .unresolved
            .is_empty()
    );
}

#[test]
fn desktop_workspace_skill_pin_rejects_changed_or_substituted_copies() {
    let owner = fixture();
    let task = fixture();
    let repo = owner.path().canonicalize().unwrap();
    let tree = task.path().canonicalize().unwrap();
    for root in [&repo, &tree] {
        fs::remove_dir_all(root.join("user")).unwrap();
    }
    let original = selected(&catalog(&repo));
    let verified = |pins: &SkillPins| {
        let mut run = pins.clone();
        let execution = catalog(&tree);
        run.bind_checkout(&catalog(&repo), &repo, &tree);
        execution.guidance_bound(&run, "QUESTION").is_ok()
    };
    assert!(verified(&original));
    assert!(!verified(
        &SkillPins::from_saved(&json!(["shared"])).unwrap()
    ));
    let file = "workspace/shared/SKILL.md";
    fs::remove_file(tree.join(file)).unwrap();
    assert!(!verified(&original));
    fs::write(tree.join(file), "---\nname: shared\n---\nOTHER_BODY").unwrap();
    assert!(!verified(&original));
    fs::copy(repo.join(file), tree.join(file)).unwrap();
    fs::rename(tree.join("workspace/shared"), tree.join("workspace/other")).unwrap();
    assert!(!verified(&original));
    fs::rename(tree.join("workspace/other"), tree.join("workspace/shared")).unwrap();
    fs::remove_file(repo.join(file)).unwrap();
    assert!(!verified(&original));
}

#[test]
fn ordinary_body_refresh_keeps_identity_but_path_or_scope_change_does_not() {
    let directory = fixture();
    let pins = selected(&catalog(directory.path()));
    let saved = serde_json::to_vec(&pins.saved()).unwrap();
    let reopened = SkillPins::from_saved(&serde_json::from_slice(&saved).unwrap()).unwrap();
    fs::write(
        directory.path().join("user/shared/SKILL.md"),
        "---\nname: shared\n---\nUPDATED_BODY",
    )
    .unwrap();
    let refreshed = catalog(directory.path());
    assert!(
        refreshed
            .guidance_bound(&reopened, "work")
            .unwrap()
            .0
            .contains("UPDATED_BODY")
    );
    let mut changed_scope = reopened.clone();
    if let SkillPinBinding::Local { scope, .. } = changed_scope.bindings.get_mut("shared").unwrap()
    {
        *scope = "App".into();
    }
    assert!(refreshed.guidance_bound(&changed_scope, "work").is_err());
    let renamed = directory.path().join("user/renamed");
    fs::rename(directory.path().join("user/shared"), renamed).unwrap();
    assert!(
        catalog(directory.path())
            .guidance_bound(&reopened, "work")
            .is_err()
    );
}

#[test]
fn invalid_saved_shape_and_more_than_four_pins_are_not_silently_truncated() {
    for value in [
        json!(null),
        json!({"pinned_skills":false}),
        json!([1]),
        json!([""]),
        json!(["one", "two", "three", "four", "five"]),
        json!({"pinned_skills":["one"],"pinned_skill_bindings":[]}),
        json!({"pinned_skills":["one"],"pinned_skill_bindings":{"one":{"kind":"unknown"}}}),
        json!({"pinned_skills":["one"],"pinned_skill_bindings":{"one":{"kind":"checkout","path":"one","hash":"digest","allow_implicit":true}}}),
    ] {
        assert!(SkillPins::from_saved(&value).is_err(), "{value}");
    }
    assert_eq!(
        SkillPins::from_saved(&json!(["shared", "SHARED"]))
            .unwrap()
            .names,
        ["shared"]
    );
}

#[tokio::test]
async fn plugin_binding_survives_content_update_and_old_lease_survives_removal() {
    let app = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    fs::create_dir_all(source.path().join("skills/bound")).unwrap();
    fs::write(
        source.path().join("plugin.json"),
        r#"{"name":"bound-fixture","license":"MIT"}"#,
    )
    .unwrap();
    fs::write(source.path().join("LICENSE"), "MIT fixture\n").unwrap();
    let store = crate::plugins::PluginStore::new(app.path()).unwrap();
    let mut id: Option<String> = None;
    let mut versions = Vec::new();
    for body in ["VERSION_ONE", "VERSION_TWO"] {
        fs::write(
            source.path().join("skills/bound/SKILL.md"),
            format!("---\nname: bound\ndescription: fixture\n---\n{body}"),
        )
        .unwrap();
        let prepared = store
            .prepare(
                app.path(),
                serde_json::from_value(
                    json!({"source":{"kind":"directory","location":source.path()},"plugin_id":id}),
                )
                .unwrap(),
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .unwrap();
        id = Some(prepared["plugin_id"].as_str().unwrap().into());
        let hash = &prepared["candidate"]["sha256"];
        store
            .activate(
                serde_json::from_value(
                    json!({"plugin_id":id,"candidate_sha256":hash,"approved_sha256":hash}),
                )
                .unwrap(),
            )
            .unwrap();
        if versions.is_empty() {
            store.control("setPluginTrust", serde_json::from_value(json!({"pluginId":id,"trusted":true,"candidate_sha256":hash,"approval_profile_sha256":prepared["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
            store
                .control(
                    "setPluginEnabled",
                    serde_json::from_value(
                        json!({"pluginId":id,"enabled":true,"projectRoot":project.path()}),
                    )
                    .unwrap(),
                )
                .unwrap();
        }
        versions.push(
            SkillCatalog::discover_with_plugins(
                project.path(),
                app.path(),
                "reverie",
                store.leases(project.path(), &|| false).unwrap(),
            )
            .unwrap(),
        );
    }
    let id = id.unwrap();
    let first = &versions[0];
    let second = &versions[1];
    let name = first
        .records
        .iter()
        .find(|skill| skill.row.plugin_id == id)
        .unwrap()
        .row
        .name
        .clone();
    let pins = SkillPins {
        names: vec![name.clone()],
        bindings: BTreeMap::from([(normalize(&name), first.pin_binding(&name).unwrap().unwrap())]),
    };
    assert_eq!(
        first.pin_binding(&name).unwrap(),
        second.pin_binding(&name).unwrap()
    );
    assert!(
        first
            .guidance_bound(&pins, "work")
            .unwrap()
            .0
            .contains("VERSION_ONE")
    );
    assert!(
        second
            .guidance_bound(&pins, "work")
            .unwrap()
            .0
            .contains("VERSION_TWO")
    );
    store
        .control(
            "removePlugin",
            serde_json::from_value(json!({"pluginId":id,"confirmed":true})).unwrap(),
        )
        .unwrap();
    let removed = SkillCatalog::discover_with_plugins(
        project.path(),
        app.path(),
        "reverie",
        store.leases(project.path(), &|| false).unwrap(),
    )
    .unwrap();
    assert_eq!(
        removed.state_bound("reverie", &pins).pinned.unresolved,
        [name]
    );
    assert!(removed.guidance_bound(&pins, "work").is_err());
    assert!(
        first
            .guidance_bound(&pins, "work")
            .unwrap()
            .0
            .contains("VERSION_ONE")
    );
    assert!(
        second
            .guidance_bound(&pins, "work")
            .unwrap()
            .0
            .contains("VERSION_TWO")
    );
}
