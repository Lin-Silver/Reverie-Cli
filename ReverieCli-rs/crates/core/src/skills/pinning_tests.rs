use super::*;

#[test]
fn shadowed_skill_is_inspectable_but_never_marked_as_the_pinned_winner() {
    let base = std::env::current_dir()
        .unwrap()
        .join(".runtime/skill-pinning-tests");
    fs::create_dir_all(&base).unwrap();
    let directory = tempfile::tempdir_in(base).unwrap();
    let preferred = directory.path().join("app/shared");
    let shadowed = directory.path().join("workspace/shared");
    for (root, body) in [(&preferred, "PREFERRED"), (&shadowed, "SHADOWED")] {
        fs::create_dir_all(root).unwrap();
        fs::write(
            root.join("SKILL.md"),
            format!("---\nname: shared\ndescription: test\n---\n{body}"),
        )
        .unwrap();
    }
    let catalog = SkillCatalog::scan(
        vec![
            Root {
                path: directory.path().join("app"),
                label: "app".into(),
                scope: "App",
            },
            Root {
                path: directory.path().join("workspace"),
                label: "workspace".into(),
                scope: "Workspace",
            },
        ],
        "reverie",
    );
    let pins = ["shared".into()];
    let state = catalog.state("reverie", &pins);
    let winner = state
        .records
        .iter()
        .find(|record| !record.shadowed)
        .unwrap();
    let shadow = state.records.iter().find(|record| record.shadowed).unwrap();
    assert!(winner.pinned);
    assert!(
        !shadow.pinned,
        "A path-distinct shadow must not be labeled as the pinned Skill."
    );
    let inspected = catalog
        .inspect(&shadowed.join("SKILL.md").to_string_lossy(), &pins)
        .unwrap();
    assert_eq!(inspected["body"], "SHADOWED");
    assert_eq!(inspected["pinned"], false);
    assert!(
        catalog
            .pin_name(&shadowed.join("SKILL.md").to_string_lossy())
            .is_err()
    );
    assert_eq!(catalog.pin_name("shared").unwrap(), Some("shared"));
}
