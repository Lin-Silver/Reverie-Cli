use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn json_chat_uses_complete_message_while_streaming_keeps_incremental_delta() {
    let value = json!({"choices":[{"delta":{"role":null,"content":"","reasoning_content":"","tool_calls":null},
        "message":{"role":"assistant","content":"PROVIDER_OK 中文😀","reasoning_content":"native reasoning",
        "tool_calls":[{"id":"real-call","function":{"name":"list_files","arguments":"{}"}}]},"finish_reason":"tool_calls"}],
        "usage":{"prompt_tokens":17,"completion_tokens":9}});
    let mut turn = ModelTurn::default();
    turn.full(Transport::Chat, &value, &|_| {}).unwrap();
    assert_eq!(turn.content, "PROVIDER_OK 中文😀");
    assert_eq!(turn.reasoning, "native reasoning");
    assert_eq!(turn.tool_calls[&0].id, "real-call");
    assert_eq!(turn.tool_calls[&0].arguments, "{}");
    assert_eq!(turn.usage["completion_tokens"], 9);
    let mut streamed = ModelTurn::default();
    streamed.chat_delta(&json!({"choices":[{"delta":{"content":"part"},"message":{"content":"must not replay"}}]}),&|_|{}).unwrap();
    assert_eq!(streamed.content, "part");
    streamed
        .chat_delta(&json!({"choices":[{"delta":{"content":" two"}}]}), &|_| {})
        .unwrap();
    assert_eq!(streamed.content, "part two");
}

#[test]
fn stream_usage_compatibility_requires_the_exact_rejected_option_and_client_status() {
    for status in [400, 422] {
        assert!(stream_usage_rejected(
            status,
            "unsupported stream_options.include_usage"
        ));
        assert!(!stream_usage_rejected(status, "invalid prompt"));
    }
    for status in [401, 403, 404, 429, 500, 503] {
        assert!(!stream_usage_rejected(status, "unsupported include_usage"));
    }
    let model = json!({"provider":"openai-chat","model":"fixture","extra_body":{"stream_options":{"future_option":true}}});
    let body = request_body(&model, &[], &[], true).unwrap();
    assert_eq!(
        body["stream_options"],
        json!({"future_option":true,"include_usage":true})
    );
    assert!(
        request_body(&json!({"model":"fixture"}), &[], &[], false)
            .unwrap()
            .get("stream_options")
            .is_none()
    );
}

#[tokio::test]
async fn stream_usage_rejection_retries_once_before_output_and_preserves_native_payload() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut bodies = Vec::new();
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let body = loop {
                let mut part = [0; 8192];
                let read = socket.read(&mut part).await.unwrap();
                assert_ne!(read, 0);
                bytes.extend_from_slice(&part[..read]);
                if let Some(split) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..split]);
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (key, value) = line.split_once(':')?;
                            key.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= split + 4 + length {
                        break serde_json::from_slice::<Value>(
                            &bytes[split + 4..split + 4 + length],
                        )
                        .unwrap();
                    }
                }
            };
            bodies.push(body);
            let (status, kind, body) = if attempt == 0 {
                (
                    "422 Unprocessable Entity",
                    "application/json",
                    "{\"error\":{\"message\":\"unsupported stream_options.include_usage\"}}"
                        .to_owned(),
                )
            } else {
                ("200 OK","text/event-stream","data: {\"choices\":[{\"delta\":{\"content\":\"complete\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".to_owned())
            };
            socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
        bodies
    });
    let model = json!({"model":"usage-fixture","provider":"openai-chat","base_url":address,"api_key":"synthetic"});
    let turn = ProviderClient::new(None)
        .unwrap()
        .chat(
            &model,
            &json!({"stream_responses":true,"api_max_retries":0}),
            &[json!({"role":"user","content":"exact original"})],
            &[],
            &CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(turn.content, "complete");
    assert!(turn.usage.is_null());
    let bodies = server.await.unwrap();
    assert_eq!(bodies[0]["stream_options"]["include_usage"], true);
    assert!(bodies[1].get("stream_options").is_none());
    let mut first = bodies[0].clone();
    first.as_object_mut().unwrap().remove("stream_options");
    assert_eq!(first, bodies[1]);
}

#[tokio::test]
async fn every_real_opencode_retry_has_a_new_request_identity_with_the_same_owner() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            loop {
                let mut part = [0; 8192];
                let count = socket.read(&mut part).await.unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&part[..count]);
                if bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                    break;
                }
            }
            requests.push(String::from_utf8(bytes).unwrap());
            let body = if attempt == 0 {
                "{}"
            } else {
                r#"{"choices":[{"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#
            };
            let status = if attempt == 0 {
                "503 Service Unavailable"
            } else {
                "200 OK"
            };
            socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        }
        requests
    });
    let model = json!({"model":"wire-id","model_source":"opencode","provider":"openai-chat","base_url":address,"api_key":"synthetic-key","client_preset":"reverie"});
    tokio::time::timeout(Duration::from_secs(10),ProviderClient::new(None).unwrap().chat(&model,&json!({"stream_responses":false,"api_max_retries":1,"api_initial_backoff":0,"request_context":{"session_id":"fixed-session","project_id":"fixed-project"}}),&[json!({"role":"user","content":"hello"})],&[],&CancellationToken::new(),|_|{})).await.unwrap().unwrap();
    let requests = server.await.unwrap();
    let header = |request: &str, name: &str| {
        request
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case(name)
                    .then(|| value.trim().to_owned())
            })
            .unwrap()
    };
    assert_ne!(
        header(&requests[0], "x-opencode-request"),
        header(&requests[1], "x-opencode-request")
    );
    for request in requests {
        assert_eq!(header(&request, "x-opencode-session-id"), "fixed-session");
        assert_eq!(header(&request, "x-opencode-project"), "fixed-project");
    }
}

#[tokio::test]
async fn opencode_four_presets_change_real_requests_and_protect_protocol_auth() {
    for (preset, prefix, client_header) in [
        ("opencode", "opencode/", "x-opencode-client: cli"),
        ("reverie", "Reverie-Cli/", "x-opencode-client: reverie-cli"),
        ("codex", "codex_cli_rs/", "originator: codex_cli_rs"),
        ("claude-code", "claude-cli/", "x-app: cli"),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            loop {
                let mut part = [0; 8192];
                let n = socket.read(&mut part).await.unwrap();
                bytes.extend_from_slice(&part[..n]);
                if bytes.windows(4).any(|p| p == b"\r\n\r\n") {
                    break;
                }
            }
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            String::from_utf8(bytes).unwrap()
        });
        let model = json!({"model":"wire-id","model_source":"opencode","provider":"openai-chat",
            "base_url":address,"api_key":"synthetic-key","client_preset":preset});
        ProviderClient::new(None)
            .unwrap()
            .chat(
                &model,
                &json!({"stream_responses":false,
            "request_context":{"session_id":"session-one","project_id":"project-one"}}),
                &[json!({"role":"user","content":"hello"})],
                &[],
                &CancellationToken::new(),
                |_| {},
            )
            .await
            .unwrap();
        let wire = server.await.unwrap();
        let lower = wire.to_lowercase();
        assert!(
            lower.contains(&format!("user-agent: {}", prefix.to_lowercase())),
            "{preset}: {wire}"
        );
        assert!(lower.contains(client_header), "{preset}: {wire}");
        assert!(lower.contains("authorization: bearer synthetic-key"));
    }
}
