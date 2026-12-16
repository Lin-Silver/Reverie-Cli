use super::*;
use std::cell::Cell;

struct Observer<F>(F);

impl<F> FileWriteObserver for Observer<F>
where
    F: Fn(&FileWritePlan, &mut dyn FnMut() -> Result<()>) -> Result<()>,
{
    fn publish(&self, plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        (self.0)(plan, publish)
    }
}

fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let backups = directory.path().join("backups");
    (directory, root, backups)
}

#[test]
fn file_write_observer_sees_exact_original_and_staged_bom_crlf_unicode() {
    let (_directory, root, backups) = fixture();
    let path = root.join("a.txt");
    let before = "\u{feff}before\r\n中文😀\r\n";
    let after = "\u{feff}after\r\n中文😀\r\n";
    fs::write(&path, before).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let permissions = path.metadata().unwrap().permissions();
    let calls = Cell::new(0);
    let observer = Observer(
        |plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            calls.set(calls.get() + 1);
            assert_eq!(plan.root, root.canonicalize().unwrap());
            assert_eq!(plan.path, path.canonicalize().unwrap());
            assert_eq!(plan.before.as_ref().unwrap().bytes, before.as_bytes());
            assert_eq!(plan.before.as_ref().unwrap().permissions, permissions);
            assert_eq!(plan.after.bytes, after.as_bytes());
            assert_eq!(plan.after.permissions, permissions);
            assert_eq!(fs::read(&path).unwrap(), before.as_bytes());
            publish()
        },
    );
    let result = execute_with_observer(
        "str_replace_editor",
        &json!({"command":"str_replace","path":"a.txt","old_str":"before","new_str":"after"}),
        &root,
        &backups,
        &observer,
    );
    assert!(result.success, "{result:?}");
    assert_eq!(calls.get(), 1);
    assert_eq!(fs::read(&path).unwrap(), after.as_bytes());
    assert_eq!(path.metadata().unwrap().permissions(), permissions);
    let originals = fs::read_dir(&backups)
        .unwrap()
        .map(|entry| fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(originals, [before.as_bytes()]);
}

#[test]
fn file_write_decline_and_silent_observer_do_not_publish_or_report_success() {
    for decline in [true, false] {
        let (_directory, root, backups) = fixture();
        let path = root.join("a.txt");
        fs::write(&path, "original").unwrap();
        let observer = Observer(|_: &FileWritePlan, _: &mut dyn FnMut() -> Result<()>| {
            if decline {
                Err("cancelled by host".into())
            } else {
                Ok(())
            }
        });
        let result = execute_with_observer(
            "create_file",
            &json!({"path":"a.txt","content":"must not publish","overwrite":true}),
            &root,
            &backups,
            &observer,
        );
        assert!(!result.success);
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert!(!backups.exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        let result = execute_with_observer(
            "create_file",
            &json!({"path":"nested/new.txt","content":"must not publish"}),
            &root,
            &backups,
            &observer,
        );
        assert!(!result.success);
        assert!(root.join("nested").is_dir());
        assert!(!root.join("nested/new.txt").exists());
        assert_eq!(fs::read_dir(root.join("nested")).unwrap().count(), 0);
    }
}

#[test]
fn file_write_publication_is_one_shot_even_if_observer_swallows_second_error() {
    let (_directory, root, backups) = fixture();
    let path = root.join("a.txt");
    let observer = Observer(
        |_: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            publish()?;
            fs::write(&path, "external after first publication")?;
            assert!(publish().is_err());
            Ok(())
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":"a.txt","content":"first publication"}),
        &root,
        &backups,
        &observer,
    );
    assert!(!result.success);
    assert_eq!(
        fs::read(&path).unwrap(),
        b"external after first publication"
    );
}

#[test]
fn file_write_source_and_permissions_are_rechecked_inside_publication() {
    let (_directory, root, backups) = fixture();
    let path = root.join("a.txt");
    fs::write(&path, "original").unwrap();
    let observer = Observer(
        |_: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            fs::write(&path, "external edit")?;
            publish()
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":"a.txt","content":"must not overwrite","overwrite":true}),
        &root,
        &backups,
        &observer,
    );
    assert!(!result.success);
    assert_eq!(fs::read(&path).unwrap(), b"external edit");
    assert!(!backups.exists());
    let original_permissions = path.metadata().unwrap().permissions();
    let observer = Observer(
        |_: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            let mut permissions = original_permissions.clone();
            permissions.set_readonly(true);
            fs::set_permissions(&path, permissions)?;
            publish()
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":"a.txt","content":"must not overwrite","overwrite":true}),
        &root,
        &backups,
        &observer,
    );
    assert!(!result.success);
    assert_eq!(fs::read(&path).unwrap(), b"external edit");
    fs::set_permissions(&path, original_permissions).unwrap();
}

#[test]
fn file_write_new_target_race_refuses_even_when_overwrite_was_requested() {
    let (_directory, root, backups) = fixture();
    let path = root.join("new.txt");
    let observer = Observer(
        |plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            assert!(plan.before.is_none());
            fs::write(&path, "concurrent new file")?;
            publish()
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":"new.txt","content":"must not overwrite","overwrite":true}),
        &root,
        &backups,
        &observer,
    );
    assert!(!result.success);
    assert_eq!(fs::read(&path).unwrap(), b"concurrent new file");
}

#[test]
fn file_write_editor_preimage_changes_refuse_before_observation() {
    let (_directory, root, backups) = fixture();
    let path = root.join("a.txt");
    fs::write(&path, "external after editor read").unwrap();
    let calls = Cell::new(0);
    let observer = Observer(|_: &FileWritePlan, _: &mut dyn FnMut() -> Result<()>| {
        calls.set(calls.get() + 1);
        Ok(())
    });
    assert!(
        save(
            &root,
            &path,
            "computed from original",
            true,
            &backups,
            Some(b"original"),
            Some(&observer)
        )
        .is_err()
    );
    assert_eq!(calls.get(), 0);
    assert_eq!(fs::read(&path).unwrap(), b"external after editor read");
    assert!(!backups.exists());
}

#[test]
fn file_write_after_publication_observer_failure_is_reported_as_failure() {
    let (_directory, root, backups) = fixture();
    let path = root.join("new.txt");
    let observer = Observer(
        |_: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            publish()?;
            Err("ledger finalization failed after the file landed".into())
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":"new.txt","content":"published"}),
        &root,
        &backups,
        &observer,
    );
    assert!(!result.success);
    assert!(result.error.unwrap().contains("ledger finalization failed"));
    assert_eq!(fs::read(&path).unwrap(), b"published");
}

#[test]
fn file_write_observer_is_not_called_for_reads_or_failed_validation() {
    let (_directory, root, backups) = fixture();
    fs::write(root.join("a.txt"), "repeat repeat").unwrap();
    let calls = Cell::new(0);
    let observer = Observer(
        |_: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            calls.set(calls.get() + 1);
            publish()
        },
    );
    assert!(
        execute_with_observer(
            "file_ops",
            &json!({"operation":"read","path":"a.txt"}),
            &root,
            &backups,
            &observer
        )
        .success
    );
    assert!(
        !execute_with_observer(
            "str_replace_editor",
            &json!({"command":"str_replace","path":"a.txt","old_str":"repeat","new_str":"x"}),
            &root,
            &backups,
            &observer
        )
        .success
    );
    assert!(
        !execute_with_observer(
            "create_file",
            &json!({"path":"../escape.txt","content":"no"}),
            &root,
            &backups,
            &observer
        )
        .success
    );
    assert_eq!(calls.get(), 0);
}

#[test]
fn file_write_binary_original_and_insert_newlines_are_exact() {
    let (_directory, root, backups) = fixture();
    fs::write(root.join("binary.dat"), [0, 255, 1, 128, 13, 10]).unwrap();
    let observer = Observer(
        |plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            if plan.path.file_name().unwrap() == "binary.dat" {
                assert_eq!(
                    plan.before.as_ref().unwrap().bytes,
                    [0, 255, 1, 128, 13, 10]
                );
            }
            publish()
        },
    );
    assert!(
        execute_with_observer(
            "create_file",
            &json!({"path":"binary.dat","content":"text replacement","overwrite":true}),
            &root,
            &backups,
            &observer
        )
        .success
    );
    fs::write(root.join("lines.txt"), "\u{feff}first\r\nlast").unwrap();
    assert!(
        execute_with_observer(
            "str_replace_editor",
            &json!({"command":"insert","path":"lines.txt","insert_line":2,"new_str":"中文😀"}),
            &root,
            &backups,
            &observer
        )
        .success
    );
    assert_eq!(
        fs::read_to_string(root.join("lines.txt")).unwrap(),
        "\u{feff}first\r\nlast\r\n中文😀\r\n"
    );
}

#[test]
fn file_write_readonly_original_never_loses_its_native_permissions() {
    let (_directory, root, backups) = fixture();
    let path = root.join("readonly.txt");
    fs::write(&path, "original").unwrap();
    let original_permissions = path.metadata().unwrap().permissions();
    let mut readonly_permissions = original_permissions.clone();
    readonly_permissions.set_readonly(true);
    fs::set_permissions(&path, readonly_permissions.clone()).unwrap();
    let observer = Observer(
        |plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            assert_eq!(
                plan.before.as_ref().unwrap().permissions,
                readonly_permissions
            );
            assert_eq!(plan.after.permissions, readonly_permissions);
            publish()
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":"readonly.txt","content":"replacement","overwrite":true}),
        &root,
        &backups,
        &observer,
    );
    let actual = fs::read(&path).unwrap();
    let actual_permissions = path.metadata().unwrap().permissions();
    fs::set_permissions(&path, original_permissions).unwrap();
    assert_eq!(actual_permissions, readonly_permissions);
    #[cfg(windows)]
    {
        assert!(!result.success);
        assert_eq!(actual, b"original");
    }
    #[cfg(unix)]
    {
        assert!(result.success, "{result:?}");
        assert_eq!(actual, b"replacement");
    }
}

#[test]
fn file_write_long_path_publishes_through_the_same_observer() {
    let (_directory, root, backups) = fixture();
    let relative = format!("{}/new.txt", ["segment-12345678901234567890"; 12].join("/"));
    let observer = Observer(
        |plan: &FileWritePlan, publish: &mut dyn FnMut() -> Result<()>| {
            assert!(plan.before.is_none());
            assert!(plan.path.as_os_str().len() > 260);
            publish()
        },
    );
    let result = execute_with_observer(
        "create_file",
        &json!({"path":relative,"content":"long path 中文😀\r\n"}),
        &root,
        &backups,
        &observer,
    );
    assert!(result.success, "{result:?}");
    assert_eq!(
        fs::read_to_string(root.join(relative)).unwrap(),
        "long path 中文😀\r\n"
    );
}
