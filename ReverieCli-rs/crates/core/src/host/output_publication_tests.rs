//! Stop must fence actual Host deltas without deleting already published partial output.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn gemini_stop_fixture(hold_store: bool, external_stop: bool) {
    let (_project, _app, host) = fixture();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut pending = host
        .begin_prompt(
            &json!({"prompt":"Preserve only output published before Stop","noIndex":true}),
        )
        .unwrap();
    pending.run.model["provider"] = json!("gemini");
    pending.run.model["base_url"] = json!(address);
    pending.run.config["api_max_retries"] = json!(0);
    let session = pending.run.session.clone();
    let run_id = pending.run.id.clone();
    let store = pending.run.store.clone();
    let stop_payload = json!({"projectRoot":pending.run.root,"sessionId":session,"runId":run_id,"assistantId":null});
    let server_cancel = CancellationToken::new();
    let cancelled = server_cancel.clone();
    let server = tokio::spawn(async move {
        let (mut socket, _) = tokio::select! { biased;
            _=cancelled.cancelled()=>return,
            accepted=listener.accept()=>accepted.unwrap(),
        };
        let mut bytes = Vec::new();
        loop {
            let mut part = [0; 8192];
            let count =
                tokio::time::timeout(std::time::Duration::from_secs(3), socket.read(&mut part))
                    .await
                    .unwrap()
                    .unwrap();
            assert_ne!(count, 0);
            bytes.extend_from_slice(&part[..count]);
            assert!(bytes.len() <= 1024 * 1024);
            if let Some(split) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&bytes[..split]);
                let length = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= split + 4 + length {
                    break;
                }
            }
        }
        let body = json!({"candidates":[{"content":{"role":"model","parts":[
            {"text":"A-before 中文😀"},
            {"text":"R-before", "thought":true},
            {"text":"A-after"},
            {"text":"R-after", "thought":true}
        ]},"finishReason":"STOP"}]})
        .to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
    });
    let trace = Arc::new(Mutex::new(Vec::<Value>::new()));
    let captured = trace.clone();
    let (entered, reached) = std::sync::mpsc::sync_channel(0);
    let (release, released) = std::sync::mpsc::sync_channel(0);
    let released = Mutex::new(released);
    let stopper = if external_stop {
        let host = host.clone();
        let stop_payload = stop_payload.clone();
        let token = pending.control.cancel.clone();
        let trace = trace.clone();
        Some(std::thread::spawn(move || {
            reached
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            let (done, completed) = std::sync::mpsc::sync_channel(1);
            let callback_host = host.clone();
            let worker = std::thread::spawn(move || {
                let reply = callback_host.stop(&stop_payload);
                lock(&trace)
                    .unwrap()
                    .push(json!({"type":"test.stop.acknowledged"}));
                done.send(reply.map_err(|error| error.to_string())).unwrap();
            });
            let cancelled = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(5), token.cancelled()).await
                });
            let early = completed.recv_timeout(std::time::Duration::from_millis(100));
            let active_unlocked = host.active.try_lock().is_ok();
            release.send(()).unwrap();
            let returned_before_release = early.is_ok();
            let reply = match early {
                Ok(reply) => reply,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => completed
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap(),
                Err(error) => panic!("Stop worker disconnected: {error}"),
            };
            worker.join().unwrap();
            cancelled.unwrap();
            let (kind, reply) = reply.unwrap();
            assert_eq!(kind, "run.control");
            assert_eq!(reply["state"], "stopping");
            assert!(
                active_unlocked,
                "Stop held the active map while draining output"
            );
            assert!(
                !returned_before_release,
                "Stop acknowledged before an already-entered output sink returned"
            );
        }))
    } else {
        None
    };
    let callback_host = host.clone();
    let callback_store = store.clone();
    let sink: EventSink = Arc::new(move |event| {
        let stopping = event["type"] == "reasoning.delta" && event["text"] == "R-before";
        lock(&captured).unwrap().push(event);
        if stopping && external_stop {
            entered.send(()).unwrap();
            lock(&released)
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
        } else if stopping {
            // This is the real store. Explicit channels establish lock ownership, not elapsed time.
            let (held, ready) = std::sync::mpsc::sync_channel(0);
            let (release, released) = std::sync::mpsc::sync_channel(0);
            let holder = hold_store.then(|| {
                let store = callback_store.clone();
                std::thread::spawn(move || {
                    let _guard = lock(&store).unwrap();
                    held.send(()).unwrap();
                    released
                        .recv_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                })
            });
            if hold_store {
                ready
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
            }
            let stopped = callback_host.stop(&stop_payload);
            // Release owned resources even when Stop returns an error.
            if let Some(holder) = holder {
                release.send(()).unwrap();
                holder.join().unwrap();
            }
            let (kind, reply) = stopped.unwrap();
            assert_eq!(kind, "run.control");
            assert_eq!(reply["state"], "stopping");
            assert_eq!(reply["run_id"], stop_payload["runId"]);
            lock(&captured)
                .unwrap()
                .push(json!({"type":"test.stop.acknowledged"}));
        }
    });
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        host.run_prompt(pending, sink),
    )
    .await;
    server_cancel.cancel();
    let mut server = server;
    match tokio::time::timeout(std::time::Duration::from_secs(3), &mut server).await {
        Ok(joined) => joined.unwrap(),
        Err(_) => {
            server.abort();
            let _ = server.await;
            panic!("owned loopback server did not close");
        }
    }
    if let Some(stopper) = stopper {
        stopper.join().unwrap();
    }
    let result = result.unwrap().unwrap();
    assert_eq!(result["result"]["state"], "cancelled");
    let page = lock(&store).unwrap().page(&session, None, 100).unwrap();
    let runs = lock(&store).unwrap().list_runs(&session, 100).unwrap();
    assert_eq!(
        runs.iter().find(|row| row["id"] == run_id).unwrap()["state"],
        "cancelled"
    );
    assert!(!page.messages.iter().any(|row| row["role"] == "assistant"));
    let streams = serde_json::to_value(page.interrupted_streams).unwrap();
    for (kind, expected) in [("assistant", "A-before 中文😀"), ("reasoning", "R-before")] {
        let text = streams
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["run_id"] == run_id && row["kind"] == kind)
            .map(|row| row["content"].as_str().unwrap())
            .collect::<String>();
        assert_eq!(
            text, expected,
            "late {kind} was persisted after Stop acknowledged"
        );
    }
    let trace = lock(&trace).unwrap();
    let ack = trace
        .iter()
        .position(|row| row["type"] == "test.stop.acknowledged")
        .unwrap();
    assert!(
        !trace[ack + 1..].iter().any(|row| matches!(
            row["type"].as_str(),
            Some("assistant.delta" | "reasoning.delta")
        )),
        "new output was published after the real Stop acknowledgement: {trace:?}"
    );
}

#[tokio::test]
async fn stop_acknowledgement_fences_remaining_real_decoder_output_and_keeps_prior_streams() {
    gemini_stop_fixture(false, false).await;
}

#[tokio::test]
async fn stop_from_sink_does_not_wait_for_a_store_holder_or_delete_partial_output() {
    gemini_stop_fixture(true, false).await;
}

#[tokio::test]
async fn external_stop_drains_entered_sink_without_holding_active_or_losing_prior_streams() {
    gemini_stop_fixture(false, true).await;
}
