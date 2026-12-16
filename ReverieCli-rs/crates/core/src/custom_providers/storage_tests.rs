use super::hydrate;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

struct Fixture {
    root: tempfile::TempDir,
    index: PathBuf,
    legacy: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("custom-provider-storage-")
            .tempdir_in(env!("CARGO_MANIFEST_DIR"))
            .unwrap();
        let canonical = fs::canonicalize(root.path()).unwrap();
        let index = canonical.join("workspace/.reverie/config.json");
        let legacy = canonical.join("app/.reverie/profiles");
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        fs::create_dir_all(&legacy).unwrap();
        Self {
            root,
            index,
            legacy,
        }
    }

    fn save_index(&self, value: &Value) {
        save_json(&self.index, value);
    }

    fn profile(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.index.parent().unwrap().join("Providers").join(name);
        save_json(&path, value);
        path
    }

    fn legacy_profile(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.legacy.join(name);
        save_json(&path, value);
        path
    }

    fn read(&self, raw: &Value, profiles: &[PathBuf]) -> (io::Result<()>, Value) {
        let originals: Vec<OriginalFile> = std::iter::once(&self.index)
            .chain(profiles)
            .map(|path| OriginalFile::read(path))
            .collect();
        let mut effective = raw.clone();
        let result = hydrate(&self.index, &self.legacy, &mut effective);
        for original in originals {
            original.assert_unchanged();
        }
        assert_no_backups(self.root.path());
        (result, effective)
    }
}

struct OriginalFile {
    path: PathBuf,
    bytes: Vec<u8>,
    modified: SystemTime,
    link_modified: SystemTime,
    is_symlink: bool,
}

impl OriginalFile {
    fn read(path: &Path) -> Self {
        let link = fs::symlink_metadata(path).unwrap();
        Self {
            path: path.to_owned(),
            bytes: fs::read(path).unwrap(),
            modified: fs::metadata(path).unwrap().modified().unwrap(),
            link_modified: link.modified().unwrap(),
            is_symlink: link.file_type().is_symlink(),
        }
    }

    fn assert_unchanged(self) {
        assert_eq!(fs::read(&self.path).unwrap(), self.bytes, "{:?}", self.path);
        assert_eq!(
            fs::metadata(&self.path).unwrap().modified().unwrap(),
            self.modified,
            "modified source: {:?}",
            self.path
        );
        let link = fs::symlink_metadata(&self.path).unwrap();
        assert_eq!(link.modified().unwrap(), self.link_modified);
        assert_eq!(link.file_type().is_symlink(), self.is_symlink);
    }
}

fn save_json(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = serde_json::to_vec_pretty(value).unwrap();
    bytes.push(b'\n');
    fs::write(path, bytes).unwrap();
}

fn assert_no_backups(root: &Path) {
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        assert_ne!(entry.file_name(), "backups", "read created a backup");
        if kind.is_dir() && !kind.is_symlink() {
            assert_no_backups(&entry.path());
        }
    }
}

fn flat_profile(id: &str) -> Value {
    json!({
        "provider_id": id,
        "id": id,
        "name": "Synthetic Relay",
        "base_url": "https://storage-fixture.invalid/tenant",
        "api_key": "SYNTHETIC_STORAGE_FIXTURE_KEY",
        "format": "openai-chat",
        "enabled": true,
        "selected_model_id": "model-a",
        "models": [{"id":"model-a", "future_model":{"nested":[1,"保留 😀"]}}],
        "model_context_limits": {"model-a":96000},
        "model_catalog": {"connection_key":"d7bfb234385704c84661065f40321e2e961e9e02ba5ca746c8201483459b3dad", "future_catalog":{"keep":[2]}},
        "future_provider": {"keep":{"nested":true}}
    })
}

fn provider<'a>(config: &'a Value, id: &str) -> &'a Value {
    config["custom_providers"]["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap()
}

#[test]
fn custom_provider_hydrate_prefers_canonical_section_and_preserves_unused_alias() {
    let fixture = Fixture::new();
    let alias =
        json!({"providers":[{"id":"ignored","profile":"must-not-open.json"}],"future_alias":[1]});
    let raw = json!({
        "custom_providers":{"providers":[{"id":"canonical","future_provider":[2]}],"future_section":{"keep":true}},
        "customProviders":alias,
        "future_root":{"keep":{"nested":[3]}}
    });
    fixture.save_index(&raw);
    let (result, effective) = fixture.read(&raw, &[]);
    result.unwrap();
    assert_eq!(
        provider(&effective, "canonical")["future_provider"],
        json!([2])
    );
    assert_eq!(effective["customProviders"], alias);
    assert_eq!(
        effective["custom_providers"]["future_section"],
        json!({"keep":true})
    );
    assert_eq!(effective["future_root"], raw["future_root"]);
}

#[test]
fn custom_provider_hydrate_projects_alias_only_to_memory_without_rewriting_it() {
    let fixture = Fixture::new();
    let alias = json!({"active_provider_id":"alias","providers":[{"id":"alias","future_provider":[1]}],"future_section":[2]});
    let raw = json!({"customProviders":alias,"future_root":[3]});
    fixture.save_index(&raw);
    let (result, effective) = fixture.read(&raw, &[]);
    result.unwrap();
    assert_eq!(effective["customProviders"], alias);
    assert_eq!(effective["custom_providers"]["active_provider_id"], "alias");
    assert_eq!(provider(&effective, "alias")["future_provider"], json!([1]));
    assert_eq!(effective["custom_providers"]["future_section"], json!([2]));
    assert_eq!(effective["future_root"], json!([3]));
}

#[test]
fn custom_provider_hydrate_projects_hand_edited_mapping_without_losing_unknowns() {
    let fixture = Fixture::new();
    let raw = json!({"custom_providers":{
        "active_provider_id":"west-id",
        "providers":{
            "east-map":{"name":"East","future_provider":{"keep":[1]}},
            "ignored-key":{"id":"West ID","name":"West","future_provider":{"keep":[2]}}
        },
        "future_section":[3]
    },"future_root":[4]});
    fixture.save_index(&raw);
    let (result, effective) = fixture.read(&raw, &[]);
    result.unwrap();
    assert_eq!(
        effective["custom_providers"]["providers"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        provider(&effective, "east-map")["future_provider"],
        json!({"keep":[1]})
    );
    assert_eq!(
        provider(&effective, "west-id")["future_provider"],
        json!({"keep":[2]})
    );
    assert_eq!(effective["custom_providers"]["future_section"], json!([3]));
    assert_eq!(effective["future_root"], json!([4]));
}

#[test]
fn custom_provider_hydrate_reads_flat_l2_profile_and_retains_every_unknown_layer() {
    let fixture = Fixture::new();
    let raw = json!({
        "custom_providers":{"active_provider_id":"relay","providers":[{"id":"relay","profile":"Relay.json","future_ref":{"keep":[1]}}],"future_section":{"keep":[2]}},
        "future_root":{"keep":[3]}
    });
    fixture.save_index(&raw);
    let mut profile_data = flat_profile("relay");
    profile_data.as_object_mut().unwrap().remove("id");
    let profile = fixture.profile("Relay.json", &profile_data);
    let (result, effective) = fixture.read(&raw, &[profile]);
    result.unwrap();
    let row = provider(&effective, "relay");
    assert_eq!(row["base_url"], "https://storage-fixture.invalid/tenant");
    assert_eq!(row["selected_model_id"], "model-a");
    assert_eq!(row["future_ref"], json!({"keep":[1]}));
    assert_eq!(row["future_provider"], json!({"keep":{"nested":true}}));
    assert_eq!(
        row["models"][0]["future_model"],
        json!({"nested":[1,"保留 😀"]})
    );
    assert_eq!(row["model_catalog"]["future_catalog"], json!({"keep":[2]}));
    assert_eq!(
        row["model_catalog"]["models"][0]["future_model"],
        row["models"][0]["future_model"]
    );
    assert_eq!(
        effective["custom_providers"]["future_section"],
        json!({"keep":[2]})
    );
    assert_eq!(effective["future_root"], json!({"keep":[3]}));
    assert!(row.get("chat").is_none());
}

#[test]
fn custom_provider_hydrate_preserves_untrusted_catalog_evidence_without_exposing_its_models() {
    for mut catalog in [
        json!({}),
        json!({"connection_key":"synthetic-connection"}),
        json!({"connection_key":"", "key":"d7bfb234385704c84661065f40321e2e961e9e02ba5ca746c8201483459b3dad"}),
        json!({"connection_key":null, "key":"d7bfb234385704c84661065f40321e2e961e9e02ba5ca746c8201483459b3dad"}),
    ] {
        let fixture = Fixture::new();
        let raw = json!({"custom_providers":{"providers":[{"id":"relay","profile":"Relay.json"}]}});
        fixture.save_index(&raw);
        let mut profile_data = flat_profile("relay");
        catalog["future_catalog"] = json!({"keep":[2]});
        profile_data["model_catalog"] = catalog;
        let profile = fixture.profile("Relay.json", &profile_data);
        let (result, effective) = fixture.read(&raw, &[profile]);
        result.unwrap();
        let row = provider(&effective, "relay");
        assert_eq!(row["models"], json!([]));
        let mut expected_catalog = profile_data["model_catalog"].clone();
        expected_catalog["models"] = profile_data["models"].clone();
        assert_eq!(row["model_catalog"], expected_catalog);
        assert_eq!(row["future_provider"], profile_data["future_provider"]);
    }
}

#[test]
fn custom_provider_hydrate_l3_uses_explicit_app_root_and_only_merges_inventory_fields() {
    let fixture = Fixture::new();
    let raw = json!({"custom_providers":{"providers":[{
        "id":"legacy","catalog_profile":"Legacy.json","name":"Inline name",
        "base_url":"https://inline-fixture.invalid/original","format":"anthropic",
        "api_key":"SYNTHETIC_INLINE_FIXTURE_KEY",
        "future_provider":{"keep":[1]},"model_catalog":{"future_catalog":[2]}
    }]}});
    fixture.save_index(&raw);
    let legacy = fixture.legacy_profile(
        "Legacy.json",
        &json!({
            "provider_id":"legacy","models":[{"id":"legacy-model","future_model":[3]}],
            "model_context_limits":{"legacy-model":72000},"connection_key":"348c32584968bcd9ed825076981c61d6b906dbbeac84f8ca13867f5304ac1627",
            "name":"Must not replace inline name","base_url":"https://must-not-use.invalid",
            "format":"gemini","future_legacy_only":[4]
        }),
    );
    let decoy = fixture.index.parent().unwrap().join("profiles/Legacy.json");
    save_json(
        &decoy,
        &json!({"provider_id":"legacy","models":[{"id":"decoy"}]}),
    );
    let (result, effective) = fixture.read(&raw, &[legacy, decoy]);
    result.unwrap();
    let row = provider(&effective, "legacy");
    assert_eq!(row["name"], "Inline name");
    assert_eq!(row["base_url"], "https://inline-fixture.invalid/original");
    assert_eq!(row["format"], "anthropic");
    assert_eq!(row["models"][0]["id"], "legacy-model");
    assert_eq!(row["models"][0]["future_model"], json!([3]));
    assert_eq!(row["model_context_limits"]["legacy-model"], 72000);
    assert_eq!(
        row["model_catalog"]["connection_key"],
        "348c32584968bcd9ed825076981c61d6b906dbbeac84f8ca13867f5304ac1627"
    );
    assert_eq!(row["model_catalog"]["future_catalog"], json!([2]));
    assert_eq!(row["model_catalog"]["models"][0]["id"], "legacy-model");
    assert_eq!(row["future_provider"], json!({"keep":[1]}));
    assert!(row.get("future_legacy_only").is_none());
}

#[test]
fn custom_provider_hydrate_l2_wins_over_a_missing_legacy_catalog_reference() {
    let fixture = Fixture::new();
    let raw = json!({"custom_providers":{"providers":[{
        "id":"relay","profile":"Relay.json","catalog_profile":"does-not-exist.json",
        "future_ref":{"keep":true}
    }]}});
    fixture.save_index(&raw);
    let profile = fixture.profile("Relay.json", &flat_profile("relay"));
    let (result, effective) = fixture.read(&raw, &[profile]);
    result.unwrap();
    assert_eq!(provider(&effective, "relay")["models"][0]["id"], "model-a");
    assert_eq!(
        provider(&effective, "relay")["future_ref"],
        json!({"keep":true})
    );
}

#[test]
fn custom_provider_hydrate_reads_bom_unicode_profiles_without_changing_source_bytes() {
    let fixture = Fixture::new();
    let raw = json!({"custom_providers":{"providers":[{"id":"unicode","profile":"转发 😀.json"}]},"future_root":"原始 中文😀"});
    fixture.save_index(&raw);
    let mut index_bytes = vec![0xef, 0xbb, 0xbf];
    index_bytes.extend(fs::read(&fixture.index).unwrap());
    fs::write(&fixture.index, index_bytes).unwrap();
    let mut row = flat_profile("unicode");
    row["name"] = json!("转发站 中文😀");
    let profile = fixture.profile("转发 😀.json", &row);
    let mut profile_bytes = vec![0xef, 0xbb, 0xbf];
    profile_bytes.extend(fs::read(&profile).unwrap());
    fs::write(&profile, profile_bytes).unwrap();
    let (result, effective) = fixture.read(&raw, &[profile]);
    result.unwrap();
    assert_eq!(provider(&effective, "unicode")["name"], "转发站 中文😀");
    assert_eq!(effective["future_root"], "原始 中文😀");
}

#[test]
fn custom_provider_hydrate_reads_profile_beyond_legacy_path_length_without_migration() {
    #[cfg(windows)]
    use std::os::windows::ffi::OsStrExt;

    #[cfg(windows)]
    let path_length = |path: &Path| path.as_os_str().encode_wide().count();
    #[cfg(not(windows))]
    let path_length = |path: &Path| path.as_os_str().len();
    let mut fixture = Fixture::new();
    let mut deep = fs::canonicalize(fixture.root.path()).unwrap();
    while path_length(&deep) < 300 {
        deep.push("long-storage-profile-segment");
    }
    fs::create_dir_all(&deep).unwrap();
    fixture.index = deep.join("config.json");
    let raw = json!({"custom_providers":{"providers":[{"id":"long","profile":"Long profile 中文.json"}]}});
    fixture.save_index(&raw);
    let profile = fixture.profile("Long profile 中文.json", &flat_profile("long"));
    assert!(path_length(&profile) > 260);
    let (result, effective) = fixture.read(&raw, &[profile]);
    result.unwrap();
    assert_eq!(provider(&effective, "long")["models"][0]["id"], "model-a");
}

#[test]
fn custom_provider_hydrate_rejects_malformed_sections_and_profile_json_without_repair() {
    for section in [
        json!(null),
        json!([]),
        json!("invalid"),
        json!({"providers":"invalid"}),
        json!({"providers":[null]}),
    ] {
        let fixture = Fixture::new();
        let raw = json!({"custom_providers":section,"future_root":[1]});
        fixture.save_index(&raw);
        assert!(fixture.read(&raw, &[]).0.is_err(), "section: {section}");
    }
    for bytes in [
        b"{not-json".as_slice(),
        b"[]".as_slice(),
        b"null".as_slice(),
    ] {
        let fixture = Fixture::new();
        let raw = json!({"custom_providers":{"providers":[{"id":"relay","profile":"Relay.json"}]}});
        fixture.save_index(&raw);
        let profile = fixture.profile("Relay.json", &flat_profile("relay"));
        fs::write(&profile, bytes).unwrap();
        assert!(fixture.read(&raw, &[profile]).0.is_err());
    }
}

#[test]
fn custom_provider_hydrate_rejects_missing_profiles_and_malformed_reference_types() {
    for field in ["profile", "catalog_profile"] {
        for reference in [
            json!("missing.json"),
            json!(17),
            json!([]),
            json!({"file":"Relay.json"}),
        ] {
            let fixture = Fixture::new();
            let mut row = json!({"id":"relay"});
            row[field] = reference.clone();
            let raw = json!({"custom_providers":{"providers":[row]}});
            fixture.save_index(&raw);
            assert!(fixture.read(&raw, &[]).0.is_err(), "{field}: {reference}");
        }
    }
}

#[test]
fn custom_provider_hydrate_rejects_profile_owner_or_optional_id_mismatch() {
    for field in ["profile", "catalog_profile"] {
        for profile in [
            json!({"provider_id":"another","id":"relay","models":[]}),
            json!({"provider_id":"relay","id":"another","models":[]}),
            json!({"id":"relay","models":[]}),
        ] {
            let fixture = Fixture::new();
            let mut reference = json!({"id":"relay"});
            reference[field] = json!("Relay.json");
            let raw = json!({"custom_providers":{"providers":[reference]}});
            fixture.save_index(&raw);
            let path = if field == "profile" {
                fixture.profile("Relay.json", &profile)
            } else {
                fixture.legacy_profile("Relay.json", &profile)
            };
            assert!(fixture.read(&raw, &[path]).0.is_err(), "{field}: {profile}");
        }
    }
}

#[test]
fn custom_provider_hydrate_requires_array_inventory_in_l2_and_l3_profiles() {
    for field in ["profile", "catalog_profile"] {
        for inventory in [
            None,
            Some(Value::Null),
            Some(json!({})),
            Some(json!("invalid")),
        ] {
            let fixture = Fixture::new();
            let mut reference = json!({"id":"relay"});
            reference[field] = json!("Relay.json");
            let raw = json!({"custom_providers":{"providers":[reference]}});
            fixture.save_index(&raw);
            let mut profile = json!({"provider_id":"relay"});
            if let Some(inventory) = inventory {
                profile["models"] = inventory;
            }
            let path = if field == "profile" {
                fixture.profile("Relay.json", &profile)
            } else {
                fixture.legacy_profile("Relay.json", &profile)
            };
            assert!(fixture.read(&raw, &[path]).0.is_err(), "{field}: {profile}");
        }
    }
}

#[test]
fn custom_provider_hydrate_rejects_duplicate_ids_in_lists_mappings_and_profile_refs() {
    for section in [
        json!({"providers":[{"id":"relay"},{"id":"Relay"}]}),
        json!({"providers":{"first":{"id":"relay"},"second":{"id":"relay"}}}),
        json!({"providers":[{"id":"relay","profile":"First.json"},{"id":"relay","profile":"Second.json"}]}),
    ] {
        let fixture = Fixture::new();
        let raw = json!({"custom_providers":section});
        fixture.save_index(&raw);
        let first = fixture.profile("First.json", &flat_profile("relay"));
        let second = fixture.profile("Second.json", &flat_profile("relay"));
        assert!(fixture.read(&raw, &[first, second]).0.is_err(), "{section}");
    }
}

#[test]
fn custom_provider_hydrate_rejects_flat_filename_escapes_controls_and_reserved_names() {
    let names = [
        "../outside.json",
        "..\\outside.json",
        "nested/Relay.json",
        "nested\\Relay.json",
        "/absolute/Relay.json",
        "C:\\absolute\\Relay.json",
        ".json",
        "Relay.txt",
        "CON.json",
        "prn.json",
        "AUX.json",
        "nul.json",
        "COM1.json",
        "lpt9.json",
        "COM¹.json",
        "LPT².json",
        "bad\u{1}.json",
        "bad?.json",
        "Relay.json:stream",
    ];
    for field in ["profile", "catalog_profile"] {
        for name in names {
            let fixture = Fixture::new();
            let mut reference = json!({"id":"relay"});
            reference[field] = json!(name);
            let raw = json!({"custom_providers":{"providers":[reference]}});
            fixture.save_index(&raw);
            let outside = fixture.index.parent().unwrap().join("outside.json");
            save_json(&outside, &flat_profile("relay"));
            let nested = if field == "profile" {
                fixture.profile("nested/Relay.json", &flat_profile("relay"))
            } else {
                fixture.legacy_profile("nested/Relay.json", &flat_profile("relay"))
            };
            let error = fixture.read(&raw, &[outside, nested]).0.unwrap_err();
            assert_ne!(
                error.kind(),
                io::ErrorKind::NotFound,
                "invalid reference must be rejected before opening: {field}: {name:?}"
            );
        }
    }
    let fixture = Fixture::new();
    let outside = fs::canonicalize(fixture.root.path())
        .unwrap()
        .join("absolute.json");
    save_json(&outside, &flat_profile("relay"));
    let raw = json!({"custom_providers":{"providers":[{"id":"relay","profile":outside.to_str().unwrap()}]}});
    fixture.save_index(&raw);
    assert!(fixture.read(&raw, &[outside]).0.is_err());
}

#[cfg(unix)]
#[test]
fn custom_provider_hydrate_rejects_symlink_profiles_and_profile_directory_ancestors() {
    use std::os::unix::fs::symlink;

    for field in ["profile", "catalog_profile"] {
        for directory_link in [false, true] {
            let mut fixture = Fixture::new();
            let mut reference = json!({"id":"relay"});
            reference[field] = json!("Relay.json");
            let raw = json!({"custom_providers":{"providers":[reference]}});
            fixture.save_index(&raw);
            let target = fs::canonicalize(fixture.root.path())
                .unwrap()
                .join("actual/Relay.json");
            save_json(&target, &flat_profile("relay"));
            let profiles = if field == "profile" {
                fixture.index.parent().unwrap().join("Providers")
            } else {
                let linked_legacy = fixture.legacy.parent().unwrap().join("linked-profiles");
                fixture.legacy = linked_legacy.clone();
                linked_legacy
            };
            let profile = profiles.join("Relay.json");
            if directory_link {
                symlink(target.parent().unwrap(), &profiles).unwrap();
            } else {
                fs::create_dir_all(&profiles).unwrap();
                symlink(&target, &profile).unwrap();
            }
            let linked = if directory_link { &profiles } else { &profile };
            let before_link = fs::read_link(linked).unwrap();
            assert!(fixture.read(&raw, &[profile.clone(), target]).0.is_err());
            assert_eq!(fs::read_link(linked).unwrap(), before_link);
        }
    }
}

#[test]
fn custom_provider_hydrate_keeps_all_historic_records_above_the_creation_cap() {
    let fixture = Fixture::new();
    let providers: Vec<Value> = (0..65)
        .map(|index| json!({"id":format!("old-{index}"),"future_provider":index}))
        .collect();
    let raw =
        json!({"custom_providers":{"providers":providers,"future_section":[1]},"future_root":[2]});
    fixture.save_index(&raw);
    let (result, effective) = fixture.read(&raw, &[]);
    result.unwrap();
    assert_eq!(
        effective["custom_providers"]["providers"]
            .as_array()
            .unwrap()
            .len(),
        65
    );
    assert_eq!(provider(&effective, "old-64")["future_provider"], 64);
    assert_eq!(effective["custom_providers"]["future_section"], json!([1]));
    assert_eq!(effective["future_root"], json!([2]));
}

#[test]
fn custom_provider_hydrate_late_failure_preserves_every_original_and_creates_no_backups() {
    let fixture = Fixture::new();
    let raw = json!({"custom_providers":{"providers":[
        {"id":"first","profile":"First.json","future_ref":[1]},
        {"id":"broken","profile":"Missing.json"}
    ]},"future_root":[2]});
    fixture.save_index(&raw);
    let first = fixture.profile("First.json", &flat_profile("first"));
    let unrelated = fixture.profile("Unrelated.json", &flat_profile("unrelated"));
    assert!(fixture.read(&raw, &[first, unrelated]).0.is_err());
}

#[test]
fn custom_provider_hydrate_successful_empty_profile_inventory_overrides_inline_old_models() {
    for field in ["profile", "catalog_profile"] {
        let fixture = Fixture::new();
        let mut reference = json!({"id":"relay","models":[{"id":"old-inline-model"}]});
        reference[field] = json!("Relay.json");
        let raw = json!({"custom_providers":{"providers":[reference]}});
        fixture.save_index(&raw);
        let inventory =
            json!({"provider_id":"relay","models":[],"connection_key":"empty-connection"});
        let path = if field == "profile" {
            fixture.profile("Relay.json", &inventory)
        } else {
            fixture.legacy_profile("Relay.json", &inventory)
        };
        let (result, effective) = fixture.read(&raw, &[path]);
        result.unwrap();
        assert_eq!(provider(&effective, "relay")["models"], json!([]));
    }
}
