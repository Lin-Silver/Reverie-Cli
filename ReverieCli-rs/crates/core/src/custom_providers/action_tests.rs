use crate::{Kernel, host::KernelHost};
use serde_json::{Value, json};
use std::{fs, sync::Arc};

fn fixture() -> (tempfile::TempDir, KernelHost) {
    let root = super::test_directory("custom-action-");
    let app = root.path().join("app");
    let project = root.path().join("project");
    fs::create_dir_all(app.join(".reverie")).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(
        app.join(".reverie/config.json"),
        serde_json::to_vec(&json!({
            "active_model_source":"standard", "models":[],
            "custom_providers":{"active_provider_id":"relay-a","providers":[{
                "id":"relay-a","name":"Relay A","base_url":"http://127.0.0.1:9/v1",
                "api_key":"fixture-do-not-disclose","format":"openai-chat","enabled":false,
                "models":[{"id":"Model-A","context_length":128000,"tool_calling":true}]
            }]}
        }))
        .unwrap(),
    )
    .unwrap();
    let host = KernelHost::new(Kernel::with_app_root(project, app).unwrap());
    (root, host)
}

async fn request(host: &KernelHost, action: &str, payload: Value) -> Value {
    serde_json::to_value(
        host.dispatch(
            serde_json::from_value(json!({
                "id":"custom-string-id","action":action,"payload":payload
            }))
            .unwrap(),
            Arc::new(|_| {}),
        )
        .await,
    )
    .unwrap()
}

#[tokio::test]
async fn custom_provider_actions_select_enables_exact_model_and_saves_context_once() {
    let (root, host) = fixture();
    let before = fs::read(root.path().join("app/.reverie/config.json")).unwrap();
    let inventory = request(&host, "getModelSources", json!({})).await;
    assert!(
        inventory["models"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == "custom")
    );
    assert_eq!(
        fs::read(root.path().join("app/.reverie/config.json")).unwrap(),
        before
    );
    let selected = request(
        &host,
        "selectCustomProviderModel",
        json!({
            "providerId":"relay-a","modelId":"model-a","contextLimit":64000,"compact":true
        }),
    )
    .await;
    assert_eq!(selected["id"], "custom-string-id");
    assert_eq!(selected["type"], "custom-provider.updated", "{selected}");
    assert_eq!(selected["selection"]["active_source"], "custom");
    assert_eq!(selected["workspace"]["active_model"]["id"], "Model-A");
    assert_eq!(selected["selection"]["provider"]["id"], "relay-a");
    assert_eq!(
        selected["selection"]["provider"]["selected_model_id"],
        "Model-A"
    );
    assert_eq!(selected["selection"]["model"]["id"], "Model-A");
    assert_eq!(selected["selection"]["model"]["context_limit"], 64000);
    assert!(selected["selection"]["model"]["reasoning"]["options"].is_array());
    assert!(!selected.to_string().contains("fixture-do-not-disclose"));
    let state = request(&host, "getModelSources", json!({})).await;
    let source = state["models"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "custom")
        .unwrap();
    assert_eq!(source["custom_providers"][0]["enabled"], true);
    assert_eq!(
        source["selected_reasoning"],
        selected["selection"]["model"]["reasoning"]
    );
    assert_eq!(
        source["custom_providers"][0]["selected_model_id"],
        "Model-A"
    );
    assert_eq!(
        source["custom_providers"][0]["model_context_limits"]["model-a"],
        64000
    );
}

#[tokio::test]
async fn custom_provider_actions_invalid_edits_preserve_raw_bytes_and_reveal_is_explicit() {
    let (root, host) = fixture();
    let index = root.path().join("app/.reverie/config.json");
    let before = fs::read(&index).unwrap();
    for (action, payload) in [
        (
            "selectCustomProviderModel",
            json!({"providerId":"relay-a","modelId":"missing"}),
        ),
        (
            "updateCustomProvider",
            json!({"providerId":"relay-a","patch":{"not_supported":true}}),
        ),
        ("addCustomProvider", json!({"provider":{"name":"No URL"}})),
    ] {
        let reply = request(&host, action, payload).await;
        assert_eq!(reply["type"], "error", "{reply}");
        assert_eq!(fs::read(&index).unwrap(), before);
        assert!(!root.path().join("app/.reverie/Providers").exists());
    }
    let revealed = request(
        &host,
        "revealProviderSecret",
        json!({"kind":"custom","providerId":"relay-a"}),
    )
    .await;
    assert_eq!(revealed["type"], "provider.secret", "{revealed}");
    assert_eq!(revealed["value"], "fixture-do-not-disclose");
    let deleted = request(
        &host,
        "deleteCustomProvider",
        json!({"providerId":"relay-a"}),
    )
    .await;
    assert_eq!(deleted["type"], "custom-provider.updated", "{deleted}");
    assert!(!deleted.to_string().contains("fixture-do-not-disclose"));
}

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

struct TtlCatalogFixture {
    base: String,
    stop: CancellationToken,
    accepted: tokio::sync::watch::Receiver<usize>,
    fail: Arc<AtomicBool>,
    hold: Arc<AtomicBool>,
    empty: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<Vec<String>>,
}

impl TtlCatalogFixture {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let stop = CancellationToken::new();
        let stopped = stop.clone();
        let fail = Arc::new(AtomicBool::new(false));
        let hold = Arc::new(AtomicBool::new(false));
        let empty = Arc::new(AtomicBool::new(false));
        let failing = fail.clone();
        let holding = hold.clone();
        let emptying = empty.clone();
        let (accepted_tx, accepted) = tokio::sync::watch::channel(0);
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            let mut held = Vec::new();
            loop {
                let (mut socket, peer) = tokio::select! {
                    biased;
                    _ = stopped.cancelled() => break,
                    next = listener.accept() => next.unwrap(),
                };
                assert!(peer.ip().is_loopback());
                let read = async {
                    let mut bytes = Vec::new();
                    loop {
                        let mut buffer = [0; 1024];
                        let n = socket.read(&mut buffer).await.unwrap();
                        assert!(n > 0, "catalog request closed before headers");
                        bytes.extend_from_slice(&buffer[..n]);
                        assert!(bytes.len() < 16384, "catalog headers exceeded bound");
                        if bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                            break;
                        }
                    }
                    String::from_utf8(bytes).unwrap()
                };
                let request = tokio::select! {
                    biased;
                    _ = stopped.cancelled() => break,
                    request = tokio::time::timeout(Duration::from_secs(3), read) => request.unwrap(),
                };
                assert!(
                    request.starts_with("GET /v1/models HTTP/1.1\r\n"),
                    "{request}"
                );
                requests.push(request);
                assert!(requests.len() <= 8, "unexpected catalog request count");
                accepted_tx.send_replace(requests.len());
                if holding.load(Ordering::SeqCst) {
                    held.push(socket);
                    continue;
                }
                let (status, body) = if failing.load(Ordering::SeqCst) {
                    (503, json!({"error":"synthetic fixture failure"}))
                } else if emptying.load(Ordering::SeqCst) {
                    (200, json!({"data":[]}))
                } else {
                    (
                        200,
                        json!({"data":[{"id":format!("fixture-{}", requests.len()),"context_length":32768}]}),
                    )
                };
                let body = body.to_string();
                let response = format!(
                    "HTTP/1.1 {status} fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let write = async {
                    socket.write_all(response.as_bytes()).await.unwrap();
                    socket.shutdown().await.unwrap();
                };
                tokio::select! {
                    biased;
                    _ = stopped.cancelled() => break,
                    result = tokio::time::timeout(Duration::from_secs(3), write) => result.unwrap(),
                }
            }
            drop(held);
            requests
        });
        Self {
            base,
            stop,
            accepted,
            fail,
            hold,
            empty,
            task,
        }
    }

    async fn close(mut self) -> Vec<String> {
        self.stop.cancel();
        match tokio::time::timeout(Duration::from_secs(5), &mut self.task).await {
            Ok(result) => result.unwrap(),
            Err(error) => {
                self.task.abort();
                let settled = self.task.await;
                panic!("TTL fixture close timed out: {error}; settled={settled:?}");
            }
        }
    }
}

async fn ttl_operation(host: &KernelHost, action: &str, payload: Value) -> Value {
    let operation = host.begin_custom_operation(action, &payload).unwrap();
    let mut completion = Box::pin(operation.complete(json!("ttl-contract")));
    match tokio::time::timeout(Duration::from_secs(15), &mut completion).await {
        Ok(reply) => serde_json::to_value(reply).unwrap(),
        Err(error) => {
            host.cancel_all();
            let settled = completion.await;
            panic!("TTL operation timed out: {error}; settled={settled:?}");
        }
    }
}

async fn ttl_add(host: &KernelHost, base: &str) -> Value {
    ttl_operation(host, "addCustomProvider", json!({"provider":{"id":"provider4-ttl300","name":"provider4-ttl300","base_url":base,"format":"openai-chat","api_key":"TTL_SYNTHETIC_KEY_A"}})).await
}

async fn ttl_patch(host: &KernelHost, value: &str) -> Value {
    ttl_operation(
        host,
        "updateCustomProvider",
        json!({"providerId":"provider4-ttl300","patch":{"custom_headers":{"X-TTL-Phase":value}}}),
    )
    .await
}

fn ttl_provider(reply: &Value) -> &Value {
    reply["models"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["id"] == "custom")
        .unwrap()["custom_providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["id"] == "provider4-ttl300")
        .unwrap()
}

fn ttl_success(reply: &Value) {
    assert_eq!(reply["type"], "custom-provider.updated", "{reply}");
    assert!(reply["provider"].get("sync_error").is_none(), "{reply}");
}

fn ttl_storage(root: &Path) -> (std::collections::BTreeMap<String, Vec<u8>>, Vec<u8>) {
    let directory = root.join("app/.reverie");
    let index = fs::read(directory.join("config.json")).unwrap();
    let value: Value = serde_json::from_slice(&index).unwrap();
    let mut files = std::collections::BTreeMap::from([("config.json".to_owned(), index)]);
    let mut pending = vec![directory.join("Providers")];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                pending.push(entry.path());
            } else {
                assert!(kind.is_file(), "{:?}", entry.path());
                let filename = entry
                    .path()
                    .strip_prefix(&directory)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                files.insert(filename, fs::read(entry.path()).unwrap());
            }
        }
    }
    let records = value["custom_providers"]["providers"].as_array().unwrap();
    for record in records {
        let profile = record["profile"].as_str().unwrap();
        assert_eq!(Path::new(profile).file_name().unwrap(), profile);
        assert!(files.contains_key(&format!("Providers/{profile}")));
    }
    let reference = records
        .iter()
        .find(|row| row["id"] == "provider4-ttl300")
        .unwrap();
    let profile = files[&format!("Providers/{}", reference["profile"].as_str().unwrap())].clone();
    (files, profile)
}

// Detects absent cache, header-key pollution, force failing to bypass/refill and wrong models.
#[tokio::test]
async fn ttl_hit_force_and_refill() {
    let (root, host) = fixture();
    let server = TtlCatalogFixture::start().await;
    let base = server.base.clone();
    let accepted = server.accepted.clone();
    let result = tokio::spawn(async move {
        let initial = ttl_add(&host, &base).await;
        ttl_success(&initial);
        assert_eq!(*accepted.borrow(), 1);
        let warm = ttl_patch(&host, "warm").await;
        ttl_success(&warm);
        assert_eq!(
            *accepted.borrow(),
            1,
            "ordinary header mutation must reuse the successful catalog"
        );
        assert_eq!(ttl_provider(&warm)["models"][0]["id"], "fixture-1");
        let forced = ttl_operation(
            &host,
            "refreshCustomProviderModels",
            json!({"providerId":"provider4-ttl300"}),
        )
        .await;
        ttl_success(&forced);
        assert_eq!(*accepted.borrow(), 2);
        assert_eq!(ttl_provider(&forced)["models"][0]["id"], "fixture-2");
        let refilled = ttl_patch(&host, "after-force").await;
        ttl_success(&refilled);
        assert_eq!(*accepted.borrow(), 2);
        assert_eq!(ttl_provider(&refilled)["models"][0]["id"], "fixture-2");
        let (_, profile) = ttl_storage(root.path());
        let saved: Value = serde_json::from_slice(&profile).unwrap();
        assert_eq!(saved["models"][0]["id"], "fixture-2");
        assert_eq!(saved["model_catalog"]["models"], saved["models"]);
    })
    .await;
    server.close().await;
    result.unwrap();
}

// Detects error caching or destruction/replacement of a previously successful entry/profile.
#[tokio::test]
async fn ttl_errors_preserve_last_success_and_retry() {
    let (root, host) = fixture();
    let server = TtlCatalogFixture::start().await;
    let base = server.base.clone();
    let accepted = server.accepted.clone();
    let failing = server.fail.clone();
    let result = tokio::spawn(async move {
        let initial = ttl_add(&host, &base).await;
        ttl_success(&initial);
        let before = ttl_storage(root.path());
        failing.store(true, Ordering::SeqCst);
        for expected in [2, 3] {
            let failed = ttl_operation(
                &host,
                "refreshCustomProviderModels",
                json!({"providerId":"provider4-ttl300"}),
            )
            .await;
            assert_eq!(failed["type"], "error", "{failed}");
            assert!(failed["error"].as_str().unwrap().contains("503"));
            assert_eq!(*accepted.borrow(), expected);
            assert_eq!(ttl_storage(root.path()), before);
        }
        let warm = ttl_patch(&host, "after-failed-force").await;
        ttl_success(&warm);
        assert_eq!(*accepted.borrow(), 3);
        assert_eq!(ttl_provider(&warm)["models"][0]["id"], "fixture-1");
        assert!(warm["provider"].get("sync_error").is_none());
        failing.store(false, Ordering::SeqCst);
        let repaired = ttl_operation(
            &host,
            "refreshCustomProviderModels",
            json!({"providerId":"provider4-ttl300"}),
        )
        .await;
        ttl_success(&repaired);
        assert_eq!(*accepted.borrow(), 4);
        assert_eq!(ttl_provider(&repaired)["models"][0]["id"], "fixture-4");
    })
    .await;
    server.close().await;
    result.unwrap();
}

// Detects caching failures as empty successes, and uncached repeated successful empty catalogs.
#[tokio::test]
async fn ttl_initial_failure_is_not_cached_and_empty_success_is_cached() {
    let (root, host) = fixture();
    let server = TtlCatalogFixture::start().await;
    let base = server.base.clone();
    let accepted = server.accepted.clone();
    let failing = server.fail.clone();
    let empty = server.empty.clone();
    let result = tokio::spawn(async move {
        failing.store(true, Ordering::SeqCst);
        let failed = ttl_add(&host, &base).await;
        assert_eq!(failed["type"], "custom-provider.updated", "{failed}");
        assert!(
            failed["provider"]["sync_error"]
                .as_str()
                .unwrap()
                .contains("503")
        );
        assert_eq!(*accepted.borrow(), 1);
        assert_eq!(ttl_provider(&failed)["models_synced_at"], 0.0);
        let again = ttl_patch(&host, "failed-again").await;
        assert_eq!(*accepted.borrow(), 2);
        assert!(
            again["provider"]["sync_error"]
                .as_str()
                .unwrap()
                .contains("503")
        );
        assert_eq!(ttl_provider(&again)["models_synced_at"], 0.0);
        failing.store(false, Ordering::SeqCst);
        empty.store(true, Ordering::SeqCst);
        let recovered = ttl_patch(&host, "empty-success").await;
        ttl_success(&recovered);
        assert_eq!(*accepted.borrow(), 3);
        assert_eq!(ttl_provider(&recovered)["models"], json!([]));
        assert!(
            ttl_provider(&recovered)["models_synced_at"]
                .as_f64()
                .unwrap()
                > 0.0
        );
        let cached = ttl_patch(&host, "empty-hit").await;
        ttl_success(&cached);
        assert_eq!(
            *accepted.borrow(),
            3,
            "successful empty catalog must be reusable"
        );
        assert_eq!(ttl_provider(&cached)["models"], json!([]));
        let (_, profile) = ttl_storage(root.path());
        let saved: Value = serde_json::from_slice(&profile).unwrap();
        assert_eq!(saved["model_catalog"]["models"], json!([]));
    })
    .await;
    server.close().await;
    result.unwrap();
}

// Detects a cache local to one Host, provider-id/header pollution, or omission of resolved-key identity.
#[tokio::test]
async fn ttl_process_cache_uses_connection_identity_across_hosts() {
    let (root, host) = fixture();
    let server = TtlCatalogFixture::start().await;
    let base = server.base.clone();
    let accepted = server.accepted.clone();
    let result = tokio::spawn(async move {
        let initial = ttl_add(&host, &base).await;
        ttl_success(&initial);
        let reopened = KernelHost::new(
            Kernel::with_app_root(root.path().join("project"), root.path().join("app")).unwrap(),
        );
        let warm = ttl_patch(&reopened, "reopened").await;
        ttl_success(&warm);
        assert_eq!(
            *accepted.borrow(),
            1,
            "same process/new Host must keep the successful connection cache"
        );
        let rotated = ttl_operation(
            &reopened,
            "updateCustomProvider",
            json!({"providerId":"provider4-ttl300","patch":{"api_key":"TTL_SYNTHETIC_KEY_B"}}),
        )
        .await;
        ttl_success(&rotated);
        assert_eq!(*accepted.borrow(), 2);
        assert_eq!(ttl_provider(&rotated)["models"][0]["id"], "fixture-2");
        let restored = ttl_operation(
            &reopened,
            "updateCustomProvider",
            json!({"providerId":"provider4-ttl300","patch":{"api_key":"TTL_SYNTHETIC_KEY_A"}}),
        )
        .await;
        ttl_success(&restored);
        assert_eq!(*accepted.borrow(), 2);
        assert_eq!(ttl_provider(&restored)["models"][0]["id"], "fixture-1");
        let another = ttl_operation(&reopened, "addCustomProvider", json!({"provider":{"id":"another-ttl","name":"another-ttl","base_url":base,"format":"openai-chat","api_key":"TTL_SYNTHETIC_KEY_A"}})).await;
        ttl_success(&another);
        assert_ne!(another["provider"]["id"], "provider4-ttl300");
        assert_eq!(*accepted.borrow(), 2, "provider identity must not pollute the connection cache");
        assert_eq!(another["provider"]["models"][0]["id"], "fixture-1");
        let reformatted = ttl_operation(&reopened, "updateCustomProvider", json!({"providerId":"provider4-ttl300","patch":{"format":"openai-responses"}})).await;
        ttl_success(&reformatted);
        assert_eq!(*accepted.borrow(), 3, "normalized format is part of the connection identity");
        assert_eq!(ttl_provider(&reformatted)["models"][0]["id"], "fixture-3");
        let chat = ttl_operation(&reopened, "updateCustomProvider", json!({"providerId":"provider4-ttl300","patch":{"format":"openai-chat"}})).await;
        ttl_success(&chat);
        assert_eq!(*accepted.borrow(), 3);
        assert_eq!(ttl_provider(&chat)["models"][0]["id"], "fixture-1");
    })
    .await;
    let requests = server.close().await;
    result.unwrap();
    assert!(
        requests[0]
            .to_ascii_lowercase()
            .contains("authorization: bearer ttl_synthetic_key_a\r\n")
    );
    assert!(
        requests[1]
            .to_ascii_lowercase()
            .contains("authorization: bearer ttl_synthetic_key_b\r\n")
    );
}

// Drives completion until a real request is accepted before cancellation; no detached operation task.
#[tokio::test]
async fn ttl_accepted_request_cancellation_preserves_last_success_and_storage() {
    let (root, host) = fixture();
    let server = TtlCatalogFixture::start().await;
    let base = server.base.clone();
    let mut accepted = server.accepted.clone();
    let holding = server.hold.clone();
    let result = tokio::spawn(async move {
        let initial = ttl_add(&host, &base).await; ttl_success(&initial); let before = ttl_storage(root.path());
        holding.store(true, Ordering::SeqCst);
        let pending = host.begin_custom_operation("refreshCustomProviderModels", &json!({"providerId":"provider4-ttl300"})).unwrap();
        let mut completion = Box::pin(pending.complete(json!("ttl-cancel")));
        let accepted_request = async {while *accepted.borrow() < 2 {accepted.changed().await.unwrap();}};
        tokio::select! {
            reply = &mut completion => panic!("catalog completed before held-request cancellation: {reply:?}"),
            ready = tokio::time::timeout(Duration::from_secs(5), accepted_request) => ready.unwrap(),
        }
        assert_eq!(*accepted.borrow(), 2); host.cancel_all();
        let reply = serde_json::to_value(tokio::time::timeout(Duration::from_secs(5), completion).await.unwrap()).unwrap();
        assert_eq!(reply["id"], "ttl-cancel"); assert_eq!(reply["type"], "error", "{reply}"); assert!(reply["error"].as_str().unwrap().to_ascii_lowercase().contains("cancel")); assert_eq!(ttl_storage(root.path()), before);
        holding.store(false, Ordering::SeqCst);
        let reopened = KernelHost::new(Kernel::with_app_root(root.path().join("project"), root.path().join("app")).unwrap());
        let warm = ttl_patch(&reopened, "after-cancel").await; ttl_success(&warm); assert_eq!(*accepted.borrow(), 2); assert_eq!(ttl_provider(&warm)["models"][0]["id"], "fixture-1"); assert!(warm["provider"].get("sync_error").is_none());
    }).await;
    server.close().await;
    result.unwrap();
}

// A sliding TTL would keep the250-second hit alive beyond the original successful fill.
#[tokio::test]
async fn ttl_real_301_seconds_expires_without_hit_age_renewal() {
    let (root, host) = fixture();
    let server = TtlCatalogFixture::start().await;
    let base = server.base.clone();
    let accepted = server.accepted.clone();
    let result = tokio::spawn(async move {
        let initial = ttl_add(&host, &base).await;
        ttl_success(&initial);
        assert_eq!(*accepted.borrow(), 1);
        let initial_completed = Instant::now();
        tokio::time::sleep(Duration::from_secs(20)).await;
        let force_started = Instant::now();
        let forced = ttl_operation(
            &host,
            "refreshCustomProviderModels",
            json!({"providerId":"provider4-ttl300"}),
        )
        .await;
        ttl_success(&forced);
        assert_eq!(*accepted.borrow(), 2);
        let filled = Instant::now();
        let mut counts = vec![1, 2];
        let early = ttl_patch(&host, "early").await;
        ttl_success(&early);
        counts.push(*accepted.borrow());
        tokio::time::sleep_until(tokio::time::Instant::from_std(
            filled + Duration::from_secs(250),
        ))
        .await;
        let late_started = Instant::now();
        assert!(
            late_started.duration_since(force_started) < Duration::from_secs(290),
            "late hit no longer has a conservative fresh window"
        );
        let late = ttl_patch(&host, "late-hit").await;
        ttl_success(&late);
        counts.push(*accepted.borrow());
        tokio::time::sleep_until(tokio::time::Instant::from_std(
            initial_completed + Duration::from_secs(301),
        ))
        .await;
        let renewed_started = Instant::now();
        assert!(renewed_started.duration_since(initial_completed) >= Duration::from_secs(301));
        assert!(
            renewed_started.duration_since(force_started) < Duration::from_secs(290),
            "force renewal probe no longer has a conservative fresh window"
        );
        let renewed = ttl_patch(&host, "old-fill-expired").await;
        ttl_success(&renewed);
        assert_eq!(
            *accepted.borrow(),
            2,
            "force must renew age independently of the original fill"
        );
        assert_eq!(ttl_provider(&renewed)["models"][0]["id"], "fixture-2");
        tokio::time::sleep_until(tokio::time::Instant::from_std(
            filled + Duration::from_secs(301),
        ))
        .await;
        let elapsed = filled.elapsed();
        assert!(elapsed >= Duration::from_secs(301));
        assert!(
            elapsed < Duration::from_secs(340),
            "bounded real TTL window overrun"
        );
        let expired = ttl_patch(&host, "expired").await;
        ttl_success(&expired);
        counts.push(*accepted.borrow());
        eprintln!(
            "TTL301 elapsed_ns={} observed_gets={counts:?}",
            elapsed.as_nanos()
        );
        assert_eq!(
            counts,
            vec![1, 2, 2, 2, 3],
            "force refills, hits retain age, expiry sends exactly one GET"
        );
        assert_eq!(ttl_provider(&early)["models"][0]["id"], "fixture-2");
        assert_eq!(ttl_provider(&late)["models"][0]["id"], "fixture-2");
        assert_eq!(ttl_provider(&expired)["models"][0]["id"], "fixture-3");
        let (_, profile) = ttl_storage(root.path());
        let saved: Value = serde_json::from_slice(&profile).unwrap();
        assert_eq!(saved["models"][0]["id"], "fixture-3");
    })
    .await;
    server.close().await;
    result.unwrap();
}
