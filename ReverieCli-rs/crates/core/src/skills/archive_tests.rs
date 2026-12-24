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

#[test]
fn builtin_pixelcore_follows_normalized_modes_for_directories_and_archives() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let root = || Root {
        path: base.into(),
        label: "builtin_skills".into(),
        scope: "Built-in",
    };
    for name in ["pixelcore", "reverie-engine", "ordinary"] {
        fs::create_dir(base.join(name)).unwrap();
        fs::write(
            base.join(name).join("SKILL.md"),
            format!("---\nname: {name}\n---\n{name} instructions"),
        )
        .unwrap();
    }
    fs::write(base.join("pixelcore/guide.txt"), "guide").unwrap();
    let zip = base.join("pack.zip");
    archive(
        &zip,
        &[
            (
                "SKILL.md",
                b"---\nname: pixelcore\n---\npixelcore instructions",
            ),
            ("guide.txt", b"guide"),
        ],
    );
    let zipped = json!({"archive":"pack.zip","skills":["SKILL.md"],"sha256":digest(&fs::read(&zip).unwrap())});
    for package in [json!("pixelcore/SKILL.md"), zipped] {
        fs::write(
            base.join("reverie-builtin-skills.json"),
            json!([package, "reverie-engine/SKILL.md", "ordinary/SKILL.md"]).to_string(),
        )
        .unwrap();
        let scan = |mode| SkillCatalog::scan(vec![root()], mode);
        let first = scan("reverie");
        let path = first.inspect("pixelcore", &[]).unwrap()["path"]
            .as_str()
            .unwrap()
            .to_owned();
        let pins = SkillPins {
            names: vec!["pixelcore".into()],
            bindings: BTreeMap::from([(
                "pixelcore".into(),
                first.pin_binding("pixelcore").unwrap().unwrap(),
            )]),
        };
        let restored = SkillPins::from_saved(&pins.saved()).unwrap();
        for (modes, allowed) in [
            (
                &[
                    "reverie",
                    " DEFAULT ",
                    "aio",
                    "all in one",
                    "computer",
                    "computer-controller",
                    "computer controller",
                    "computer-control",
                    "computer control",
                    "computer-controler",
                    "computer controler",
                    "gamer",
                    "reverie-gamer",
                    " GaMeR ",
                ][..],
                true,
            ),
            (
                &[
                    "writer",
                    " Writer ",
                    "wstyle",
                    "atlas",
                    "reverie-atlas",
                    "deeper",
                    "reverie deeper",
                    "reverie-deeper",
                    "spec-driven",
                    "reverie-spec-driven",
                    "spec driven",
                    "spec-vibe",
                    "spec vibe",
                    "ant",
                    "reverie-ant",
                    "future",
                    "",
                ],
                false,
            ),
        ] {
            for &mode in modes {
                let catalog = scan(mode);
                let state = catalog.state_bound(mode, &restored);
                assert!(state.errors.is_empty());
                assert!(catalog.name("ordinary").is_some());
                assert_eq!(
                    catalog.name("reverie-engine").is_some(),
                    matches!(mode, "gamer" | "reverie-gamer")
                );
                assert_eq!(
                    state
                        .records
                        .iter()
                        .any(|s| s.key == "pixelcore" && s.scope == "Built-in" && s.pinned),
                    allowed,
                    "{mode}"
                );
                assert_eq!(state.pinned.unresolved.is_empty(), allowed);
                for id in ["$pixelcore", path.as_str()] {
                    assert_eq!(catalog.inspect_bound(id, &restored).is_ok(), allowed);
                    assert_eq!(catalog.pin_binding(id).unwrap().is_some(), allowed);
                    assert_eq!(catalog.read_resource(id, "guide.txt").is_ok(), allowed);
                    for op in ["inspect", "read_resource"] {
                        let q = serde_json::from_value(json!({"operation":op,"skill_name":id,"resource_path":"guide.txt","force_refresh":true})).unwrap();
                        let result =
                            catalog.model_lookup_bound(&q, &SkillPins::default(), "$pixelcore");
                        assert_eq!(result.is_ok(), allowed);
                        if let Ok(detail) = result {
                            assert_eq!(
                                detail["body"],
                                if op == "inspect" {
                                    "pixelcore instructions"
                                } else {
                                    "guide"
                                }
                            );
                        }
                    }
                }
                for op in ["list", "search"] {
                    let q = serde_json::from_value(json!({"operation":op,"query":"pixelcore"}))
                        .unwrap();
                    let items = catalog.lookup_bound(&q, &restored).unwrap();
                    assert_eq!(
                        items["items"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|row| row["key"] == "pixelcore"),
                        allowed
                    );
                }
                let (prompt, _) = catalog
                    .guidance_bound(&SkillPins::default(), "$pixelcore")
                    .unwrap();
                assert_eq!(prompt.contains("\"name\":\"pixelcore\""), allowed);
                let required = catalog.guidance_bound(&restored, "");
                assert_eq!(required.is_ok(), allowed);
                if let Ok((prompt, loaded)) = required {
                    assert!(prompt.contains("pixelcore instructions"));
                    assert_eq!(loaded.len(), 1);
                }
            }
        }
        assert!(scan("reverie").guidance_bound(&restored, "").is_ok());
    }
}

#[test]
fn builtin_pixelcore_cannot_reappear_through_an_overlapping_root_or_rebind_to_another_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    for (scope, body) in [
        ("install", "BUILTIN_BODY"),
        ("user", "USER_BODY"),
        ("workspace", "PROJECT_BODY"),
    ] {
        let p = base.join(scope).join("pixelcore");
        fs::create_dir_all(&p).unwrap();
        fs::write(
            p.join("SKILL.md"),
            format!("---\nname: pixelcore\n---\n{body}"),
        )
        .unwrap();
    }
    fs::write(
        base.join("install/reverie-builtin-skills.json"),
        r#"["pixelcore/SKILL.md"]"#,
    )
    .unwrap();
    let scan = |mode| {
        SkillCatalog::scan(
            [
                ("install", "Built-in"),
                ("install/pixelcore", "App"),
                ("user", "User"),
                ("workspace", "Workspace"),
            ]
            .map(|(p, scope)| Root {
                path: base.join(p),
                label: p.into(),
                scope,
            })
            .into(),
            mode,
        )
    };
    let enabled = scan("aio");
    let disabled = scan("writer");
    let pin = |catalog: &SkillCatalog| SkillPins {
        names: vec!["pixelcore".into()],
        bindings: BTreeMap::from([(
            "pixelcore".into(),
            catalog.pin_binding("pixelcore").unwrap().unwrap(),
        )]),
    };
    let builtin = pin(&enabled);
    let user = pin(&disabled);
    assert_eq!(
        disabled.inspect_bound("pixelcore", &builtin).unwrap()["body"],
        "USER_BODY"
    );
    assert_eq!(
        disabled.state_bound("writer", &builtin).pinned.unresolved,
        ["pixelcore"]
    );
    assert!(disabled.guidance_bound(&builtin, "").is_err());
    assert!(enabled.guidance_bound(&user, "").is_err());
    assert!(
        disabled
            .guidance_bound(&user, "")
            .unwrap()
            .0
            .contains("USER_BODY")
    );
    assert_eq!(disabled.state_bound("writer", &user).shadowed_count, 1);
    assert!(
        scan("aio")
            .guidance_bound(&builtin, "")
            .unwrap()
            .0
            .contains("BUILTIN_BODY")
    );
    let old = SkillPins::from_saved(&json!(["pixelcore"])).unwrap();
    assert!(enabled.guidance_bound(&old, "").is_err());
    assert!(disabled.guidance_bound(&old, "").is_err());
}

#[test]
fn builtin_pixelcore_replay_is_source_bound_and_preserves_the_saved_turn() -> Result<()> {
    use reverie_platform::ToolResult;
    let message = |name: &str, data: Value| {
        let result = ToolResult::ok(serde_json::to_string_pretty(&data).unwrap(), data);
        json!({"role":"tool","name":name,"tool_call_id":"turn-1","content":serde_json::to_string(&result).unwrap()})
    };
    let builtin = json!({"scope":"Built-in","key":"pixelcore","path":"INSTALL_PATH","pinned":true});
    let other = json!({"scope":"Built-in","key":"ordinary","path":"OTHER"});
    let mut original = vec![];
    for name in ["skill_lookup", "skill_search", "skills_help"] {
        for op in ["inspect", "read_resource"] {
            let mut detail = builtin.clone();
            detail["operation"] = json!(op);
            detail["body"] = json!("PRIVATE_BODY");
            original.push(message(name, detail));
        }
        for op in ["list", "search"] {
            original.push(message(name, json!({"operation":op,"count":9,"items":[builtin,other],"pinned":["pixelcore","ordinary"]})));
        }
    }
    let mut keep = vec![
        message("other_tool", builtin.clone()),
        message("skill_lookup", other.clone()),
        json!({"role":"user","content":"$pixelcore"}),
    ];
    for scope in ["Plugin", "App", "Workspace", "User"] {
        keep.push(message(
            "skill_lookup",
            json!({"scope":scope,"key":"pixelcore","body":"USER_BODY"}),
        ));
    }
    let saved = serde_json::to_vec(&original)?;
    for mode in [
        "default",
        "writer",
        "atlas",
        "spec-vibe",
        "future",
        "gamer",
        "computer",
        "reverie",
    ] {
        let mut projected: Vec<Value> = serde_json::from_slice(&saved)?;
        let mut others = keep.clone();
        project_skill_history(mode, projected.iter_mut().chain(&mut others))?;
        assert_eq!(others, keep);
        if matches!(mode, "writer" | "atlas" | "spec-vibe" | "future") {
            for item in projected {
                assert_eq!(item["tool_call_id"], "turn-1");
                let text = item["content"].as_str().unwrap();
                assert!(
                    !text.contains("PRIVATE_BODY") && !text.contains("INSTALL_PATH"),
                    "{mode}"
                );
                let result: ToolResult = serde_json::from_str(text)?;
                if result.success {
                    assert_eq!(result.data["items"], json!([other]));
                    assert_eq!(result.data["pinned"], json!(["ordinary"]));
                    assert_eq!(result.data["count"], 8);
                    assert_eq!(serde_json::from_str::<Value>(&result.output)?, result.data);
                } else {
                    assert!(result.output.is_empty() && result.data == json!({}));
                }
            }
        } else {
            assert_eq!(projected, original);
        }
    }
    Ok(())
}
