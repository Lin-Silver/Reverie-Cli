use super::*;

fn fixture() -> (tempfile::TempDir, tempfile::TempDir, Kernel) {
    let app = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let skill = app.path().join(".reverie/skills/source-binding-fixture");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: source-binding-fixture\ndescription: isolated\n---\nBOUND_BODY",
    )
    .unwrap();
    let kernel = Kernel::with_app_root(project.path().to_owned(), app.path().to_owned()).unwrap();
    (app, project, kernel)
}

#[test]
fn draft_source_binding_survives_restart_and_legacy_pin_requires_reselection() {
    let (app, project, mut kernel) = fixture();
    let draft = kernel.project_data_dir.join("desktop/draft-skills.json");
    config::atomic_json(&draft, &json!(["source-binding-fixture"])).unwrap();
    let state = kernel.skills_state(None, true).unwrap();
    assert_eq!(state.pinned.unresolved, ["source-binding-fixture"]);
    let (_, result) = kernel
        .handle_skills(
            "pinSkill",
            &json!({"skill":"source-binding-fixture","draft":true}),
        )
        .unwrap();
    assert_eq!(result["status"], "pinned");
    let saved: Value = serde_json::from_slice(&fs::read(&draft).unwrap()).unwrap();
    assert_eq!(saved["pinned_skills"], json!(["source-binding-fixture"]));
    assert_eq!(
        saved["pinned_skill_bindings"]["source-binding-fixture"]["kind"],
        "local"
    );
    drop(kernel);
    let mut reopened =
        Kernel::with_app_root(project.path().to_owned(), app.path().to_owned()).unwrap();
    let state = reopened.skills_state(None, true).unwrap();
    assert!(state.pinned.unresolved.is_empty());
    assert!(
        state
            .records
            .iter()
            .any(|row| row.name == "source-binding-fixture" && row.pinned)
    );
    let (_, again) = reopened
        .handle_skills(
            "pinSkill",
            &json!({"skill":"source-binding-fixture","draft":true}),
        )
        .unwrap();
    assert_eq!(again["status"], "already");
    reopened
        .handle_skills(
            "unpinSkill",
            &json!({"skill":"source-binding-fixture","draft":true}),
        )
        .unwrap();
    let pins = reopened.skill_pins(None).unwrap();
    assert!(pins.names.is_empty() && pins.bindings.is_empty());
}
