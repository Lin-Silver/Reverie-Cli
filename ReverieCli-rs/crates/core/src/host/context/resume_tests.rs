use super::*;
use crate::Kernel;
use serde_json::Map;

fn fixture(message: &Value) -> (tempfile::TempDir, tempfile::TempDir, KernelHost, String) {
    let project = tempfile::tempdir().unwrap();
    let app = tempfile::tempdir().unwrap();
    let mut kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
    let store = kernel.session_store().unwrap();
    let session = store.create(None, Map::new()).unwrap();
    store
        .append(&session.id, "original-input", std::slice::from_ref(message))
        .unwrap();
    (project, app, KernelHost::new(kernel), session.id)
}

#[test]
fn resumed_raw_prompt_preserves_unexpanded_text_and_complete_message() {
    let raw = "  原文 @\"chapter one.txt\"\r\n😀\n";
    let user = json!({"role":"user","raw_prompt":raw,"content":"expanded file content","attachments":[{"path":"chapter one.txt","sha256":"original"}],"unknown":{"keep":true}});
    let (_project, _app, host, id) = fixture(&user);
    let resumed = host
        .resumed_user(
            &json!({"sessionId":id,"prompt":raw,"message":raw,"attachments":user["attachments"]}),
        )
        .unwrap();
    assert_eq!(resumed.prompt, raw);
    assert_eq!(resumed.message, user);
    assert_eq!(resumed.sequence, 0);
    assert_eq!(resumed.source.message_count, 1);
    assert!(
        host.resumed_user(&json!({"sessionId":id,"prompt":"expanded file content"}))
            .is_err()
    );
}

#[test]
fn resumed_attachment_only_preserves_empty_raw_prompt_and_media() {
    let user = json!({"role":"user","raw_prompt":"","content":[{"type":"local_image","file_path":"图像.png","sha256":"original"}],"attachments":[{"path":"图像.png","sha256":"original"}]});
    let (_project, _app, host, id) = fixture(&user);
    let resumed = host
        .resumed_user(&json!({"sessionId":id,"prompt":"","attachments":user["attachments"]}))
        .unwrap();
    assert_eq!(resumed.prompt, "");
    assert_eq!(resumed.message, user);
}

#[test]
fn resumed_text_attachment_only_preserves_empty_raw_prompt_and_expansion() {
    let user = json!({"role":"user","raw_prompt":"","content":"<attached_file>exact source text</attached_file>","attachments":[{"path":"chapter.txt","sha256":"original"}]});
    let (_project, _app, host, id) = fixture(&user);
    let resumed = host.resumed_user(&json!({"sessionId":id})).unwrap();
    assert_eq!(resumed.prompt, "");
    assert_eq!(resumed.message, user);
}

#[test]
fn resumed_legacy_text_preserves_exact_original_and_nonstring_raw_falls_back() {
    for raw in [Value::Null, json!({"unexpected":true})] {
        let text = "完整原文\r\n第二行😀\n";
        let user = json!({"role":"user","content":text,"raw_prompt":raw});
        let (_project, _app, host, id) = fixture(&user);
        let resumed = host
            .resumed_user(&json!({"sessionId":id,"message":text}))
            .unwrap();
        assert_eq!(resumed.prompt, text);
        assert_eq!(resumed.message, user);
    }
}

#[test]
fn resumed_legacy_multipart_accepts_display_or_complete_original_without_dropping_parts() {
    let user = json!({"role":"user","content":[{"type":"text","text":"first\r\n"},{"type":"local_image","file_path":"图像.png"},{"type":"input_text","text":"第二段😀"},{"type":"output_text","text":"third\n"}],"attachments":[{"path":"图像.png","sha256":"original"}],"unknown":[7,"keep"]});
    let (_project, _app, host, id) = fixture(&user);
    for input in [
        json!("first\r\n\n第二段😀\nthird\n"),
        user["content"].clone(),
    ] {
        let resumed = host
            .resumed_user(&json!({"sessionId":id,"prompt":input,"message":input}))
            .unwrap();
        assert_eq!(resumed.prompt, "first\r\n\n第二段😀\nthird\n");
        assert_eq!(resumed.message, user);
    }
}

#[test]
fn resumed_legacy_media_only_has_empty_display_prompt_and_retains_complete_media() {
    for kind in [
        "local_image",
        "local_video",
        "image_url",
        "input_image",
        "input_audio",
    ] {
        let user = json!({"role":"user","content":[{"type":kind,"source":{"data":"fixture"}}]});
        let (_project, _app, host, id) = fixture(&user);
        let resumed = host.resumed_user(&json!({"sessionId":id})).unwrap();
        assert_eq!(resumed.prompt, "");
        assert_eq!(resumed.message, user);
    }
}

#[test]
fn resumed_unrecoverable_content_without_text_or_media_is_rejected() {
    for content in [
        Value::Null,
        json!(7),
        json!("  \n"),
        json!([]),
        json!([{"type":"unknown","text":"not a known text part"}]),
    ] {
        let user = json!({"role":"user","content":content});
        let (_project, _app, host, id) = fixture(&user);
        assert!(host.resumed_user(&json!({"sessionId":id})).is_err());
    }
}

#[test]
fn resumed_raw_aliases_and_attachment_cards_reject_every_modified_value() {
    let user = json!({"role":"user","raw_prompt":"原文\r\n","content":[{"type":"input_text","text":"expanded"},{"type":"local_image","file_path":"original.png"}],"attachment":{"revision":7},"attachments":[{"path":"original.png","sha256":"original"}]});
    let (_project, _app, host, id) = fixture(&user);
    for patch in [
        json!({"prompt":"原文\n"}),
        json!({"message":"expanded"}),
        json!({"prompt":user["content"]}),
        json!({"prompt":null}),
        json!({"attachment":{"revision":8}}),
        json!({"attachments":[{"path":"changed.png","sha256":"original"}]}),
        json!({"attachments":[]}),
        json!({"attachments":null}),
    ] {
        let mut request = json!({"sessionId":id});
        request
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(host.resumed_user(&request).is_err(), "{request}");
    }
    let snapshot = lock(&host.kernel)
        .unwrap()
        .session_store()
        .unwrap()
        .context_snapshot(&id)
        .unwrap();
    assert_eq!(snapshot.source.message_count, 1);
    assert_eq!(snapshot.active[0].message, user);
}

#[test]
fn resumed_fresh_and_aio_saved_prompt_flags_are_rejected() {
    let (_project, _app, host, id) = fixture(&json!({"role":"user","content":"original"}));
    for field in ["freshSession", "promptAlreadySaved"] {
        let mut request = json!({"sessionId":id});
        request[field] = json!(true);
        assert!(host.resumed_user(&request).is_err());
    }
}

#[test]
fn aio_saved_question_resume_reads_the_application_conversation() {
    for branch in [false, true] {
        let ordinary = json!({"role":"user","content":"Ordinary workspace history"});
        let (project, app, host, _) = fixture(&ordinary);
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        aio.enable(&json!({"settings":{}})).unwrap();
        let session = if branch {
            aio.sessions
                .create(
                    None,
                    Map::from_iter([
                        ("workspace_path".into(), json!(project.path())),
                        ("parent".into(), json!("aio-mainline")),
                        ("task_id".into(), json!("pending-task")),
                    ]),
                )
                .unwrap()
                .id
        } else {
            "aio-mainline".into()
        };
        let user = json!({"role":"user","content":"AiO original request\r\n😀"});
        aio.sessions
            .append(&session, "saved-aio-input", std::slice::from_ref(&user))
            .unwrap();
        let resumed = host
            .resumed_user(
                &json!({"projectRoot":project.path(),"assistantId":"aio","sessionId":session}),
            )
            .unwrap();
        assert_eq!(resumed.message, user);
        assert_eq!(resumed.prompt, "AiO original request\r\n😀");
        assert_eq!(resumed.source.session_id, session);
        assert!(
            host.resumed_user(&json!({"projectRoot":project.path(),"sessionId":session}))
                .is_err()
        );
    }
}
