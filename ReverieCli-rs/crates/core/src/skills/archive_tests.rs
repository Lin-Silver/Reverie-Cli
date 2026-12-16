use super::*;
use std::io::Write;

fn archive(path: &Path, files: &[(&str, &[u8])]) {
    let mut output = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, bytes) in files {
        output
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(bytes).unwrap();
    }
    output.finish().unwrap();
}

fn scan(root: &Path) -> SkillCatalog {
    SkillCatalog::scan(
        vec![Root {
            path: root.to_owned(),
            label: "ZIP fixture".into(),
            scope: "App",
        }],
        "reverie",
    )
}

#[test]
fn zip_only_skill_reads_original_bytes_without_extracting_and_keeps_source_binding() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let file = root.join("reference.zip");
    let raw = "---\nname: zipped\ndescription: archive fixture\n---\n完整正文 😀\n";
    let reference = "参考原字节\r\n第二行 😀\n";
    archive(
        &file,
        &[
            ("package/SKILL.md", raw.as_bytes()),
            (
                "package/agents/openai.yaml",
                b"policy:\n  allow_implicit_invocation: false\n",
            ),
            ("package/references/中文.txt", reference.as_bytes()),
            ("package/references/binary.bin", &[0, 1, 2]),
            ("LICENSE", b"Archive fixture license"),
        ],
    );
    let original = fs::read(&file).unwrap();
    let catalog = scan(root);
    assert_eq!(catalog.state("reverie", &[]).records.len(), 1);
    let inspected = catalog.inspect("zipped", &[]).unwrap();
    assert_eq!(inspected["body"], "完整正文 😀");
    assert_eq!(inspected["content_hash"], digest(raw.as_bytes()));
    assert_eq!(inspected["allow_implicit_invocation"], false);
    assert_eq!(inspected["storage"]["kind"], "zip");
    assert_eq!(inspected["storage"]["member"], "package/SKILL.md");
    assert_eq!(
        catalog
            .read_resource("zipped", "references/中文.txt")
            .unwrap()
            .0,
        reference
    );
    assert!(catalog.read_resource("zipped", "../LICENSE").is_err());
    assert!(
        catalog
            .read_resource("zipped", "references/binary.bin")
            .is_err()
    );
    let pins = SkillPins {
        names: vec!["zipped".into()],
        bindings: BTreeMap::from([(
            "zipped".into(),
            catalog.pin_binding("zipped").unwrap().unwrap(),
        )]),
    };
    assert!(catalog.guidance_bound(&pins, "work").is_ok());
    assert!(scan(root).guidance_bound(&pins, "work").is_ok());
    assert_eq!(fs::read(&file).unwrap(), original);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    fs::rename(&file, root.join("renamed.zip")).unwrap();
    assert_eq!(
        scan(root).state_bound("reverie", &pins).pinned.unresolved,
        ["zipped"]
    );
}
