use super::*;
use std::io::Write;

fn write(path: &Path, entries: &[(&str, &[u8])]) {
    let mut output = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, bytes) in entries {
        output
            .start_file(
                *name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        output.write_all(bytes).unwrap();
    }
    output.finish().unwrap();
}

#[test]
fn indexes_selected_packages_and_reads_exact_members_without_extraction() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("reference.zip");
    let body = "正文 😀\r\n";
    write(
        &path,
        &[
            ("SKILL.md", body.as_bytes()),
            ("A/SKILL.md", b"nested"),
            ("LICENSE", b"original license"),
        ],
    );
    let original = fs::read(&path).unwrap();
    let archive = SkillArchive::open(&path, temporary.path()).unwrap();
    assert_eq!(archive.skill_members(), ["SKILL.md"]);
    assert_eq!(archive.read("SKILL.md").unwrap(), body.as_bytes());
    assert_eq!(archive.read("LICENSE").unwrap(), b"original license");
    assert!(archive.contains("A/SKILL.md"));
    assert!(
        archive
            .virtual_path("SKILL.md")
            .to_string_lossy()
            .ends_with("reference.zip!/SKILL.md")
    );
    assert_eq!(archive.hash, crate::plugins::package::digest(&original));
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 1);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn rejects_unsafe_paths_unicode_aliases_file_collisions_and_links() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("unsafe.zip");
    for name in [
        "../outside",
        "/absolute",
        "C:/drive",
        "a\\b",
        "a//b",
        "./SKILL.md",
        "CON.txt",
        "trailing./file",
    ] {
        write(&path, &[("SKILL.md", b"body"), (name, b"unsafe")]);
        assert!(
            SkillArchive::open(&path, temporary.path()).is_err(),
            "{name}"
        );
    }
    for (one, two) in [
        ("Name.txt", "name.TXT"),
        ("é.txt", "e\u{301}.txt"),
        ("FILE", "file/child"),
    ] {
        write(
            &path,
            &[("SKILL.md", b"body"), (one, b"one"), (two, b"two")],
        );
        assert!(
            SkillArchive::open(&path, temporary.path()).is_err(),
            "{one} {two}"
        );
    }
    let mut output = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    output
        .add_symlink(
            "SKILL.md",
            "../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    output.finish().unwrap();
    assert!(SkillArchive::open(&path, temporary.path()).is_err());
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 1);
}

#[test]
fn refuses_changed_bytes_crc_errors_and_oversized_members() {
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("reference.zip");
    write(&path, &[("SKILL.md", b"original-body")]);
    let archive = SkillArchive::open(&path, temporary.path()).unwrap();
    write(&path, &[("SKILL.md", b"replaced-body")]);
    assert!(archive.read("SKILL.md").is_err());
    let mut bytes = fs::read(&path).unwrap();
    let offset = bytes
        .windows(b"replaced-body".len())
        .position(|part| part == b"replaced-body")
        .unwrap();
    bytes[offset] ^= 1;
    fs::write(&path, bytes).unwrap();
    let corrupted = SkillArchive::open(&path, temporary.path()).unwrap();
    assert!(corrupted.read("SKILL.md").is_err());
    write(
        &path,
        &[
            ("SKILL.md", b"body"),
            ("large.txt", &vec![b'x'; MAX_TEXT_BYTES + 1]),
        ],
    );
    let oversized = SkillArchive::open(&path, temporary.path()).unwrap();
    assert!(oversized.read("large.txt").is_err());
    assert_eq!(oversized.read("SKILL.md").unwrap(), b"body");
    assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 1);
}

#[test]
fn builtin_registration_preserves_loose_entries_and_binds_archive_members() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let file = root.join("reference.zip");
    write(&file, &[("SKILL.md", b"body")]);
    let hash = crate::plugins::package::digest(&fs::read(&file).unwrap());
    fs::write(root.join("reverie-builtin-skills.json"), serde_json::to_vec(&json!(["loose/SKILL.md", {"archive":"reference.zip","sha256":hash,"skills":["SKILL.md"]}])).unwrap()).unwrap();
    let registry = BuiltinRegistration::read(root).unwrap();
    assert!(registry.files.contains(&root.join("loose/SKILL.md")));
    assert_eq!(registry.archives[&file].0, hash);
    assert_eq!(
        registry.archives[&file].1,
        BTreeSet::from(["SKILL.md".into()])
    );
    for entry in [
        json!({"archive":"../outside.zip","sha256":hash,"skills":["SKILL.md"]}),
        json!({"archive":"reference.zip","sha256":"invalid","skills":["SKILL.md"]}),
        json!({"archive":"reference.zip","sha256":hash,"skills":["SKILL.md","SKILL.md"]}),
        json!({"archive":"reference.zip","sha256":hash,"skills":[]}),
    ] {
        fs::write(
            root.join("reverie-builtin-skills.json"),
            serde_json::to_vec(&vec![entry]).unwrap(),
        )
        .unwrap();
        assert!(BuiltinRegistration::read(root).is_err());
    }
}
