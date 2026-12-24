use super::*;

struct Fixture {
    _temporary: tempfile::TempDir,
    root: PathBuf,
    package: PathBuf,
    original: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let base = std::env::var_os("REVERIE_PLUGIN_COMPONENT_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap()
                    .join(".runtime")
                    .join("skill-policy-containment-tests")
            });
        fs::create_dir_all(&base).unwrap();
        let temporary = tempfile::tempdir_in(base).unwrap();
        let root = temporary.path().join("skills");
        let package = root.join("fixture");
        fs::create_dir_all(&package).unwrap();
        let original = b"---\nname: policy-fixture\ndescription: Original metadata boundary\n---\nBody unchanged\r\n".to_vec();
        fs::write(package.join("SKILL.md"), &original).unwrap();
        Self {
            _temporary: temporary,
            root,
            package,
            original,
        }
    }

    fn load(&self) -> Result<Skill> {
        let root = self.root.canonicalize().unwrap();
        SkillCatalog::load(
            &self.package.join("SKILL.md"),
            &root,
            &Root {
                path: root.clone(),
                label: "first-party policy boundary".into(),
                scope: "Workspace",
            },
        )
    }

    fn assert_original(&self) {
        assert_eq!(
            fs::read(self.package.join("SKILL.md")).unwrap(),
            self.original
        );
    }
}

#[cfg(windows)]
fn link_directory(target: &Path, link: &Path) {
    let result = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "junction fixture failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(unix)]
fn link_directory(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn skill_policy_rejects_directory_links_outside_the_selected_package() {
    for inside_registered_root in [true, false] {
        let fixture = Fixture::new();
        let target = if inside_registered_root {
            fixture.root.join("sibling-policy")
        } else {
            fixture._temporary.path().join("outside-policy")
        };
        fs::create_dir_all(&target).unwrap();
        let bytes = b"policy:\n  allow_implicit_invocation: false\n";
        fs::write(target.join("openai.yaml"), bytes).unwrap();
        link_directory(&target, &fixture.package.join("agents"));
        let resolved = fixture
            .package
            .join("agents/openai.yaml")
            .canonicalize()
            .unwrap();
        assert!(!resolved.starts_with(fixture.package.canonicalize().unwrap()));
        assert_eq!(
            resolved.starts_with(fixture.root.canonicalize().unwrap()),
            inside_registered_root
        );
        let error = match fixture.load() {
            Ok(_) => panic!("Metadata outside the selected Skill package must not be accepted"),
            Err(error) => error,
        };
        assert!(
            error
                .to_string()
                .contains("Skill policy leaves its package")
        );
        let catalog = SkillCatalog::scan(
            vec![Root {
                path: fixture.root.clone(),
                label: "first-party boundary".into(),
                scope: "Workspace",
            }],
            "reverie",
        );
        assert!(catalog.records.is_empty());
        assert_eq!(catalog.errors.len(), 1);
        assert!(
            catalog.errors[0]
                .message
                .contains("Skill policy leaves its package")
        );
        assert!(
            !catalog.errors[0]
                .message
                .contains("allow_implicit_invocation")
        );
        assert_eq!(fs::read(target.join("openai.yaml")).unwrap(), bytes);
        fixture.assert_original();
    }
}

#[cfg(unix)]
#[test]
fn skill_policy_rejects_a_file_symlink_to_foreign_metadata() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.package.join("agents")).unwrap();
    let target = fixture._temporary.path().join("foreign.yaml");
    let original = b"policy:\n  allow_implicit_invocation: false\n";
    fs::write(&target, original).unwrap();
    std::os::unix::fs::symlink(&target, fixture.package.join("agents/openai.yaml")).unwrap();
    let error = match fixture.load() {
        Ok(_) => panic!("A policy file symlink must not import foreign metadata"),
        Err(error) => error,
    };
    assert!(
        error
            .to_string()
            .contains("Skill policy leaves its package")
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    fixture.assert_original();
}

#[test]
fn skill_policy_preserves_absence_local_yaml_and_original_bytes() {
    let fixture = Fixture::new();
    assert!(fixture.load().unwrap().row.allow_implicit_invocation);
    fs::create_dir_all(fixture.package.join("agents")).unwrap();
    assert!(fixture.load().unwrap().row.allow_implicit_invocation);
    let policy = fixture.package.join("agents/openai.yaml");
    for (text, implicit) in [
        ("policy:\r\n  allow_implicit_invocation: false\r\n", false),
        ("policy:\n  allow_implicit_invocation: true\n", true),
        ("interface:\n  display_name: 原文\n", true),
    ] {
        fs::write(&policy, text).unwrap();
        assert_eq!(
            fixture.load().unwrap().row.allow_implicit_invocation,
            implicit
        );
        assert_eq!(fs::read(&policy).unwrap(), text.as_bytes());
        fixture.assert_original();
    }
    fs::write(&policy, "policy: [unclosed\n").unwrap();
    assert!(fixture.load().is_err());
    fs::write(&policy, [0xff, 0xfe]).unwrap();
    assert!(fixture.load().is_err());
    fixture.assert_original();
}

#[test]
fn skill_policy_preserves_an_existing_package_internal_directory_link() {
    let fixture = Fixture::new();
    let target = fixture.package.join("policy-data");
    fs::create_dir_all(&target).unwrap();
    let original = b"policy:\n  allow_implicit_invocation: false\n";
    fs::write(target.join("openai.yaml"), original).unwrap();
    link_directory(&target, &fixture.package.join("agents"));
    assert!(!fixture.load().unwrap().row.allow_implicit_invocation);
    assert_eq!(fs::read(target.join("openai.yaml")).unwrap(), original);
    fixture.assert_original();
}
