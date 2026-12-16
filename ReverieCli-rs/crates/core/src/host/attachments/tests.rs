use super::*;
use std::fs;

fn standard() -> (Value, Value) {
    (
        json!({"active_model_source":"standard"}),
        json!({"model":"vision-test","supports_vision":true}),
    )
}

#[test]
fn attachment_reference_records_actual_bytes_and_preserves_card_metadata() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bytes = b"\xef\xbb\xbfcurrent text";
    fs::write(root.path().join("current.txt"), bytes)?;
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        "request",
        &json!([{"id":"keep","relativePath":"current.txt","kind":"reference","size":1,
            "version":"stale","thumbnail":"data:image/png;base64,preview","extra":{"keep":true}}]),
        &config,
        &model,
    )?;
    assert_eq!(input.attachments[0]["size"], bytes.len());
    assert_eq!(input.attachments[0]["version"], digest(bytes));
    assert_eq!(input.attachments[0]["sha256"], digest(bytes));
    assert_eq!(input.attachments[0]["extra"], json!({"keep":true}));
    assert!(input.attachments[0].get("thumbnail").is_none());
    assert!(input.content.as_str().unwrap().contains("\ncurrent text"));
    assert!(!input.content.as_str().unwrap().contains('\u{feff}'));
    Ok(())
}

#[test]
fn attachment_cards_use_project_root_and_inline_media_use_execution_root() -> Result<()> {
    let project = tempfile::tempdir()?;
    let execution = tempfile::tempdir()?;
    fs::write(project.path().join("same image.png"), b"project image")?;
    fs::write(execution.path().join("same image.png"), b"execution image")?;
    let (config, model) = standard();
    let input = prepare_with_roots(
        project.path(),
        execution.path(),
        "@\"same image.png\"",
        &json!([{"relativePath":"same image.png"}]),
        &config,
        &model,
    )?;

    let parts = input.content.as_array().expect("visual content");
    let inline = parts
        .iter()
        .find(|part| part["type"] == "local_image" && part["workspace_root"] == "execution")
        .expect("inline image from execution root");
    let card = parts
        .iter()
        .find(|part| part["type"] == "local_image" && part["workspace_root"] == "project")
        .expect("composer card image from project root");
    assert_eq!(inline["version"], digest(b"execution image"));
    assert_eq!(card["version"], digest(b"project image"));
    assert_eq!(input.attachments[0]["version"], digest(b"project image"));
    Ok(())
}

#[test]
fn attachment_copy_rejects_changed_content_but_references_refresh() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("copy.txt"), "changed")?;
    let (config, model) = standard();
    let error = prepare(
        root.path(),
        "",
        &json!([{"relativePath":"copy.txt","kind":"copy","version":digest(b"original")}]),
        &config,
        &model,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("copy changed"), "{error}");
    assert!(error.contains("copy.txt"), "{error}");
    assert!(
        prepare(
            root.path(),
            "",
            &json!([{"relativePath":"copy.txt","kind":"copy","version":1}]),
            &config,
            &model,
        )
        .is_err()
    );
    assert!(
        prepare(
            root.path(),
            "",
            &json!([{"relativePath":"copy.txt","kind":"reference","version":"old"}]),
            &config,
            &model,
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn attachment_ready_shape_count_and_kind_are_checked() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("a.txt"), "a")?;
    let (config, model) = standard();
    for status in ["pending", "failed", "cancelled", "unknown"] {
        let error = prepare(
            root.path(),
            "",
            &json!([{"relativePath":"a.txt","status":status}]),
            &config,
            &model,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("unfinished"), "{error}");
    }
    for raw in [
        json!({}),
        json!([null]),
        json!([{"relativePath":"a.txt","kind":"upload"}]),
    ] {
        assert!(prepare(root.path(), "", &raw, &config, &model).is_err());
    }
    let cards = json!(vec![json!({"relativePath":"a.txt"}); 21]);
    let error = prepare(root.path(), "", &cards, &config, &model)
        .unwrap_err()
        .to_string();
    assert!(error.contains("20 attachments"), "{error}");
    Ok(())
}

#[test]
fn attachment_explicit_byte_limits_include_exact_boundaries() -> Result<()> {
    assert_eq!(checked_total(0, MAX_FILE_BYTES)?, MAX_FILE_BYTES);
    assert_eq!(
        checked_total(150 * 1024 * 1024, MAX_FILE_BYTES)?,
        MAX_TOTAL_BYTES
    );
    assert!(checked_total(0, MAX_FILE_BYTES + 1).is_err());
    assert!(checked_total(MAX_TOTAL_BYTES, 1).is_err());
    let root = tempfile::tempdir()?;
    fs::File::create(root.path().join("large.txt"))?.set_len(MAX_FILE_BYTES + 1)?;
    let (config, model) = standard();
    let error = prepare(
        root.path(),
        "",
        &json!([{"relativePath":"large.txt"}]),
        &config,
        &model,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("50 MiB"), "{error}");
    Ok(())
}

#[test]
fn attachment_line_window_matches_python_indices_and_splitlines() -> Result<()> {
    let root = tempfile::tempdir()?;
    let text = format!(
        "\u{feff}{}",
        (1..=50)
            .map(|i| format!("L{i}"))
            .collect::<Vec<_>>()
            .join("\r\n")
    );
    fs::write(root.path().join("lines.txt"), text)?;
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        "",
        &json!([{"relativePath":"lines.txt","line":10}]),
        &config,
        &model,
    )?;
    let content = input.content.as_str().unwrap();
    assert!(content.contains(", line 10)\nL7\nL8\n"));
    assert!(content.ends_with("L45\nL46"));
    assert_eq!(
        python_lines("a\rb\r\nc\u{85}d\u{2028}e\u{2029}"),
        vec!["a", "b", "c", "d", "e"]
    );
    Ok(())
}

#[test]
fn attachment_line_zero_preserves_python_truthiness_before_integer_conversion() -> Result<()> {
    assert_eq!(line_number(None)?, (1, false));
    assert_eq!(line_number(Some(&json!(0)))?, (1, false));
    assert_eq!(line_number(Some(&json!("0")))?, (1, true));
    assert_eq!(line_number(Some(&json!(0.5)))?, (1, true));
    assert_eq!(line_number(Some(&json!(-2)))?, (1, true));
    assert_eq!(line_number(Some(&json!("")))?, (1, false));
    Ok(())
}

#[test]
fn attachment_truncation_counts_unicode_characters() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("unicode.txt"),
        "😀".repeat(MAX_TEXT_CHARS + 1),
    )?;
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        "",
        &json!([{"relativePath":"unicode.txt"}]),
        &config,
        &model,
    )?;
    let content = input.content.as_str().unwrap();
    assert_eq!(content.matches('😀').count(), MAX_TEXT_CHARS);
    assert!(content.ends_with("[Content truncated at 200000 characters]"));
    assert_eq!(input.attachments[0]["truncated"], true);
    Ok(())
}

#[test]
fn attachment_mixed_and_inline_media_keep_selected_order_without_duplicates() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("one photo.png"), b"one")?;
    fs::write(root.path().join("two.webp"), b"two")?;
    fs::write(root.path().join("after.txt"), "after image")?;
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        "look @\"one photo.png\" @\"one photo.png\"",
        &json!([{"relativePath":"one photo.png"},{"relativePath":"after.txt"},{"relativePath":"two.webp","mime":"audio/forged"}]),
        &config,
        &model,
    )?;
    let parts = input.content.as_array().unwrap();
    assert!(
        parts[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("look\n\nAttached local image files:")
    );
    assert_eq!(parts[1]["type"], "local_image");
    assert!(parts[2]["text"].as_str().unwrap().contains("after image"));
    assert!(
        parts[3]["text"]
            .as_str()
            .unwrap()
            .contains("Attached local image files:")
    );
    assert_eq!(parts[4]["file_path"], "two.webp");
    assert_eq!(parts[4]["mime_type"], "image/webp");
    assert_eq!(parts.len(), 5);
    assert_eq!(input.attachments.len(), 3);
    assert!(!input.content.to_string().contains("base64"));
    Ok(())
}

#[test]
fn attachment_plain_text_and_non_media_mentions_remain_text() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        "  read  @notes.txt  ",
        &Value::Null,
        &config,
        &model,
    )?;
    assert_eq!(input.content, "  read  @notes.txt  ");
    assert!(input.attachments.is_empty());
    assert!(prepare(root.path(), "@missing.png", &json!([]), &config, &model).is_err());
    Ok(())
}

#[test]
fn attachment_text_without_parsed_media_preserves_exact_whitespace() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (config, model) = standard();
    for text in [
        "  first  line\r\n\tsecond\t \r\n",
        "\r\n  read  @notes.txt\t \r\n",
        "  user@example.png  \r\n",
        " \t \r\n",
    ] {
        let input = prepare(root.path(), text, &Value::Null, &config, &model)?;
        assert_eq!(input.content, text);
        assert!(input.attachments.is_empty());
    }
    Ok(())
}

#[test]
fn attachment_explicit_cards_keep_the_original_prompt_whitespace() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("notes.txt"), "notes")?;
    fs::write(root.path().join("image.png"), b"image")?;
    let (config, model) = standard();
    let text = "  original  prompt\r\n\tsecond line  ";
    for path in ["notes.txt", "image.png"] {
        let input = prepare(
            root.path(),
            text,
            &json!([{"relativePath":path}]),
            &config,
            &model,
        )?;
        if let Some(prepared_text) = input.content.as_str() {
            assert!(prepared_text.starts_with(&format!("{text}\n\n")));
        } else {
            assert_eq!(input.content[0]["text"], text);
            assert_eq!(input.content[1]["type"], "text");
            assert_eq!(input.content[2]["type"], "local_image");
        }
    }
    Ok(())
}

#[test]
fn attachment_inline_count_does_not_expand_explicit_card_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut mentions = Vec::new();
    for index in 0..=MAX_ATTACHMENTS {
        let path = format!("image-{index}.png");
        fs::write(root.path().join(&path), [index as u8])?;
        mentions.push(format!("@{path}"));
    }
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        &mentions.join(" "),
        &json!([]),
        &config,
        &model,
    )?;
    assert!(input.attachments.is_empty());
    assert_eq!(
        input
            .content
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["type"] == "local_image")
            .count(),
        MAX_ATTACHMENTS + 1
    );
    Ok(())
}

#[test]
fn attachment_binary_missing_directory_and_escape_are_explicit_errors() -> Result<()> {
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    fs::write(root.path().join("binary.pdf"), [0xff, 0x00])?;
    fs::write(outside.path().join("outside.txt"), "private")?;
    let (config, model) = standard();
    let error = prepare(
        root.path(),
        "",
        &json!([{"relativePath":"binary.pdf"}]),
        &config,
        &model,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("binary format"), "{error}");
    for path in [
        "missing.txt".to_owned(),
        ".".to_owned(),
        "../outside.txt".to_owned(),
        outside
            .path()
            .join("outside.txt")
            .to_string_lossy()
            .into_owned(),
    ] {
        assert!(
            prepare(
                root.path(),
                "",
                &json!([{"relativePath":path}]),
                &config,
                &model
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn attachment_visual_gates_reject_modelscope_unmarked_models_and_video() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("image.png"), b"image")?;
    fs::write(root.path().join("video.mp4"), b"video")?;
    for (config, model, path, expected) in [
        (
            json!({"active_model_source":"modelscope"}),
            json!({"provider":"openai-chat","supports_vision":false,"vision_modalities":[]}),
            "image.png",
            "supports_vision=true",
        ),
        (
            json!({"active_model_source":"standard"}),
            json!({"supports_vision":false}),
            "image.png",
            "supports_vision=true",
        ),
        (
            json!({"active_model_source":"standard"}),
            json!({"supports_vision":true,"vision_modalities":["image","video"]}),
            "video.mp4",
            "does not support video",
        ),
        (
            json!({"active_model_source":"nvidia"}),
            json!({"vision":true,"vision_modalities":["image","video"]}),
            "video.mp4",
            "NVIDIA",
        ),
    ] {
        let error = prepare(
            root.path(),
            "",
            &json!([{"relativePath":path}]),
            &config,
            &model,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(expected), "{error}");
    }
    Ok(())
}

#[test]
fn modelscope_attachment_route_allows_catalogued_images_and_rejects_video() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("image.png"), b"image bytes")?;
    fs::write(root.path().join("video.mp4"), b"video bytes")?;
    let config = json!({"active_model_source":"modelscope"});
    let model = json!({"model":"Qwen/Qwen3.8-27B","model_source":"modelscope","provider":"openai-chat",
        "supports_vision":true,"vision_modalities":["image"]});

    let input = prepare(
        root.path(),
        "describe this",
        &json!([{"relativePath":"image.png"}]),
        &config,
        &model,
    )?;
    let recorded = vec![json!({"role":"user","content":input.content})];
    let wire = materialize_messages(root.path(), &recorded, &config, &model)?;
    assert!(wire[0]["content"].as_array().unwrap().iter().any(|part| {
        part["type"] == "image_url"
            && part["image_url"]["url"]
                .as_str()
                .unwrap_or_default()
                .starts_with("data:image/png;base64,")
    }));

    let no_image_modality = json!({"model_source":"modelscope","provider":"openai-chat",
        "supports_vision":true,"vision_modalities":[]});
    let error = prepare(
        root.path(),
        "describe this",
        &json!([{"relativePath":"image.png"}]),
        &config,
        &no_image_modality,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("image modality support"), "{error}");

    let wrong_route = json!({"model_source":"standard","provider":"openai-chat",
        "supports_vision":true,"vision_modalities":["image"]});
    let error = prepare(
        root.path(),
        "describe this",
        &json!([{"relativePath":"image.png"}]),
        &config,
        &wrong_route,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("configured route"), "{error}");

    let error = prepare(
        root.path(),
        "describe this",
        &json!([{"relativePath":"video.mp4"}]),
        &config,
        &model,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("does not support video"), "{error}");
    Ok(())
}

#[test]
fn nvidia_attachment_route_materializes_only_explicitly_supported_image_and_video() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("image.png"), b"image bytes")?;
    fs::write(root.path().join("video.mp4"), b"video bytes")?;
    let config = json!({"active_model_source":"nvidia"});
    for (id, path, kind) in [
        ("minimaxai/minimax-m3.1-flash", "video.mp4", "video_url"),
        (
            "nvidia/nemotron-3.5-super-vl-120b-a12b",
            "image.png",
            "image_url",
        ),
        (
            "mistralai/mistral-large-4-1t-a52b",
            "image.png",
            "image_url",
        ),
        ("meta/muse-glimmer-30b", "image.png", "image_url"),
    ] {
        let model =
            crate::nvidia::runtime(&json!({"api_key":"fixture","selected_model_id":id})).unwrap();
        let input = prepare(
            root.path(),
            "  original request  ",
            &json!([{"relativePath":path}]),
            &config,
            &model,
        )?;
        let recorded = vec![json!({"role":"user","content":input.content})];
        let wire = materialize_messages(root.path(), &recorded, &config, &model)?;
        assert!(
            wire[0]["content"]
                .as_array()
                .unwrap()
                .iter()
                .any(|part| part["type"] == kind)
        );
        assert!(!serde_json::to_string(&recorded).unwrap().contains("data:"));
        assert_eq!(
            input.attachments[0]["sha256"],
            digest(&fs::read(root.path().join(path))?)
        );
    }
    for (id, path) in [
        ("nvidia/nemotron-3.5-bolt-e4b", "image.png"),
        ("mistralai/mistral-large-4-1t-a52b", "video.mp4"),
    ] {
        let model =
            crate::nvidia::runtime(&json!({"api_key":"fixture","selected_model_id":id})).unwrap();
        assert!(
            prepare(
                root.path(),
                "",
                &json!([{"relativePath":path}]),
                &config,
                &model
            )
            .is_err()
        );
    }
    let mut model = crate::nvidia::runtime(
        &json!({"api_key":"fixture","selected_model_id":"minimaxai/minimax-m3.1-flash"}),
    )
    .unwrap();
    model["model_source"] = json!("standard");
    assert!(
        prepare(
            root.path(),
            "",
            &json!([{"relativePath":"video.mp4"}]),
            &config,
            &model
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn attachment_materialization_processes_all_history_on_a_request_copy() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("one.png"), b"first")?;
    fs::write(root.path().join("two.gif"), b"second")?;
    let messages = vec![
        json!({"role":"user","content":[{"type":"local_image","file_path":"one.png","file_size":5,"version":digest(b"first")}],"metadata":{"keep":true}}),
        json!({"role":"assistant","content":"old response","provider_content":{"keep":1}}),
        json!({"role":"user","content":[{"type":"input_text","text":" current "},{"type":"local_image","file_path":"two.gif","sha256":digest(b"second")},{"type":"vendor_part","opaque":true}]}),
    ];
    let original = messages.clone();
    let (config, model) = standard();
    let request = materialize_messages(root.path(), &messages, &config, &model)?;
    assert_eq!(messages, original);
    assert_eq!(
        request[0]["content"][0],
        json!({"type":"image_url","image_url":{"url":"data:image/png;base64,Zmlyc3Q="}})
    );
    assert_eq!(request[0]["metadata"], original[0]["metadata"]);
    assert_eq!(request[1], original[1]);
    assert_eq!(
        request[2]["content"][0],
        json!({"type":"text","text":" current "})
    );
    assert_eq!(
        request[2]["content"][1]["image_url"]["url"],
        "data:image/gif;base64,c2Vjb25k"
    );
    assert_eq!(request[2]["content"][2], original[2]["content"][2]);
    Ok(())
}

#[test]
fn attachment_materialization_preserves_exact_text_whitespace() -> Result<()> {
    let root = tempfile::tempdir()?;
    let text = "  first  line\r\n\tsecond\t \r\n";
    let messages = vec![json!({"role":"user","content":[
        text,
        {"type":"text","text":text},
        {"type":"input_text","text":text},
        {"type":"output_text","text":text},
        {"type":"text","text":" \t \r\n"}
    ]})];
    let original = messages.clone();
    let (config, model) = standard();
    let request = materialize_messages(root.path(), &messages, &config, &model)?;
    assert_eq!(messages, original);
    assert_eq!(request[0]["content"].as_array().unwrap().len(), 5);
    for part in request[0]["content"].as_array().unwrap().iter().take(4) {
        assert_eq!(part["text"], text);
    }
    assert_eq!(request[0]["content"][4]["text"], " \t \r\n");
    Ok(())
}

#[test]
fn attachment_materialization_rejects_changed_invalid_or_wrong_kind_markers() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("image.png"), b"current")?;
    fs::write(root.path().join("text.txt"), b"text")?;
    let (config, model) = standard();
    for part in [
        json!({"type":"local_image","file_path":"image.png","version":digest(b"before")}),
        json!({"type":"local_image","file_path":"image.png","version":"invalid"}),
        json!({"type":"local_image","file_path":"image.png","version":digest(b"current"),"sha256":digest(b"before")}),
        json!({"type":"local_image","file_path":"image.png","file_size":1}),
        json!({"type":"local_image","file_path":"image.png","file_size":-1}),
        json!({"type":"local_image","file_path":7,"path":"image.png"}),
        json!({"type":"local_image","file_path":"text.txt"}),
        json!({"type":"local_video","file_path":"image.png"}),
        json!({"type":"local_audio","file_path":"image.png"}),
        json!({"type":"local_image","file_path":"../image.png"}),
        json!({"type":"local_image"}),
    ] {
        let messages = vec![json!({"role":"user","content":[part]})];
        let original = messages.clone();
        assert!(materialize_messages(root.path(), &messages, &config, &model).is_err());
        assert_eq!(messages, original);
    }
    Ok(())
}

#[test]
fn attachment_legacy_local_markers_materialize_without_rewriting_history() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("legacy.png"), b"old")?;
    let messages = vec![
        json!({"role":"user","content":["text",{"type":"local_image","path":"legacy.png","mime_type":"forged/type"}]}),
    ];
    let (config, model) = standard();
    let request = materialize_messages(root.path(), &messages, &config, &model)?;
    assert_eq!(messages[0]["content"][1]["type"], "local_image");
    assert_eq!(
        request[0]["content"][1]["image_url"]["url"],
        "data:image/png;base64,b2xk"
    );
    assert!(
        materialize_messages(
            root.path(),
            &messages,
            &json!({"active_model_source":"modelscope"}),
            &model
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn attachment_materialization_uses_recorded_root_and_defaults_legacy_markers_to_execution()
-> Result<()> {
    let project = tempfile::tempdir()?;
    let execution = tempfile::tempdir()?;
    fs::write(project.path().join("shared.png"), b"project")?;
    fs::write(execution.path().join("shared.png"), b"execution")?;
    let messages = vec![json!({"role":"user","content":[
        {"type":"local_image","file_path":"shared.png","file_size":7,
            "version":digest(b"project"),"workspace_root":"project"},
        {"type":"local_image","file_path":"shared.png","file_size":9,
            "version":digest(b"execution"),"workspace_root":"execution"},
        {"type":"local_image","file_path":"shared.png","file_size":9,
            "version":digest(b"execution")}
    ]})];
    let (config, model) = standard();
    let request = materialize_messages_with_roots(
        project.path(),
        execution.path(),
        &messages,
        &config,
        &model,
    )?;
    assert_eq!(
        request[0]["content"][0]["image_url"]["url"],
        "data:image/png;base64,cHJvamVjdA=="
    );
    assert_eq!(
        request[0]["content"][1]["image_url"]["url"],
        "data:image/png;base64,ZXhlY3V0aW9u"
    );
    assert_eq!(request[0]["content"][1], request[0]["content"][2]);
    Ok(())
}

#[test]
fn attachment_media_estimates_follow_frozen_python_thresholds() {
    assert_eq!(Media::Image.tokens(256 * 1024), 1024);
    assert_eq!(Media::Image.tokens(256 * 1024 + 1), 1536);
    assert_eq!(Media::Image.tokens(1024 * 1024 + 1), 2048);
    assert_eq!(Media::Video.tokens(5 * 1024 * 1024), 8192);
    assert_eq!(Media::Video.tokens(5 * 1024 * 1024 + 1), 16384);
    assert_eq!(Media::Video.tokens(50 * 1024 * 1024 + 1), 32768);
}

#[cfg(unix)]
#[test]
fn attachment_symlinks_resolve_inside_and_cannot_escape_workspace() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    fs::write(root.path().join("inside.txt"), "inside")?;
    fs::write(outside.path().join("secret.txt"), "secret")?;
    symlink(root.path().join("inside.txt"), root.path().join("link.txt"))?;
    symlink(
        outside.path().join("secret.txt"),
        root.path().join("escape.txt"),
    )?;
    let (config, model) = standard();
    let input = prepare(
        root.path(),
        "",
        &json!([{"relativePath":"link.txt"}]),
        &config,
        &model,
    )?;
    assert_eq!(input.attachments[0]["relativePath"], "inside.txt");
    assert!(
        prepare(
            root.path(),
            "",
            &json!([{"relativePath":"escape.txt"}]),
            &config,
            &model
        )
        .is_err()
    );
    Ok(())
}
