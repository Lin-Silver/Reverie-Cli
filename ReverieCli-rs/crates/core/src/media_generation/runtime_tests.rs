use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

struct Fixture {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}

struct Response {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    delay: Duration,
}

fn response(value: Value) -> Response {
    Response {
        status: 200,
        content_type: "application/json",
        body: serde_json::to_vec(&value).unwrap(),
        delay: Duration::ZERO,
    }
}

impl Fixture {
    fn new(replies: Vec<Response>) -> Self {
        Self::with_base(|_| replies)
    }
    fn with_base(make_replies: impl FnOnce(&str) -> Vec<Response>) -> Self {
        let started = std::time::Instant::now();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let base = format!("http://{address}/v1");
        let replies = make_replies(&base);
        let evidence = std::env::var_os("REVERIE_MEDIA_TEST_EVIDENCE").map(|root| {
            std::path::PathBuf::from(root)
                .join(format!("fixture-{}", uuid::Uuid::new_v4().simple()))
        });
        if let Some(root) = &evidence {
            std::fs::create_dir_all(root).unwrap();
            std::fs::write(root.join("base-url.txt"), &base).unwrap();
            std::fs::write(root.join("fixture.json"),json!({"test":thread::current().name(),"started_unix_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis(),"accept_timeout_ms":4000}).to_string()).unwrap();
        }
        let requests = Arc::new(Mutex::new(Vec::new()));
        let observed = requests.clone();
        let worker = thread::spawn(move || {
            for (index, reply) in replies.into_iter().enumerate() {
                let deadline = std::time::Instant::now() + Duration::from_secs(4);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                && std::time::Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if let Some(root) = &evidence {
                                std::fs::write(root.join(format!("{index:02}.accept-ended.json")),json!({"elapsed_ms":started.elapsed().as_millis(),"reason":"original_accept_deadline"}).to_string()).unwrap();
                            }
                            return;
                        }
                        Err(error) => panic!("fixture accept: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                if let Some(root) = &evidence {
                    std::fs::write(
                        root.join(format!("{index:02}.accepted.json")),
                        json!({"elapsed_ms":started.elapsed().as_millis()}).to_string(),
                    )
                    .unwrap();
                }
                let timeout = Some(Duration::from_secs(3));
                stream.set_read_timeout(timeout).unwrap();
                // The client may reject Content-Length before draining the body.
                // A blocked fixture writer must not keep Drop's join alive.
                stream
                    .set_write_timeout(Some(Duration::from_millis(250)))
                    .unwrap();
                let mut data = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let read = stream.read(&mut buffer).unwrap();
                    if read == 0 {
                        break;
                    }
                    data.extend_from_slice(&buffer[..read]);
                    if let Some(end) = data.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&data[..end]);
                        let length = headers
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|value| value.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if data.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                if let Some(root) = &evidence {
                    std::fs::write(root.join(format!("{index:02}.request.http")), &data).unwrap();
                    std::fs::write(root.join(format!("{index:02}.response.body")), &reply.body)
                        .unwrap();
                }
                observed
                    .lock()
                    .unwrap()
                    .push(String::from_utf8(data).unwrap());
                thread::sleep(reply.delay);
                let head = format!(
                    "HTTP/1.1 {} fixture\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.status,
                    reply.content_type,
                    reply.body.len()
                );
                let write_deadline = std::time::Instant::now() + Duration::from_secs(2);
                if stream.write_all(head.as_bytes()).is_ok() {
                    for chunk in reply.body.chunks(64 * 1024) {
                        if std::time::Instant::now() >= write_deadline {
                            break;
                        }
                        if stream.write_all(chunk).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Self {
            base,
            requests,
            worker: Some(worker),
        }
    }
    fn observed(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(panic) = self.worker.take().unwrap().join()
            && !thread::panicking()
        {
            std::panic::resume_unwind(panic);
        }
    }
}

fn identity(root: &std::path::Path) -> MediaIdentity {
    MediaIdentity {
        project_root: root.to_owned(),
        execution_root: root.to_owned(),
        data_root: root.to_owned(),
        session_id: "session-1".to_owned(),
        run_id: "run-1".to_owned(),
        call_id: "call-1".to_owned(),
        assistant_id: None,
    }
}

fn config(base: &str) -> MediaConfig {
    MediaConfig {
        enabled: true,
        api_format: config::MediaApiFormat::Openai,
        base_url: base.to_owned(),
        api_key: "loopback-key".to_owned(),
        api_key_env: String::new(),
        default_model: "image-or-video-model".to_owned(),
    }
}

fn image_request() -> ImageRequest {
    serde_json::from_value(json!({"prompt":"one blue pixel"})).unwrap()
}
fn video_request() -> VideoRequest {
    serde_json::from_value(json!({"prompt":"one blue frame","seconds":4,"size":"1280x720","poll_interval_seconds":1,"max_poll_seconds":3})).unwrap()
}

#[tokio::test]
async fn agnes_video_uses_native_job_poll_url_and_downloads_without_cross_origin_credentials() {
    let root = tempfile::tempdir().unwrap();
    let mp4 = std::env::var_os("REVERIE_MEDIA_TEST_VIDEO")
        .map(|path| std::fs::read(path).unwrap())
        .unwrap_or_else(|| include_bytes!("fixture-blue.mp4").to_vec());
    let download = Fixture::new(vec![Response {
        status: 200,
        content_type: "video/mp4",
        body: mp4.clone(),
        delay: Duration::ZERO,
    }]);
    let completed = json!({"status":"completed","internal_status":"pending","url":format!("{}/clip.mp4?signature=synthetic",download.base)});
    let created = json!({"id":"task-not-video","task_id":"also-not-video","video_id":"native/video id","status":"queued"});
    let fixture = Fixture::new(vec![response(created.clone()), response(completed.clone())]);
    let mut cfg = config(&fixture.base);
    cfg.api_format = config::MediaApiFormat::Agnes;
    cfg.default_model = "agnes-video-2.5-flash".into();
    let request: VideoRequest = serde_json::from_value(json!({"prompt":"完整原文 中文😀","seconds":4,"size":"720P","poll_interval_seconds":1,"max_poll_seconds":3})).unwrap();
    let id = identity(root.path());
    let client = MediaClient::new().unwrap();
    let outcome = client
        .generate_video(&id, &cfg, &request, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(outcome.status, MediaStatus::Completed);
    assert_eq!(outcome.delivery, MediaDelivery::Accepted);
    assert_eq!(outcome.remote_id.as_deref(), Some("native/video id"));
    assert_eq!(outcome.create_response, Some(created));
    assert_eq!(outcome.raw_response, Some(completed));
    assert_eq!(outcome.poll_attempts, 1);
    assert_eq!(read_artifact(&id, &outcome.artifacts[0]).unwrap(), mp4);
    let calls = fixture.observed();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].starts_with("POST /v1/videos HTTP/1.1"));
    let body: Value = serde_json::from_str(calls[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"model":"agnes-video-2.5-flash","prompt":"完整原文 中文😀","mode":"text","seconds":"4","size":"720P"})
    );
    assert!(calls[1].starts_with(
        "GET /agnesapi?video_id=native%2Fvideo+id&model_name=agnes-video-2.5-flash HTTP/1.1"
    ));
    assert!(
        calls[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer loopback-key")
    );
    let downloads = download.observed();
    assert_eq!(downloads.len(), 1);
    assert!(downloads[0].starts_with("GET /v1/clip.mp4?signature=synthetic HTTP/1.1"));
    assert!(!downloads[0].to_ascii_lowercase().contains("authorization:"));
    assert!(
        client
            .generate_video(&id, &cfg, &request, CancellationToken::new())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn agnes_format_never_expands_image_generation_and_validates_video_before_reservation() {
    for image in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let mut cfg = config("http://127.0.0.1:1/v1");
        cfg.api_format = config::MediaApiFormat::Agnes;
        cfg.default_model = "agnes-video-2.5-flash".into();
        let id = identity(root.path());
        let client = MediaClient::new().unwrap();
        let result = if image {
            client
                .generate_image(&id, &cfg, &image_request(), CancellationToken::new())
                .await
        } else {
            let mut request = video_request();
            request.size = None;
            request.seconds = Some(3);
            client
                .generate_video(&id, &cfg, &request, CancellationToken::new())
                .await
        };
        assert!(result.is_err());
        assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
    }
}

#[tokio::test]
async fn agnes_accepted_job_cancellation_keeps_the_video_id_without_reposting() {
    let root = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(vec![response(
        json!({"video_id":"accepted-video","status":"queued"}),
    )]);
    let mut cfg = config(&fixture.base);
    cfg.api_format = MediaApiFormat::Agnes;
    let request: VideoRequest = serde_json::from_value(
        json!({"prompt":"cancel accepted job","seconds":4,"poll_interval_seconds":10}),
    )
    .unwrap();
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    let observed = fixture.requests.clone();
    let stop = tokio::spawn(async move {
        while observed.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        stopped.cancel();
    });
    let id = identity(root.path());
    let outcome = MediaClient::new()
        .unwrap()
        .generate_video(&id, &cfg, &request, cancel)
        .await
        .unwrap();
    stop.await.unwrap();
    assert_eq!(outcome.status, MediaStatus::Cancelled);
    assert_eq!(outcome.delivery, MediaDelivery::Accepted);
    assert_eq!(outcome.remote_id.as_deref(), Some("accepted-video"));
    assert!(outcome.artifacts.is_empty());
    assert_eq!(fixture.observed().len(), 1);
    let persisted = read_call(&id).unwrap().unwrap();
    assert_eq!(persisted.remote_id, outcome.remote_id);
    assert_eq!(persisted.delivery, outcome.delivery);
    assert!(
        MediaClient::new()
            .unwrap()
            .generate_video(&id, &cfg, &request, CancellationToken::new())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn agnes_never_substitutes_a_task_id_or_accepts_a_changed_video_identity() {
    for changed in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let replies = if changed {
            vec![
                response(json!({"video_id":"original","status":"queued"})),
                response(json!({"video_id":"changed","status":"failed"})),
            ]
        } else {
            vec![response(
                json!({"id":"task-only","task_id":"task-only","status":"queued"}),
            )]
        };
        let fixture = Fixture::new(replies);
        let mut cfg = config(&fixture.base);
        cfg.api_format = MediaApiFormat::Agnes;
        let request: VideoRequest = serde_json::from_value(json!({"prompt":"preserve native identity","seconds":4,"poll_interval_seconds":1,"max_poll_seconds":3})).unwrap();
        let outcome = MediaClient::new()
            .unwrap()
            .generate_video(
                &identity(root.path()),
                &cfg,
                &request,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(outcome.status, MediaStatus::Failed);
        assert_eq!(
            outcome.delivery,
            if changed {
                MediaDelivery::Accepted
            } else {
                MediaDelivery::Unknown
            }
        );
        assert_eq!(outcome.remote_id.as_deref(), changed.then_some("original"));
        assert_eq!(
            outcome.issue.unwrap().code,
            if changed {
                "video_status_identity_changed"
            } else {
                "video_id_missing_delivery_unknown"
            }
        );
        assert_eq!(fixture.observed().len(), if changed { 2 } else { 1 });
        assert!(outcome.artifacts.is_empty());
    }
}

#[tokio::test]
async fn image_roundtrip_persists_owner_receipt_and_refuses_same_call() {
    let root = tempfile::tempdir().unwrap();
    let raw = json!({"created":123,"data":[{"b64_json":PNG,"revised_prompt":"blue pixel"}],"gateway_note":{"keep":true}});
    let fixture = Fixture::new(vec![response(raw.clone())]);
    let id = identity(root.path());
    let client = MediaClient::new().unwrap();
    let result = client
        .generate_image(
            &id,
            &config(&fixture.base),
            &image_request(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Completed);
    assert_eq!(result.delivery, MediaDelivery::Accepted);
    assert_eq!(result.identity, id);
    assert_eq!(result.raw_response, Some(raw));
    assert_eq!(result.artifacts.len(), 1);
    let bytes = STANDARD.decode(PNG).unwrap();
    assert_eq!(read_artifact(&id, &result.artifacts[0]).unwrap(), bytes);
    assert_eq!(std::fs::read(&result.artifacts[0].path).unwrap(), bytes);
    let state = read_call(&id).unwrap().unwrap();
    assert_eq!(state.status, MediaStatus::Completed);
    assert!(state.raw_response.is_none());
    if let Some(verifier) = std::env::var_os("REVERIE_MEDIA_TEST_VERIFIER") {
        let input = root.path().join("verify-input.json");
        std::fs::write(
            &input,
            serde_json::to_vec(&json!({"identity":id,"artifact":result.artifacts[0]})).unwrap(),
        )
        .unwrap();
        let verified = std::process::Command::new(verifier)
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            verified.status.success(),
            "{}",
            String::from_utf8_lossy(&verified.stderr)
        );
        let observed: Value = serde_json::from_slice(&verified.stdout).unwrap();
        assert_eq!(observed["byte_length"], bytes.len());
        assert_eq!(observed["artifact"]["sha256"], result.artifacts[0].sha256);
        assert_eq!(observed["identity"], serde_json::to_value(&id).unwrap());
        std::fs::write(root.path().join("verify-output.json"), &verified.stdout).unwrap();
    }
    assert!(
        client
            .generate_image(
                &id,
                &config(&fixture.base),
                &image_request(),
                CancellationToken::new()
            )
            .await
            .is_err()
    );
    let requests = fixture.observed();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("POST /v1/images/generations HTTP/1.1"));
    assert!(
        requests[0]
            .to_lowercase()
            .contains("authorization: bearer loopback-key")
    );
    let payload: Value =
        serde_json::from_str(requests[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(payload["prompt"], "one blue pixel");
    assert_eq!(payload["model"], "image-or-video-model");
    assert!(payload.get("source").is_none());
    if let Some(evidence) = std::env::var_os("REVERIE_MEDIA_TEST_EVIDENCE") {
        std::fs::write(
            std::path::PathBuf::from(evidence).join("retained-image-outcome.json"),
            serde_json::to_vec_pretty(&result).unwrap(),
        )
        .unwrap();
        let _ = root.keep();
    }
}

#[tokio::test]
async fn validation_and_initial_cancellation_have_no_filesystem_or_network_side_effects() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let client = MediaClient::new().unwrap();
    let mut bad = image_request();
    bad.n = 0;
    assert!(
        client
            .generate_image(
                &id,
                &config("http://127.0.0.1:9/v1"),
                &bad,
                CancellationToken::new()
            )
            .await
            .is_err()
    );
    bad = image_request();
    bad.output_path = "../outside".into();
    assert!(
        client
            .generate_image(
                &id,
                &config("http://127.0.0.1:9/v1"),
                &bad,
                CancellationToken::new()
            )
            .await
            .is_err()
    );
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = client
        .generate_image(
            &id,
            &config("http://127.0.0.1:9/v1"),
            &image_request(),
            cancel,
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Cancelled);
    assert_eq!(result.delivery, MediaDelivery::NotSent);
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    assert!(
        serde_json::from_value::<ImageRequest>(json!({"prompt":"x","source":"local"})).is_err()
    );
}

#[tokio::test]
async fn cancellation_after_post_is_unknown_delivery_and_never_retried() {
    let started = std::time::Instant::now();
    let root = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(vec![Response {
        delay: Duration::from_millis(300),
        ..response(json!({"data":[{"b64_json":PNG}]}))
    }]);
    let id = identity(root.path());
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let requests = fixture.requests.clone();
    tokio::spawn(async move {
        while requests.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        token.cancel();
    });
    let client = MediaClient::new().unwrap();
    eprintln!(
        "media cancellation fixture: client ready at {}ms",
        started.elapsed().as_millis()
    );
    let result = client
        .generate_image(&id, &config(&fixture.base), &image_request(), cancel)
        .await
        .unwrap();
    eprintln!(
        "media cancellation fixture: outcome at {}ms: {}",
        started.elapsed().as_millis(),
        serde_json::to_string(&result).unwrap()
    );
    assert_eq!(result.status, MediaStatus::Cancelled);
    assert_eq!(result.delivery, MediaDelivery::Unknown);
    assert_eq!(fixture.observed().len(), 1);
    assert!(
        client
            .generate_image(
                &id,
                &config(&fixture.base),
                &image_request(),
                CancellationToken::new()
            )
            .await
            .is_err()
    );
    assert_eq!(
        read_call(&id).unwrap().unwrap().delivery,
        MediaDelivery::Unknown
    );
}

#[tokio::test]
async fn generic_video_polls_known_id_and_downloads_only_content_route() {
    let root = tempfile::tempdir().unwrap();
    let mp4 = if let Some(path) = std::env::var_os("REVERIE_MEDIA_TEST_VIDEO") {
        std::fs::read(path).unwrap()
    } else {
        include_bytes!("fixture-blue.mp4").to_vec()
    };
    let create =
        json!({"id":"video_test","status":"queued","progress":0,"extra":"preserve-create"});
    let completed =
        json!({"id":"video_test","status":"completed","progress":100,"extra":"preserve-completed"});
    let fixture = Fixture::new(vec![
        response(create.clone()),
        response(completed.clone()),
        Response {
            status: 200,
            content_type: "video/mp4",
            body: mp4.clone(),
            delay: Duration::ZERO,
        },
    ]);
    let id = identity(root.path());
    let client = MediaClient::new().unwrap();
    let result = client
        .generate_video(
            &id,
            &config(&fixture.base),
            &video_request(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Completed);
    assert_eq!(result.remote_id.as_deref(), Some("video_test"));
    assert_eq!(result.delivery, MediaDelivery::Accepted);
    assert_eq!(result.create_response, Some(create));
    assert_eq!(result.raw_response, Some(completed));
    assert_eq!(read_artifact(&id, &result.artifacts[0]).unwrap(), mp4);
    let requests = fixture.observed();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("POST /v1/videos HTTP/1.1"));
    assert!(requests[1].starts_with("GET /v1/videos/video_test HTTP/1.1"));
    assert!(requests[2].starts_with("GET /v1/videos/video_test/content HTTP/1.1"));
    assert!(!requests.join("\n").contains("agnesapi"));
    let payload: Value =
        serde_json::from_str(requests[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(payload["seconds"], "4");
    if let Some(verifier) = std::env::var_os("REVERIE_MEDIA_TEST_VERIFIER") {
        let input = root.path().join("verify-input.json");
        std::fs::write(
            &input,
            serde_json::to_vec(&json!({"identity":id,"artifact":result.artifacts[0]})).unwrap(),
        )
        .unwrap();
        let verified = std::process::Command::new(verifier)
            .arg(&input)
            .output()
            .unwrap();
        assert!(
            verified.status.success(),
            "{}",
            String::from_utf8_lossy(&verified.stderr)
        );
        let observed: Value = serde_json::from_slice(&verified.stdout).unwrap();
        assert_eq!(observed["byte_length"], mp4.len());
        std::fs::write(root.path().join("verify-output.json"), &verified.stdout).unwrap();
    }
    if let Some(evidence) = std::env::var_os("REVERIE_MEDIA_TEST_EVIDENCE") {
        std::fs::write(
            std::path::PathBuf::from(evidence).join("retained-video-outcome.json"),
            serde_json::to_vec_pretty(&result).unwrap(),
        )
        .unwrap();
        let _ = root.keep();
    }
}

#[tokio::test]
async fn timeout_after_post_records_unknown_delivery_without_retry() {
    let root = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(vec![Response {
        delay: Duration::from_millis(1300),
        ..response(json!({"data":[{"b64_json":PNG}]}))
    }]);
    let id = identity(root.path());
    let client = MediaClient::new().unwrap();
    let mut request = image_request();
    request.timeout_seconds = 1;
    let result = client
        .generate_image(
            &id,
            &config(&fixture.base),
            &request,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::TimedOut);
    assert_eq!(result.delivery, MediaDelivery::Unknown);
    assert_eq!(fixture.observed().len(), 1);
    assert!(result.artifacts.is_empty());
    assert!(
        client
            .generate_image(
                &id,
                &config(&fixture.base),
                &request,
                CancellationToken::new()
            )
            .await
            .is_err()
    );
}

#[tokio::test]
async fn known_video_poll_timeout_preserves_remote_job_without_resubmission() {
    let root = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(vec![
        response(json!({"id":"video_still_running","status":"queued"})),
        Response {
            delay: Duration::from_millis(1300),
            ..response(json!({"id":"video_still_running","status":"in_progress"}))
        },
    ]);
    let id = identity(root.path());
    let client = MediaClient::new().unwrap();
    let mut request = video_request();
    request.max_poll_seconds = 2;
    let result = client
        .generate_video(
            &id,
            &config(&fixture.base),
            &request,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::TimedOut);
    assert_eq!(result.delivery, MediaDelivery::Accepted);
    assert_eq!(result.remote_id.as_deref(), Some("video_still_running"));
    assert_eq!(fixture.observed().len(), 2);
    assert!(
        client
            .generate_video(
                &id,
                &config(&fixture.base),
                &request,
                CancellationToken::new()
            )
            .await
            .is_err()
    );
    let state = read_call(&id).unwrap().unwrap();
    assert_eq!(state.remote_id, result.remote_id);
}

#[tokio::test]
async fn cancel_known_video_retains_job_identity_and_makes_no_remote_cancel_claim() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let fixture = Fixture::new(vec![
        response(json!({"id":"video_remote","status":"in_progress"})),
        Response {
            delay: Duration::from_millis(300),
            ..response(json!({"id":"video_remote","status":"completed"}))
        },
    ]);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let requests = fixture.requests.clone();
    tokio::spawn(async move {
        while requests.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        token.cancel();
    });
    let result = MediaClient::new()
        .unwrap()
        .generate_video(&id, &config(&fixture.base), &video_request(), cancel)
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Cancelled);
    assert_eq!(result.delivery, MediaDelivery::Accepted);
    assert_eq!(result.remote_id.as_deref(), Some("video_remote"));
    assert_eq!(fixture.observed().len(), 2);
    assert_eq!(
        result.issue.unwrap().code,
        "local_cancel_remote_may_continue"
    );
}

#[tokio::test]
async fn generation_http_failure_is_not_retried_and_does_not_leak_credentials() {
    for (status, delivery) in [
        (400, MediaDelivery::Rejected),
        (500, MediaDelivery::Unknown),
        (302, MediaDelivery::Unknown),
    ] {
        let root = tempfile::tempdir().unwrap();
        let id = identity(root.path());
        let fixture = Fixture::new(vec![Response {
            status,
            ..response(
                json!({"error":{"message":"bearer loopback-key https://user:secret@example.invalid?api_key=private"}}),
            )
        }]);
        let result = MediaClient::new()
            .unwrap()
            .generate_image(
                &id,
                &config(&fixture.base),
                &image_request(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(result.status, MediaStatus::Failed);
        assert_eq!(result.delivery, delivery);
        assert_eq!(fixture.observed().len(), 1);
        assert_eq!(result.issue.as_ref().unwrap().http_status, Some(status));
        let state = read_call(&id).unwrap().unwrap();
        let state = serde_json::to_string(&state).unwrap();
        assert!(!state.contains("loopback-key"));
        assert!(!state.contains("private"));
        assert!(!state.contains("user:secret"));
        assert!(result.raw_response.is_some());
    }
}

#[tokio::test]
async fn malformed_json_and_base64_are_bounded_and_recorded_without_retries() {
    for (reply, delivery) in [
        (
            Response {
                body: b"{broken".to_vec(),
                ..response(json!({}))
            },
            MediaDelivery::Unknown,
        ),
        (
            response(json!({"data":[{"b64_json":"!!!!"}]})),
            MediaDelivery::Accepted,
        ),
        (
            response(json!({"data":[{"b64_json":STANDARD.encode(b"not an image") }]})),
            MediaDelivery::Accepted,
        ),
        (response(json!({"data":[]})), MediaDelivery::Accepted),
    ] {
        let root = tempfile::tempdir().unwrap();
        let id = identity(root.path());
        let fixture = Fixture::new(vec![reply]);
        let result = MediaClient::new()
            .unwrap()
            .generate_image(
                &id,
                &config(&fixture.base),
                &image_request(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(result.status, MediaStatus::Failed);
        assert_eq!(result.delivery, delivery);
        assert_eq!(fixture.observed().len(), 1);
        assert!(result.artifacts.is_empty());
    }
}

#[tokio::test]
async fn image_url_download_never_forwards_key_to_another_origin() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let downloader = Fixture::new(vec![Response {
        status: 200,
        content_type: "image/png",
        body: STANDARD.decode(PNG).unwrap(),
        delay: Duration::ZERO,
    }]);
    let create = Fixture::new(vec![response(
        json!({"data":[{"url":format!("{}/asset.png?signature=temporary",downloader.base)}]}),
    )]);
    let result = MediaClient::new()
        .unwrap()
        .generate_image(
            &id,
            &config(&create.base),
            &image_request(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Completed);
    assert!(
        !downloader.observed()[0]
            .to_ascii_lowercase()
            .contains("authorization:")
    );
    assert!(
        result.raw_response.unwrap()["data"][0]["url"]
            .as_str()
            .unwrap()
            .contains("signature=temporary")
    );
    let state = serde_json::to_string(&read_call(&id).unwrap().unwrap()).unwrap();
    assert!(!state.contains("signature=temporary"));
}

#[tokio::test]
async fn image_url_same_origin_uses_key() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let fixture = Fixture::with_base(|base| {
        vec![
            response(json!({"data":[{"url":format!("{base}/assets/image.png")}]})),
            Response {
                status: 200,
                content_type: "image/png",
                body: STANDARD.decode(PNG).unwrap(),
                delay: Duration::ZERO,
            },
        ]
    });
    let result = MediaClient::new()
        .unwrap()
        .generate_image(
            &id,
            &config(&fixture.base),
            &image_request(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Completed);
    let requests = fixture.observed();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].starts_with("GET /v1/assets/image.png HTTP/1.1"));
    assert!(
        requests[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer loopback-key")
    );
}

#[tokio::test]
async fn image_response_count_over_request_is_rejected_before_writing_files() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let raw = json!({"data":[{"b64_json":PNG},{"b64_json":PNG}]});
    let fixture = Fixture::new(vec![response(raw)]);
    let result = MediaClient::new()
        .unwrap()
        .generate_image(
            &id,
            &config(&fixture.base),
            &image_request(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Failed);
    assert!(result.artifacts.is_empty());
    assert_eq!(fixture.observed().len(), 1);
}

#[tokio::test]
async fn video_failure_unknown_status_and_id_changes_preserve_raw_evidence() {
    for (replies, expected_code, remote_id) in [
        (
            vec![response(
                json!({"id":"video_bad","status":"failed","error":{"code":"fixture_failure"}}),
            )],
            "video_generation_failed",
            Some("video_bad"),
        ),
        (
            vec![response(json!({"id":"video_bad","status":"custom_done"}))],
            "video_status_unsupported",
            Some("video_bad"),
        ),
        (
            vec![response(json!({"status":"queued"}))],
            "video_id_missing_delivery_unknown",
            None,
        ),
        (
            vec![
                response(json!({"id":"video_original","status":"queued"})),
                response(json!({"id":"video_changed","status":"completed"})),
            ],
            "video_status_identity_changed",
            Some("video_original"),
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let id = identity(root.path());
        let fixture = Fixture::new(replies);
        let result = MediaClient::new()
            .unwrap()
            .generate_video(
                &id,
                &config(&fixture.base),
                &video_request(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(result.status, MediaStatus::Failed);
        assert_eq!(result.issue.unwrap().code, expected_code);
        assert_eq!(result.remote_id.as_deref(), remote_id);
        assert!(result.raw_response.is_some());
        assert!(result.artifacts.is_empty());
        assert_eq!(
            fixture
                .observed()
                .iter()
                .filter(|request| request.starts_with("POST "))
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn output_receipt_rejects_foreign_owner_and_tampered_media() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let fixture = Fixture::new(vec![response(json!({"data":[{"b64_json":PNG}]}))]);
    let result = MediaClient::new()
        .unwrap()
        .generate_image(
            &id,
            &config(&fixture.base),
            &image_request(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let artifact = &result.artifacts[0];
    let mut foreign = id.clone();
    foreign.session_id = "another-session".into();
    assert!(read_artifact(&foreign, artifact).is_err());
    assert!(read_call(&foreign).unwrap().is_none());
    let mut bytes = std::fs::read(&artifact.path).unwrap();
    bytes[20] ^= 1;
    std::fs::write(&artifact.path, &bytes).unwrap();
    assert!(read_artifact(&id, artifact).is_err());
}

#[tokio::test]
async fn interrupted_reserved_call_requires_reconciliation_before_new_post() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let outcome = MediaOutcome::new(id.clone(), MediaKind::Video);
    store::CallStore::reserve(&outcome).unwrap();
    let state = read_call(&id).unwrap().unwrap();
    assert_eq!(state.status, MediaStatus::Interrupted);
    assert_eq!(state.delivery, MediaDelivery::Unknown);
    assert!(
        MediaClient::new()
            .unwrap()
            .generate_video(
                &id,
                &config("http://127.0.0.1:9/v1"),
                &video_request(),
                CancellationToken::new()
            )
            .await
            .is_err()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn directory_junction_is_rejected_before_call_reservation_or_network() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let link = root.path().join("escape");
    let created = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(outside.path())
        .output()
        .unwrap();
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let mut request = image_request();
    request.output_path = "escape/subdir".into();
    let result = MediaClient::new()
        .unwrap()
        .generate_image(
            &id,
            &config("http://127.0.0.1:9/v1"),
            &request,
            CancellationToken::new(),
        )
        .await;
    assert!(result.is_err());
    assert!(!root.path().join("media-generation").exists());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    std::fs::remove_dir(link).unwrap();
}

#[tokio::test]
async fn reserved_call_state_never_contains_raw_gateway_response_or_prompt() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let mut outcome = MediaOutcome::new(id.clone(), MediaKind::Image);
    let call = store::CallStore::reserve(&outcome).unwrap();
    outcome.create_response = Some(json!({"api_key":"gateway-echo","prompt":"sensitive-prompt"}));
    outcome.raw_response = outcome.create_response.clone();
    call.save(&outcome).unwrap();
    let state = read_call(&id).unwrap().unwrap();
    let encoded = serde_json::to_string(&state).unwrap();
    assert!(!encoded.contains("gateway-echo"));
    assert!(!encoded.contains("sensitive-prompt"));
    assert_eq!(state.status, MediaStatus::Interrupted);
}

#[tokio::test]
async fn concurrent_duplicate_call_reserves_exactly_one_generation() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let fixture = Fixture::new(vec![Response {
        delay: Duration::from_millis(100),
        ..response(json!({"data":[{"b64_json":PNG}]}))
    }]);
    let client = MediaClient::new().unwrap();
    let configuration = config(&fixture.base);
    let request = image_request();
    let (left, right) = tokio::join!(
        client.generate_image(&id, &configuration, &request, CancellationToken::new()),
        client.generate_image(&id, &configuration, &request, CancellationToken::new())
    );
    assert_ne!(left.is_ok(), right.is_ok());
    let success = left.or(right).unwrap();
    assert_eq!(success.status, MediaStatus::Completed);
    assert_eq!(fixture.observed().len(), 1);
}

#[tokio::test]
async fn multiple_images_preserve_completed_artifacts_if_later_data_is_invalid() {
    let root = tempfile::tempdir().unwrap();
    let id = identity(root.path());
    let raw = json!({"data":[{"b64_json":PNG},{"b64_json":"invalid!"}]});
    let fixture = Fixture::new(vec![response(raw.clone())]);
    let mut request = image_request();
    request.n = 2;
    let result = MediaClient::new()
        .unwrap()
        .generate_image(
            &id,
            &config(&fixture.base),
            &request,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, MediaStatus::Failed);
    assert_eq!(result.delivery, MediaDelivery::Accepted);
    assert_eq!(result.artifacts.len(), 1);
    assert_eq!(
        read_artifact(&id, &result.artifacts[0]).unwrap(),
        STANDARD.decode(PNG).unwrap()
    );
    assert_eq!(result.raw_response, Some(raw));
    assert_eq!(read_call(&id).unwrap().unwrap().artifacts, result.artifacts);
}

#[test]
fn fixture_finishes_even_when_the_peer_never_drains_an_oversized_reply() {
    let fixture = Fixture::new(vec![Response {
        body: vec![b' '; 32 * 1024 * 1024 + 1],
        ..response(json!({}))
    }]);
    let address = fixture
        .base
        .strip_prefix("http://")
        .unwrap()
        .trim_end_matches("/v1");
    let mut peer = std::net::TcpStream::connect(address).unwrap();
    peer.write_all(b"GET /v1/test HTTP/1.1\r\nHost: fixture\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    let (done, finished) = std::sync::mpsc::channel();
    let cleanup = thread::spawn(move || {
        drop(fixture);
        done.send(()).unwrap();
    });
    let result = finished.recv_timeout(Duration::from_secs(8));
    // Close even on failure, so the red test can collect its own worker.
    drop(peer);
    cleanup.join().unwrap();
    assert!(
        result.is_ok(),
        "fixture blocked while writing to a peer that never reads"
    );
}

#[tokio::test]
async fn oversized_http_response_and_encoded_image_are_rejected_before_writing_artifacts() {
    for reply in [
        Response {
            body: vec![b' '; 32 * 1024 * 1024 + 1],
            ..response(json!({}))
        },
        response(json!({"data":[{"b64_json":"A".repeat(store::IMAGE_LIMIT.div_ceil(3)*4+4)}]})),
    ] {
        let root = tempfile::tempdir().unwrap();
        let id = identity(root.path());
        let fixture = Fixture::new(vec![reply]);
        let result = MediaClient::new()
            .unwrap()
            .generate_image(
                &id,
                &config(&fixture.base),
                &image_request(),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(result.status, MediaStatus::Failed);
        assert!(result.artifacts.is_empty());
        assert!(!root.path().join("generated-media").exists());
        assert_eq!(fixture.observed().len(), 1);
    }
}

#[path = "verified_read_tests.rs"]
mod verified_read_tests;
