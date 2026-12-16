use crate::{config::ConfigStore, custom_providers::patch};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

struct Fixture {
    _root: tempfile::TempDir,
    store: ConfigStore,
    legacy: PathBuf,
    originals: Vec<(PathBuf, Vec<u8>)>,
}

fn read(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)).unwrap()
}

fn save(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend(serde_json::to_vec_pretty(value).unwrap());
    bytes.extend(b"\r\n");
    fs::write(path, bytes).unwrap();
}

fn provider(id: &str) -> Value {
    json!({"id":id,"name":format!("Relay {id} 中文😀"),"base_url":"https://synthetic.invalid/tenant",
        "api_key":"fixture-literal","format":"openai-chat","selected_model_id":"model-a",
        "models":[{"id":"model-a","future_model":{"keep":[1,"中文😀"]}}],
        "model_context_limits":{"model-a":96000},"model_catalog":{"connection_key":"synthetic","future_catalog":{"keep":[2]}},
        "future_provider":{"keep":[3]}})
}

impl Fixture {
    fn new(layouts: &[&str]) -> Self {
        let temp = tempfile::Builder::new()
            .prefix("c1-write-")
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let store = ConfigStore::at(root.join("workspace/.reverie/config.json"));
        let legacy = root.join("app/.reverie/profiles");
        fs::create_dir_all(&legacy).unwrap();
        let mut refs = Vec::new();
        let mut paths = Vec::new();
        for (index, layout) in layouts.iter().enumerate() {
            let id = format!("p{index}");
            let mut row = provider(&id);
            match *layout {
                "L1" => refs.push(row),
                "L2" => {
                    let name = format!("Preserved {id} 中文😀.json");
                    let path = store.path.parent().unwrap().join("Providers").join(&name);
                    row["provider_id"] = json!(id);
                    row["profile"] = json!("Untrusted metadata must not redirect.json");
                    row["future_profile"] = json!({"keep":[4]});
                    save(&path, &row);
                    refs.push(json!({"id":id,"profile":name,"future_ref":{"keep":[5]}}));
                    paths.push(path);
                }
                "L3" => {
                    let name = format!("Legacy {id}.json");
                    let path = legacy.join(&name);
                    row["catalog_profile"] = json!(name);
                    let mut inventory = json!({"provider_id":id,"models":row["models"],"model_context_limits":row["model_context_limits"],
                        "connection_key":"legacy-synthetic","future_legacy":{"keep":[6]},"name":"Must not replace inline name"});
                    inventory["models"][0]["future_model"] = json!({"keep":[7]});
                    save(&path, &inventory);
                    refs.push(row);
                    paths.push(path);
                }
                _ => panic!("fixture layout"),
            }
        }
        let alias = json!({"providers":[{"id":"unused","profile":"Must-not-open.json"}],"future_alias":[8]});
        save(
            &store.path,
            &json!({"custom_providers":{"active_provider_id":"p0","providers":refs,"future_section":{"keep":[9]}},
            "customProviders":alias,"models":[],"active_model_source":"standard","future_root":{"keep":[10]}}),
        );
        paths.push(store.path.clone());
        let unrelated = store
            .path
            .parent()
            .unwrap()
            .join("Providers/Unrelated.json");
        save(
            &unrelated,
            &json!({"provider_id":"unrelated","models":[],"future_unrelated":[11]}),
        );
        paths.push(unrelated);
        let originals = paths
            .into_iter()
            .map(|path| {
                let bytes = fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect();
        Self {
            _root: temp,
            store,
            legacy,
            originals,
        }
    }

    fn assert_originals(&self) {
        for (path, bytes) in &self.originals {
            assert_eq!(fs::read(path).unwrap(), *bytes, "{path:?}");
        }
    }

    fn selected(config: &Value, id: &str) -> Value {
        config["custom_providers"]["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    }

    fn current_profile(&self, id: &str) -> PathBuf {
        let raw = read(&self.store.path);
        self.store
            .path
            .parent()
            .unwrap()
            .join("Providers")
            .join(Self::selected(&raw, id)["profile"].as_str().unwrap())
    }
}

#[test]
fn custom_c1_first_explicit_edit_migrates_all_layouts_preserving_unknowns_and_l2_name() {
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let original = read(&fixture.store.path);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    fixture.assert_originals();
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            patch(row, &json!({"patch":{"name":"Renamed first"}})).map(|_| ())
        })
        .unwrap();
    let raw = read(&fixture.store.path);
    assert_eq!(raw["future_root"], original["future_root"]);
    assert_eq!(raw["customProviders"], original["customProviders"]);
    assert_eq!(
        raw["custom_providers"]["future_section"],
        original["custom_providers"]["future_section"]
    );
    for id in ["p0", "p1", "p2"] {
        assert!(fixture.current_profile(id).is_file());
    }
    assert_eq!(
        Fixture::selected(&raw, "p1")["profile"],
        "Preserved p1 中文😀.json"
    );
    assert_eq!(
        Fixture::selected(&raw, "p1")["future_ref"],
        json!({"keep":[5]})
    );
    assert_eq!(
        Fixture::selected(&written.effective, "p0")["name"],
        "Renamed first"
    );
    for id in ["p0", "p1", "p2"] {
        let row = Fixture::selected(&written.effective, id);
        assert_eq!(row["future_provider"], json!({"keep":[3]}));
        assert_eq!(row["model_catalog"]["future_catalog"], json!({"keep":[2]}));
    }
    assert_eq!(
        read(&fixture.current_profile("p1"))["profile"],
        "Untrusted metadata must not redirect.json"
    );
    for (path, bytes) in &fixture.originals {
        if path != &fixture.store.path {
            assert_eq!(fs::read(path).unwrap(), *bytes);
        }
    }
    assert!(written.manifest.is_file());
}

#[test]
fn custom_c1_second_edit_changes_only_selected_profile_and_keeps_index_bytes() {
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    fixture
        .store
        .custom_update(&snapshot, "p0", |_| Ok(()))
        .unwrap();
    let before_index = fs::read(&fixture.store.path).unwrap();
    let other = fixture.current_profile("p1");
    let other_bytes = fs::read(&other).unwrap();
    let selected = fixture.current_profile("p0");
    let mut expected = read(&selected);
    expected["name"] = json!("Only target changed");
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            patch(row, &json!({"patch":{"name":"Only target changed"}})).map(|_| ())
        })
        .unwrap();
    assert_eq!(fs::read(&fixture.store.path).unwrap(), before_index);
    assert_eq!(fs::read(&other).unwrap(), other_bytes);
    assert_eq!(read(&selected), expected);
}

#[test]
fn custom_c1_snapshot_and_profile_version_conflicts_do_not_write_or_backup() {
    for profile_conflict in [false, true] {
        let fixture = Fixture::new(&["L2"]);
        let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
        let changed = if profile_conflict {
            fixture.current_profile("p0")
        } else {
            fixture.store.path.clone()
        };
        let mut value = read(&changed);
        value["external_change"] = json!(true);
        save(&changed, &value);
        let concurrent = fs::read(&changed).unwrap();
        let error = fixture
            .store
            .custom_update(&snapshot, "p0", |row| {
                row["name"] = json!("must not save");
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(fs::read(&changed).unwrap(), concurrent);
        assert!(
            !fixture
                .store
                .path
                .parent()
                .unwrap()
                .join("backups")
                .exists()
        );
    }
}

#[test]
fn custom_c1_backup_failure_precedes_every_original_write() {
    for profile_backup in [false, true] {
        let fixture = Fixture::new(&["L1", "L2", "L3"]);
        let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
        let parent = if profile_backup {
            fixture
                .current_profile("p1")
                .parent()
                .unwrap()
                .to_path_buf()
        } else {
            fixture.store.path.parent().unwrap().to_path_buf()
        };
        fs::write(parent.join("backups"), b"block backup creation").unwrap();
        assert!(
            fixture
                .store
                .custom_update(&snapshot, "p0", |row| {
                    row["name"] = json!("must not save");
                    Ok(())
                })
                .is_err()
        );
        fixture.assert_originals();
    }
}

#[test]
fn custom_c1_invalid_edit_and_redirected_identity_leave_originals_intact() {
    for field in ["id", "profile", "catalog_profile"] {
        let fixture = Fixture::new(&["L1", "L2", "L3"]);
        let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
        assert!(
            fixture
                .store
                .custom_update(&snapshot, "p1", |row| {
                    row[field] = json!("replacement");
                    Ok(())
                })
                .is_err()
        );
        fixture.assert_originals();
        assert!(
            !fixture
                .store
                .path
                .parent()
                .unwrap()
                .join("backups")
                .exists()
        );
    }
}

#[test]
fn custom_c1_restore_recovers_original_bom_and_format_for_all_layouts() {
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            row["name"] = json!("Changed");
            Ok(())
        })
        .unwrap();
    fixture
        .store
        .custom_restore(&fixture.legacy, &written.manifest)
        .unwrap();
    fixture.assert_originals();
    let restored = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    assert_eq!(restored.effective, snapshot.effective);
}

#[test]
fn custom_c1_restore_rejects_unexpected_changes_and_damaged_backups() {
    for corrupt_backup in [false, true] {
        let fixture = Fixture::new(&["L1"]);
        let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
        let written = fixture
            .store
            .custom_update(&snapshot, "p0", |row| {
                row["name"] = json!("Changed");
                Ok(())
            })
            .unwrap();
        let changed = if corrupt_backup {
            let manifest = read(&written.manifest);
            PathBuf::from(manifest["backups"][0]["path"].as_str().unwrap())
        } else {
            fixture.current_profile("p0")
        };
        fs::write(&changed, b"external edit must not be overwritten").unwrap();
        let index_before = fs::read(&fixture.store.path).unwrap();
        assert!(
            fixture
                .store
                .custom_restore(&fixture.legacy, &written.manifest)
                .is_err()
        );
        assert_eq!(fs::read(&fixture.store.path).unwrap(), index_before);
        assert_eq!(
            fs::read(&changed).unwrap(),
            b"external edit must not be overwritten"
        );
    }
}

#[test]
fn custom_c1_historic_records_above_cap_are_all_migrated_without_truncation() {
    let fixture = Fixture::new(&["L1"]);
    let mut raw = read(&fixture.store.path);
    raw["custom_providers"]["providers"] = json!(
        (0..65)
            .map(|index| provider(&format!("old-{index}")))
            .collect::<Vec<_>>()
    );
    save(&fixture.store.path, &raw);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written = fixture
        .store
        .custom_update(&snapshot, "old-64", |row| {
            row["name"] = json!("Last historic");
            Ok(())
        })
        .unwrap();
    assert_eq!(
        written.effective["custom_providers"]["providers"]
            .as_array()
            .unwrap()
            .len(),
        65
    );
    assert_eq!(
        Fixture::selected(&written.effective, "old-64")["name"],
        "Last historic"
    );
}

#[test]
fn custom_c1_raw_byte_restoration_requires_preserving_bom_and_format() {
    let root = tempfile::Builder::new()
        .prefix("raw-restore-")
        .tempdir_in(env!("CARGO_MANIFEST_DIR"))
        .unwrap();
    let path = root.path().join("原字节😀.json");
    let original = b"\xef\xbb\xbf{ \"future\" : [ 1, 2 ] }\r\n";
    fs::write(&path, b"{}").unwrap();
    super::restore_original_bytes(&path, original).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn custom_c1_profile_commit_index_failure_is_visible_retryable_and_restorable() {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let before_index = fs::read(&fixture.store.path).unwrap();
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&fixture.store.path)
        .unwrap();
    let error = fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            row["name"] = json!("Recovered edit");
            Ok(())
        })
        .unwrap_err();
    assert!(error.to_string().contains("pending"));
    assert_eq!(fs::read(&fixture.store.path).unwrap(), before_index);
    let manifests: Vec<_> = fs::read_dir(fixture.store.path.parent().unwrap().join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("custom-transaction-")
        })
        .collect();
    assert_eq!(manifests.len(), 1);
    let manifest = &manifests[0];
    assert_eq!(read(manifest)["phase"], "profiles_committed");
    drop(reader);
    let retried = fixture
        .store
        .custom_retry(&fixture.legacy, manifest)
        .unwrap();
    assert_eq!(
        Fixture::selected(&retried.effective, "p0")["name"],
        "Recovered edit"
    );
    let before_retry = fs::read(&fixture.store.path).unwrap();
    fixture
        .store
        .custom_retry(&fixture.legacy, manifest)
        .unwrap();
    assert_eq!(fs::read(&fixture.store.path).unwrap(), before_retry);
    fixture
        .store
        .custom_restore(&fixture.legacy, manifest)
        .unwrap();
    fixture.assert_originals();
}

#[cfg(windows)]
#[test]
fn custom_c1_existing_profile_failure_leaves_index_original_and_can_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = Fixture::new(&["L2"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let profile = fixture.current_profile("p0");
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&profile)
        .unwrap();
    assert!(
        fixture
            .store
            .custom_update(&snapshot, "p0", |row| {
                row["name"] = json!("Retry profile");
                Ok(())
            })
            .is_err()
    );
    fixture.assert_originals();
    drop(reader);
    let manifests: Vec<_> = fs::read_dir(fixture.store.path.parent().unwrap().join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("custom-transaction-")
        })
        .collect();
    let retried = fixture
        .store
        .custom_retry(&fixture.legacy, &manifests[0])
        .unwrap();
    assert_eq!(
        Fixture::selected(&retried.effective, "p0")["name"],
        "Retry profile"
    );
}

#[test]
fn custom_c1_mapping_alias_and_filename_collisions_keep_data_and_choose_unused_l2_name() {
    let fixture = Fixture::new(&["L1"]);
    let mut raw = read(&fixture.store.path);
    let mut row = provider("p0");
    row["name"] = json!("CON");
    raw.as_object_mut().unwrap().remove("custom_providers");
    raw["customProviders"] = json!({"providers":{"hand-edit-key":row},"future_section":[19]});
    save(&fixture.store.path, &raw);
    let collision = fixture
        .store
        .path
        .parent()
        .unwrap()
        .join("Providers/_CON.json");
    save(&collision, &json!({"provider_id":"unowned","models":[]}));
    let collision_bytes = fs::read(&collision).unwrap();
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |_| Ok(()))
        .unwrap();
    let after = read(&fixture.store.path);
    let section = after
        .get("custom_providers")
        .unwrap_or(&after["customProviders"]);
    let name = section["providers"][0]["profile"].as_str().unwrap();
    assert_eq!(name, "_CON-p0.json");
    assert_eq!(fs::read(&collision).unwrap(), collision_bytes);
    assert_eq!(
        Fixture::selected(&written.effective, "p0")["future_provider"],
        json!({"keep":[3]})
    );
}

#[test]
fn custom_c1_untrusted_profile_metadata_does_not_claim_another_file() {
    let fixture = Fixture::new(&["L2"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let actual = fixture.current_profile("p0");
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            row["name"] = json!("Safe target");
            Ok(())
        })
        .unwrap();
    assert_eq!(read(&actual)["name"], "Safe target");
    assert_eq!(
        read(&actual)["profile"],
        "Untrusted metadata must not redirect.json"
    );
    assert!(
        !actual
            .parent()
            .unwrap()
            .join("Untrusted metadata must not redirect.json")
            .exists()
    );
    assert!(written.manifest.is_file());
}

#[test]
fn custom_c1_missing_or_malformed_originals_are_not_repaired_on_write() {
    let fixture = Fixture::new(&["L2"]);
    let profile = fixture.current_profile("p0");
    fs::write(&profile, b"not-json").unwrap();
    assert!(fixture.store.custom_snapshot(&fixture.legacy).is_err());
    assert_eq!(fs::read(profile).unwrap(), b"not-json");
    assert!(
        !fixture
            .store
            .path
            .parent()
            .unwrap()
            .join("backups")
            .exists()
    );
}

#[test]
fn custom_c1_add_uses_l2_and_migrates_old_entries_but_cap_only_blocks_addition() {
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written=fixture.store.custom_add(&snapshot,&json!({"name":"New gateway","base_url":"https://new-fixture.invalid/prefix","api_key_env":"REVERIE_C1_SYNTHETIC_KEY","format":"responses"})).unwrap();
    assert_eq!(
        written.effective["custom_providers"]["providers"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        Fixture::selected(&written.effective, "new-gateway")["format"],
        "openai-responses"
    );
    for row in read(&fixture.store.path)["custom_providers"]["providers"]
        .as_array()
        .unwrap()
    {
        assert!(row["profile"].is_string());
    }
    let other = Fixture::new(&["L1"]);
    let mut raw = read(&other.store.path);
    raw["custom_providers"]["providers"] = json!(
        (0..64)
            .map(|index| provider(&format!("old-{index}")))
            .collect::<Vec<_>>()
    );
    save(&other.store.path, &raw);
    let snapshot = other.store.custom_snapshot(&other.legacy).unwrap();
    let before = fs::read(&other.store.path).unwrap();
    assert!(other.store.custom_add(&snapshot,&json!({"name":"No room","base_url":"https://fixture.invalid","api_key":"synthetic"})).is_err());
    assert_eq!(fs::read(&other.store.path).unwrap(), before);
    assert!(!other.store.path.parent().unwrap().join("backups").exists());
}

#[test]
fn custom_c1_delete_migrates_survivors_keeps_owned_files_and_can_restore() {
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let existing = fixture.current_profile("p1");
    let original = fs::read(&existing).unwrap();
    let written = fixture.store.custom_delete(&snapshot, "p1").unwrap();
    assert_eq!(
        written.effective["custom_providers"]["providers"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(fs::read(existing).unwrap(), original);
    assert!(fixture.current_profile("p0").is_file());
    assert!(fixture.current_profile("p2").is_file());
    fixture
        .store
        .custom_restore(&fixture.legacy, &written.manifest)
        .unwrap();
    fixture.assert_originals();
}

#[test]
fn custom_c1_cancelled_before_commit_does_not_backup_or_change_originals() {
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let error = fixture
        .store
        .custom_update_cancellable(
            &snapshot,
            "p0",
            |row| {
                row["name"] = json!("Cancelled");
                Ok(())
            },
            &|| true,
        )
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    fixture.assert_originals();
    assert!(
        !fixture
            .store
            .path
            .parent()
            .unwrap()
            .join("backups")
            .exists()
    );
}

#[cfg(windows)]
#[test]
fn custom_c1_cancelled_after_profiles_commit_is_pending_and_original_index_stays() {
    use std::{
        os::windows::fs::OpenOptionsExt,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    };
    let fixture = Fixture::new(&["L1", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let original = fs::read(&fixture.store.path).unwrap();
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&fixture.store.path)
        .unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let from_thread = cancel.clone();
    let backups = fixture.store.path.parent().unwrap().join("backups");
    let notifier = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if let Ok(entries) = fs::read_dir(&backups) {
                for entry in entries.flatten() {
                    if entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("custom-transaction-")
                        && fs::read(entry.path())
                            .ok()
                            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                            .is_some_and(|value| value["phase"] == "profiles_committed")
                    {
                        from_thread.store(true, Ordering::Release);
                        return;
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("Did not observe profile commit");
    });
    let error = fixture
        .store
        .custom_update_cancellable(
            &snapshot,
            "p0",
            |row| {
                row["name"] = json!("Cancelled after profile");
                Ok(())
            },
            &|| cancel.load(Ordering::Acquire),
        )
        .unwrap_err();
    notifier.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(error.to_string().contains("pending"));
    assert_eq!(fs::read(&fixture.store.path).unwrap(), original);
    drop(reader);
    assert!(
        fixture
            .store
            .custom_snapshot(&fixture.legacy)
            .unwrap_err()
            .to_string()
            .contains("pending")
    );
}

#[cfg(windows)]
#[test]
fn custom_c1_long_unicode_path_writes_and_restores_exact_originals() {
    let root = tempfile::Builder::new()
        .prefix("long-writer-")
        .tempdir_in(env!("CARGO_MANIFEST_DIR"))
        .unwrap();
    let mut deep = fs::canonicalize(root.path()).unwrap();
    while deep.as_os_str().len() < 310 {
        deep.push("long-custom-provider-segment");
    }
    fs::create_dir_all(&deep).unwrap();
    let store = ConfigStore::at(deep.join("配置😀.json"));
    let legacy = deep.join("旧库存");
    save(
        &store.path,
        &json!({"custom_providers":{"providers":[provider("unicode")]},"future_root":"中文😀"}),
    );
    let before = fs::read(&store.path).unwrap();
    let snapshot = store.custom_snapshot(&legacy).unwrap();
    let written = store
        .custom_update(&snapshot, "unicode", |row| {
            row["name"] = json!("转发站😀");
            Ok(())
        })
        .unwrap();
    assert_eq!(
        Fixture::selected(&written.effective, "unicode")["name"],
        "转发站😀"
    );
    store.custom_restore(&legacy, &written.manifest).unwrap();
    assert_eq!(fs::read(&store.path).unwrap(), before);
}

#[cfg(windows)]
#[test]
fn custom_c1_junction_profile_or_backup_root_is_rejected_without_writes() {
    use std::process::Command;
    for backup_link in [false, true] {
        let fixture = Fixture::new(&["L1"]);
        let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
        let parent = fixture.store.path.parent().unwrap();
        let actual = fixture._root.path().join("junction-target");
        fs::create_dir_all(&actual).unwrap();
        let link = parent.join(if backup_link { "backups" } else { "Providers" });
        if link.exists() {
            fs::rename(&link, parent.join("Unlinked-Providers")).unwrap();
        }
        let script = "New-Item -ItemType Junction -Path $env:REVERIE_C1_LINK -Target $env:REVERIE_C1_TARGET | Out-Null";
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("REVERIE_C1_LINK", &link)
            .env("REVERIE_C1_TARGET", &actual)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            fixture
                .store
                .custom_update(&snapshot, "p0", |_| Ok(()))
                .is_err()
        );
        assert_eq!(
            fs::read(&fixture.store.path).unwrap(),
            fixture
                .originals
                .iter()
                .find(|(path, _)| path == &fixture.store.path)
                .unwrap()
                .1
        );
        assert_eq!(fs::read_dir(&actual).unwrap().count(), 0);
    }
}

#[test]
fn custom_c1_save_models_updates_both_inventory_views_preserving_catalog_unknowns() {
    let fixture = Fixture::new(&["L2"]);
    let mut profile = read(&fixture.current_profile("p0"));
    profile["model_catalog"]["models"] = profile["models"].clone();
    save(&fixture.current_profile("p0"), &profile);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            row["models"] = json!([{"id":"new-model","future_model":[20]}]);
            row["model_catalog"]["models"] = row["models"].clone();
            row["model_catalog"]["connection_key"] = json!("new-synthetic");
            row["models_synced_at"] = json!(21.0);
            Ok(())
        })
        .unwrap();
    let stored = read(&fixture.current_profile("p0"));
    assert_eq!(stored["models"][0]["id"], "new-model");
    assert_eq!(stored["model_catalog"]["models"], stored["models"]);
    assert_eq!(
        stored["model_catalog"]["future_catalog"],
        json!({"keep":[2]})
    );
    assert_eq!(
        Fixture::selected(&written.effective, "p0")["models_synced_at"],
        21.0
    );
}

#[test]
fn custom_c1_read_fails_on_pending_and_manifest_integrity_is_checked_before_retry() {
    let fixture = Fixture::new(&["L1"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |_| Ok(()))
        .unwrap();
    let mut manifest = read(&written.manifest);
    manifest["after_index"]["future_root"] = json!("tampered");
    save(&written.manifest, &manifest);
    let before = fs::read(&fixture.store.path).unwrap();
    assert!(
        fixture
            .store
            .custom_retry(&fixture.legacy, &written.manifest)
            .is_err()
    );
    assert_eq!(fs::read(&fixture.store.path).unwrap(), before);
}

#[test]
fn custom_c1_independent_scopes_with_same_ids_remain_unchanged() {
    let fixture = Fixture::new(&["L1", "L3"]);
    let other = Fixture::new(&["L1", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let written = fixture
        .store
        .custom_update(&snapshot, "p0", |row| {
            row["selected_model_id"] = json!("model-a");
            row["thinking"] = json!(false);
            row["reasoning_effort"] = json!("off");
            Ok(())
        })
        .unwrap();
    other.assert_originals();
    assert!(!other.store.path.parent().unwrap().join("backups").exists());
    assert_eq!(
        Fixture::selected(&written.effective, "p0")["thinking"],
        false
    );
}

#[test]
fn custom_c1_filename_collision_uses_unicode_casefold_like_python() {
    let fixture = Fixture::new(&["L1"]);
    let mut raw = read(&fixture.store.path);
    raw["custom_providers"]["providers"][0]["name"] = json!("Straße");
    save(&fixture.store.path, &raw);
    let collision = fixture
        .store
        .path
        .parent()
        .unwrap()
        .join("Providers/STRASSE.json");
    save(&collision, &json!({"provider_id":"unowned","models":[]}));
    let original = fs::read(&collision).unwrap();
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    fixture
        .store
        .custom_update(&snapshot, "p0", |_| Ok(()))
        .unwrap();
    assert_eq!(
        fixture.current_profile("p0").file_name().unwrap(),
        "Straße-p0.json"
    );
    assert_eq!(fs::read(collision).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn custom_c1_later_profile_failure_keeps_index_old_and_retries_earlier_new_profile_safely() {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = Fixture::new(&["L1", "L2", "L3"]);
    let snapshot = fixture.store.custom_snapshot(&fixture.legacy).unwrap();
    let profile = fixture.current_profile("p1");
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(profile)
        .unwrap();
    assert!(
        fixture
            .store
            .custom_update(&snapshot, "p1", |row| {
                row["name"] = json!("Later file retry");
                Ok(())
            })
            .is_err()
    );
    fixture.assert_originals();
    let manifests: Vec<_> = fs::read_dir(fixture.store.path.parent().unwrap().join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("custom-transaction-")
        })
        .collect();
    let manifest = &manifests[0];
    let plan = read(manifest);
    assert_eq!(plan["phase"], "prepared");
    assert!(Path::new(plan["outputs"][0]["path"].as_str().unwrap()).is_file());
    assert!(
        fixture
            .store
            .custom_snapshot(&fixture.legacy)
            .unwrap_err()
            .to_string()
            .contains("pending")
    );
    drop(reader);
    let retried = fixture
        .store
        .custom_retry(&fixture.legacy, manifest)
        .unwrap();
    assert_eq!(
        Fixture::selected(&retried.effective, "p1")["name"],
        "Later file retry"
    );
    fixture
        .store
        .custom_restore(&fixture.legacy, manifest)
        .unwrap();
    fixture.assert_originals();
}

#[test]
#[ignore = "executed in independent release test processes with synthetic fixture paths"]
fn custom_c1_process_probe() {
    let index = PathBuf::from(std::env::var_os("REVERIE_C1_INDEX").expect("index fixture"));
    let legacy =
        PathBuf::from(std::env::var_os("REVERIE_C1_LEGACY").expect("explicit legacy fixture"));
    let store = ConfigStore::at(index);
    let operation = std::env::var("REVERIE_C1_OPERATION").unwrap_or_else(|_| "read".into());
    let manifest = std::env::var_os("REVERIE_C1_MANIFEST").map(PathBuf::from);
    let result: io::Result<Value> = (|| {
        if operation == "restore" {
            store.custom_restore(&legacy, manifest.as_deref().expect("restore receipt"))?;
            return Ok(json!({"effective":store.custom_snapshot(&legacy)?.effective}));
        }
        if operation == "retry" {
            let written =
                store.custom_retry(&legacy, manifest.as_deref().expect("retry receipt"))?;
            return Ok(json!({"effective":written.effective,"manifest":written.manifest}));
        }
        let snapshot = store.custom_snapshot(&legacy)?;
        if operation == "read" {
            return Ok(json!({"effective":snapshot.effective}));
        }
        if let Some(ready) = std::env::var_os("REVERIE_C1_READY") {
            fs::write(ready, b"snapshot captured")?;
            let go = PathBuf::from(std::env::var_os("REVERIE_C1_GO").expect("race barrier"));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !go.exists() {
                if std::time::Instant::now() > deadline {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "race barrier"));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let written = if operation == "add" {
            store.custom_add(&snapshot,&json!({"name":"Added independent","base_url":"https://c1-synthetic.invalid/prefix","api_key_env":"REVERIE_C1_SYNTHETIC","format":"responses"}))?
        } else {
            let name = std::env::var("REVERIE_C1_NAME")
                .unwrap_or_else(|_| "Independent update 中文😀".into());
            store.custom_update(&snapshot, "p0", |row| {
                patch(row, &json!({"patch":{"name":name}})).map(|_| ())
            })?
        };
        Ok(json!({"effective":written.effective,"manifest":written.manifest}))
    })();
    let output = match result {
        Ok(value) => json!({"ok":true,"result":value}),
        Err(error) => {
            json!({"ok":false,"error_kind":format!("{:?}",error.kind()),"error":error.to_string()})
        }
    };
    println!(
        "C1_PROBE_JSON={}",
        json!({"pid":std::process::id(),"outcome":output})
    );
}
