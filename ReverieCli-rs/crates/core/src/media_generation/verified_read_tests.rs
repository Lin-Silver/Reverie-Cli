use super::*;
use crate::{Kernel, Result};
use std::fs;

#[test]
fn restored_media_requires_the_completed_call_event_and_original_bytes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("project");
    let execution = root.path().join("execution");
    let app = root.path().join("app");
    fs::create_dir_all(&project)?;
    fs::create_dir_all(&execution)?;
    let mut producer = Kernel::with_app_root(project.clone(), app.clone())?;
    let session = producer
        .session_store()?
        .create(None, Default::default())?
        .id;
    let run = "run_2";
    let call = "tool_1";
    let identity = MediaIdentity {
        project_root: producer.project_root.clone(),
        execution_root: crate::config::canonical_project(&execution)?,
        data_root: producer.project_data_dir.clone(),
        session_id: session.clone(),
        run_id: run.into(),
        call_id: call.into(),
        assistant_id: None,
    };
    let bytes = STANDARD.decode(PNG)?;
    let mut outcome = MediaOutcome::new(identity.clone(), MediaKind::Image);
    let receipt = store::CallStore::reserve(&outcome)?;
    let artifact = store::persist(&identity, MediaKind::Image, "generated-media", 1, &bytes)?;
    outcome.artifacts.push(artifact.clone());
    outcome.delivery = MediaDelivery::Accepted;
    outcome.status = MediaStatus::Completed;
    receipt.save(&outcome)?;
    let completed = record(&mut producer, &outcome)?;
    let event = "run_2:tool:0:9";
    drop(producer);

    let mut reader = Kernel::with_app_root(project, app.clone())?;
    let path = &artifact.relative_path;
    let read = |k: &mut Kernel| k.read_generated_media(&session, run, call, path);
    let selected = |k: &mut Kernel| k.read_selected_media(&session, path);
    assert!(read(&mut reader).is_err());
    assert!(selected(&mut reader).is_err());
    assert!(reader.sessions.is_none());
    reader.session_store()?.page(&session, None, 60)?;
    assert_eq!(read(&mut reader)?, (artifact.clone(), bytes.clone()));
    assert_eq!(selected(&mut reader)?, (artifact.clone(), bytes.clone()));
    assert!(reader.read_selected_media("other", path).is_err());
    let resolve = |k: &mut Kernel, root: &std::path::Path, assistant: Value| {
        serde_json::to_value(k.dispatch(reverie_protocol::Request {
            id: json!("media"),
            action: "resolveGeneratedMedia".into(),
            payload: json!({"projectRoot":root,"sessionId":session,"assistantId":assistant,"file":path}),
        })).unwrap()
    };
    let current = reader.project_root.clone();
    assert_eq!(
        resolve(&mut reader, &current, json!("aio"))["type"],
        "error"
    );
    assert_eq!(
        resolve(&mut reader, &execution, Value::Null)["type"],
        "error"
    );
    let reply = resolve(&mut reader, &current, Value::Null);
    assert_eq!(reply["type"], "generated.media", "{reply}");
    assert_eq!(reply["bytes"], PNG);
    assert_eq!(reply["artifact"], json!(artifact));
    assert!(
        reader
            .read_selected_media(&session, "elsewhere.png")
            .is_err()
    );
    let later = vec![json!({"role":"user","content":"later"}); 61];
    reader.session_store()?.append(&session, "later", &later)?;
    let page = reader.session_store()?.page(&session, None, 60)?;
    assert!(page.before.is_some());
    assert!(page.messages.iter().all(|m| m["role"] == "user"));
    assert_eq!(selected(&mut reader)?, (artifact.clone(), bytes.clone()));
    let different = reader.session_store()?.create(None, Default::default())?.id;
    reader.session_store()?.page(&session, None, 60)?;
    assert!(selected(&mut reader).is_err());
    assert!(read(&mut reader).is_err());
    assert_eq!(reader.session_store()?.selected()?, Some(different.clone()));
    reader.session_store()?.select(&session)?;
    reader.view_session = Some(different);
    assert!(read(&mut reader).is_err());
    assert!(selected(&mut reader).is_err());
    reader.view_session = Some(session.clone());
    assert_eq!(selected(&mut reader)?, (artifact.clone(), bytes.clone()));
    assert!(
        reader
            .read_generated_media("other", run, call, path)
            .is_err()
    );
    assert!(
        reader
            .read_generated_media(&session, run, "wrong", path)
            .is_err()
    );
    assert!(
        reader
            .read_generated_media(&session, "runX2", call, path)
            .is_err()
    );
    assert!(
        reader
            .read_generated_media(&session, run, call, "elsewhere.png")
            .is_err()
    );
    let other = root.path().join("different");
    fs::create_dir_all(&other)?;
    let mut foreign = Kernel::with_app_root(other, app)?;
    let copy = foreign.project_root.join(path);
    fs::create_dir_all(copy.parent().unwrap())?;
    fs::copy(&artifact.path, &copy)?;
    fs::copy(
        artifact.path.with_extension("png.receipt.json"),
        copy.with_extension("png.receipt.json"),
    )?;
    foreign.session_store()?;
    assert!(read(&mut foreign).is_err());
    assert!(selected(&mut foreign).is_err());
    outcome.status = MediaStatus::Failed;
    receipt.save(&outcome)?;
    assert!(read(&mut reader).is_err());
    outcome.status = MediaStatus::Cancelled;
    receipt.save(&outcome)?;
    assert!(selected(&mut reader).is_err());
    outcome.status = MediaStatus::Completed;
    receipt.save(&outcome)?;
    let sidecar = artifact.path.with_extension("png.receipt.json");
    let held = sidecar.with_extension("kept");
    fs::rename(&sidecar, &held)?;
    assert!(read(&mut reader).is_err());
    assert!(selected(&mut reader).is_err());
    fs::rename(&held, &sidecar)?;
    let saved = artifact.path.with_extension("kept");
    fs::rename(&artifact.path, &saved)?;
    assert!(read(&mut reader).is_err());
    assert!(selected(&mut reader).is_err());
    fs::write(&artifact.path, vec![0; bytes.len()])?;
    assert!(read(&mut reader).is_err());
    assert!(selected(&mut reader).is_err());
    fs::write(&artifact.path, &bytes)?;
    assert_eq!(read(&mut reader)?.1, bytes);
    assert_eq!(selected(&mut reader)?.1, bytes);
    assert_eq!(
        reader.session_store()?.db.execute(
            "UPDATE conversation_events SET digest='pending' WHERE id=?",
            [event]
        )?,
        1
    );
    assert!(read(&mut reader).is_err());
    assert!(selected(&mut reader).is_err());
    reader
        .session_store()?
        .append(&session, "duplicate", &[completed])?;
    assert_eq!(
        selected(&mut reader).unwrap_err().to_string(),
        "Ambiguous generated link in the selected session."
    );
    Ok(())
}

fn record(producer: &mut Kernel, outcome: &MediaOutcome) -> Result<Value> {
    let identity = &outcome.identity;
    let session = identity.session_id.as_str();
    let run = identity.run_id.as_str();
    let call = identity.call_id.as_str();
    let mut media = json!(outcome);
    for key in ["create_response", "raw_response"] {
        media.as_object_mut().unwrap().remove(key);
    }
    let (name, kind, arguments) = match outcome.kind {
        MediaKind::Image => ("text_to_image", "image", json!({"prompt":"draw"})),
        MediaKind::Video => ("text_to_video", "video", json!(video_request())),
    };
    let result = json!({"success":true,"status":"success","error":null,"output":format!("Generated 1 {kind} artifact(s)."),"data":{"delivery":"accepted","media":media}});
    let request = json!({"sessionId":session,"projectRoot":identity.project_root,"executionRoot":identity.execution_root});
    let sessions = producer.session_store()?;
    sessions.begin_run(
        session,
        run,
        &json!({}),
        1,
        &request,
        &json!({"role":"user","content":"draw"}),
    )?;
    sessions.append(session,"run_2:assistant:0",&[json!({"role":"assistant","content":"","tool_calls":[{"id":call,"type":"function","function":{"name":name,"arguments":arguments.to_string()}}]})])?;
    let tool = |body: Value| json!({"role":"tool","tool_call_id":call,"name":name,"content":body.to_string()});
    let event = "run_2:tool:0:9";
    let pending = tool(json!({"status":"pending_approval"}));
    let delivering = tool(json!({"status":"approval_delivering","data":{"delivery":"unknown"}}));
    sessions.append(session, event, std::slice::from_ref(&pending))?;
    sessions.resolve_pending_tool(session, event, &pending, &delivering)?;
    let completed = tool(result);
    sessions.resolve_pending_tool(session, event, &delivering, &completed)?;
    sessions.finish_run(
        session,
        run,
        "completed",
        &json!({"session_id":session,"run_id":run,"state":"completed","success":true}),
    )?;

    Ok(completed)
}

#[tokio::test]
async fn cold_image_read_does_not_regenerate() -> Result<()> {
    cold_read(false).await
}

#[tokio::test]
async fn cold_video_read_does_not_regenerate() -> Result<()> {
    cold_read(true).await
}

async fn generate(video: bool, owner: &MediaIdentity, base: &str) -> Result<MediaOutcome> {
    let client = MediaClient::new()?;
    let cfg = config(base);
    let token = CancellationToken::new();
    if video {
        Ok(client
            .generate_video(owner, &cfg, &video_request(), token)
            .await?)
    } else {
        Ok(client
            .generate_image(
                owner,
                &cfg,
                &serde_json::from_value(json!({"prompt":"draw"}))?,
                token,
            )
            .await?)
    }
}

async fn cold_read(video: bool) -> Result<()> {
    const CHILD: &str = "REVERIE_MEDIA_COLD_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = PathBuf::from(dir);
        let mut producer = Kernel::with_app_root(dir.join("project"), dir.join("app"))?;
        let session = producer
            .session_store()?
            .create(None, Default::default())?
            .id;
        let owner = MediaIdentity {
            project_root: producer.project_root.clone(),
            execution_root: producer.project_root.clone(),
            data_root: producer.project_data_dir.clone(),
            session_id: session,
            run_id: "run_2".into(),
            call_id: "tool_1".into(),
            assistant_id: None,
        };
        let port = std::env::var("REVERIE_MEDIA_COLD_PORT")?.parse::<u16>()?;
        let result = generate(video, &owner, &format!("http://127.0.0.1:{port}/v1")).await?;
        assert_eq!(result.status, MediaStatus::Completed);
        record(&mut producer, &result)?;
        fs::write(dir.join("owner.json"), serde_json::to_vec(&owner)?)?;
        println!("producer pid={}", std::process::id());
        return Ok(());
    }
    let root = tempfile::tempdir()?;
    let dir = root.path();
    fs::create_dir(dir.join("project"))?;
    let reply = || response(json!({"data":[{"b64_json":PNG}]}));
    let original = if video {
        include_bytes!("fixture-blue.mp4").to_vec()
    } else {
        STANDARD.decode(PNG)?
    };
    let mut replies = if video {
        vec![
            response(json!({"id":"video_test","status":"queued"})),
            response(json!({"id":"video_test","status":"completed"})),
            Response {
                status: 200,
                content_type: "video/mp4",
                body: original.clone(),
                delay: Duration::ZERO,
            },
        ]
    } else {
        vec![reply()]
    };
    let expected = replies.len();
    replies.push(reply()); // Keep listening for a duplicate POST after the producer exits.
    let fixture = Fixture::new(replies);
    let port = fixture
        .base
        .trim_end_matches("/v1")
        .rsplit(':')
        .next()
        .unwrap();
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", thread::current().name().unwrap(), "--nocapture"])
        .env(CHILD, dir)
        .env("REVERIE_MEDIA_COLD_PORT", port)
        .status()?;
    assert!(status.success());
    let owner: MediaIdentity = serde_json::from_slice(&fs::read(dir.join("owner.json"))?)?;
    let artifact = read_call(&owner)?.unwrap().artifacts.remove(0);
    let mut reader = Kernel::with_app_root(dir.join("project"), dir.join("app"))?;
    let session = &owner.session_id;
    reader.session_store()?.page(session, None, 60)?;
    for _ in 0..2 {
        assert_eq!(
            reader.read_selected_media(session, &artifact.relative_path)?,
            (artifact.clone(), original.clone())
        );
    }
    let other = reader.session_store()?.create(None, Default::default())?.id;
    for id in [session, &other] {
        assert!(
            reader
                .read_selected_media(id, &artifact.relative_path)
                .is_err()
        );
    }
    reader.session_store()?.select(session)?;
    assert_eq!(
        reader
            .read_selected_media(session, &artifact.relative_path)?
            .1,
        original.clone()
    );
    let duplicate = generate(video, &owner, &fixture.base).await;
    assert!(duplicate.is_err());
    let requests = fixture.observed();
    let routes: Vec<_> = requests.iter().map(|r| r.lines().next().unwrap()).collect();
    println!("reader pid={} requests={routes:?}", std::process::id());
    assert_eq!(routes.len(), expected);
    assert_eq!(routes.iter().filter(|r| r.starts_with("POST ")).count(), 1);
    Ok(())
}
