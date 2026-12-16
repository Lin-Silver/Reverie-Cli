//! Opt-in text compatibility through the public client and bounded local HTTP.
#[path = "compatibility_review_tests.rs"]
mod review;

use super::*;
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone)]
enum GatewayReply {
    Json(Value),
    Status(u16, Value),
    Disconnect,
    Partial,
    Hold,
    Raw { bytes: Vec<u8>, hold: bool },
}

#[derive(Debug, PartialEq)]
struct GatewayRequest {
    method: String,
    target: String,
    body: Vec<u8>,
    request_id: Option<String>,
    session_id: Option<String>,
    project_id: Option<String>,
}

struct Gateway {
    address: String,
    stop: CancellationToken,
    accepted: tokio::sync::watch::Receiver<usize>,
    task: tokio::task::JoinHandle<Vec<GatewayRequest>>,
}

impl Gateway {
    async fn start(replies: Vec<GatewayReply>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let stop = CancellationToken::new();
        let stopped = stop.clone();
        let (accepted_tx, accepted) = tokio::sync::watch::channel(0);
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            let mut held = Vec::new();
            loop {
                let (mut socket, _) = tokio::select! { biased; _=stopped.cancelled()=>break, next=listener.accept()=>next.unwrap() };
                let request =
                    tokio::time::timeout(Duration::from_secs(3), read_request(&mut socket))
                        .await
                        .unwrap();
                requests.push(request);
                accepted_tx.send_replace(requests.len());
                assert!(
                    requests.len() <= replies.len() + 2,
                    "gateway request ceiling exceeded"
                );
                let reply = replies
                    .get(requests.len() - 1)
                    .cloned()
                    .unwrap_or(GatewayReply::Disconnect);
                match reply {
                    GatewayReply::Json(body) => write_json(&mut socket, 200, &body).await,
                    GatewayReply::Status(status, body) => {
                        write_json(&mut socket, status, &body).await
                    }
                    GatewayReply::Disconnect => {
                        socket.shutdown().await.unwrap();
                    }
                    GatewayReply::Partial => {
                        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n{\"choices\":[").await.unwrap();
                        socket.shutdown().await.unwrap();
                    }
                    GatewayReply::Hold => held.push(socket),
                    GatewayReply::Raw { bytes, hold } => {
                        socket.write_all(&bytes).await.unwrap();
                        if hold {
                            held.push(socket);
                        } else {
                            socket.shutdown().await.unwrap();
                        }
                    }
                }
            }
            drop(held);
            requests
        });
        Self {
            address,
            stop,
            accepted,
            task,
        }
    }

    async fn close(self) -> Vec<GatewayRequest> {
        self.stop.cancel();
        let mut task = self.task;
        match tokio::time::timeout(Duration::from_secs(4), &mut task).await {
            Ok(result) => result.unwrap(),
            Err(error) => {
                task.abort();
                let joined = task.await;
                assert!(joined.is_err());
                panic!("owned gateway failed to close: {error}");
            }
        }
    }
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> GatewayRequest {
    let mut bytes = Vec::new();
    loop {
        let mut part = [0; 8192];
        let count = socket.read(&mut part).await.unwrap();
        assert_ne!(count, 0, "request ended before its body");
        bytes.extend_from_slice(&part[..count]);
        assert!(bytes.len() <= 1024 * 1024, "fixture request bound exceeded");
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
                let header = |name: &str| {
                    head.lines().find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case(name)
                            .then(|| value.trim().to_owned())
                    })
                };
                let mut line = head.lines().next().unwrap().split_whitespace();
                return GatewayRequest {
                    method: line.next().unwrap().into(),
                    target: line.next().unwrap().into(),
                    body: bytes[split + 4..split + 4 + length].to_vec(),
                    request_id: header("x-opencode-request"),
                    session_id: header("x-opencode-session-id"),
                    project_id: header("x-opencode-project"),
                };
            }
        }
    }
}

async fn write_json(socket: &mut tokio::net::TcpStream, status: u16, value: &Value) {
    let body = value.to_string();
    socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    socket.shutdown().await.unwrap();
}

fn response(provider: &str, text: &str, truncated: bool) -> Value {
    match provider {
        "anthropic" => {
            json!({"type":"message","role":"assistant","content":[{"type":"text","text":text}],"stop_reason":if truncated {"max_tokens"} else {"end_turn"},"usage":{"input_tokens":10,"output_tokens":8}})
        }
        "openai-responses" | "curl-responses" => {
            json!({"status":if truncated {"incomplete"} else {"completed"},"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}],"usage":{"input_tokens":10,"output_tokens":8}})
        }
        _ => {
            json!({"choices":[{"message":{"role":"assistant","content":text},"finish_reason":if truncated {"length"} else {"stop"}}],"usage":{"prompt_tokens":10,"completion_tokens":8}})
        }
    }
}

fn model(provider: &str, gateway: &Gateway) -> Value {
    let actual = match provider {
        "curl-responses" => "curl",
        "openai-full-endpoint" => "openai-chat",
        _ => provider,
    };
    let base = if matches!(provider, "request" | "openai-full-endpoint") {
        format!("{}/chat/completions", gateway.address)
    } else {
        gateway.address.clone()
    };
    let mut selected = json!({"model":"local-compatibility-fixture","provider":actual,"base_url":base,"request_timeout":2,"api_key":"synthetic-local-only"});
    if provider == "curl-responses" {
        selected["endpoint"] = json!("/responses");
    }
    selected
}

fn tools() -> Vec<Value> {
    vec![
        json!({"type":"function","function":{"name":"file_ops","description":"Read a local fixture.\n\nRepeated examples stay out of the compact envelope.","parameters":{"type":"object","properties":{"operation":{"type":"string"},"path":{"type":"string"}},"required":["operation","path"],"additionalProperties":false}}}),
    ]
}

fn settings() -> Value {
    json!({"api_compatibility":true,"stream_responses":true,"api_max_retries":0,"api_initial_backoff":0})
}

async fn bounded_chat(
    model: &Value,
    config: &Value,
    messages: &[Value],
    definitions: &[Value],
    cancel: &CancellationToken,
    events: &Mutex<Vec<Value>>,
) -> std::result::Result<Result<ModelTurn>, tokio::time::error::Elapsed> {
    let client = ProviderClient::new(None).unwrap();
    tokio::time::timeout(
        Duration::from_secs(6),
        client.chat(model, config, messages, definitions, cancel, |event| {
            events.lock().unwrap().push(event)
        }),
    )
    .await
}

fn assert_metadata(turn: &ModelTurn, provider: &str) {
    let usage = if matches!(
        provider,
        "anthropic" | "openai-responses" | "curl-responses"
    ) {
        json!({"input_tokens":10,"output_tokens":8})
    } else {
        json!({"prompt_tokens":10,"completion_tokens":8})
    };
    assert_eq!(turn.usage, usage, "{provider}");
    assert_eq!(
        turn.finish_reason.as_deref(),
        Some(if provider == "anthropic" {
            "end_turn"
        } else {
            "stop"
        })
    );
    assert!(turn.reasoning.is_empty());
    assert!(
        turn.native.is_none(),
        "compatibility JSON must not become replayable native blocks"
    );
}

fn assert_no_protocol_output(events: &Mutex<Vec<Value>>) {
    assert!(!events.lock().unwrap().iter().any(|event| matches!(
        event["type"].as_str(),
        Some("assistant.delta" | "reasoning.delta" | "model.retry" | "model.compatibility_retry")
    )));
}

fn assert_no_native_options(body: &Value) {
    for key in [
        "tools",
        "tool_choice",
        "thinking",
        "reasoning",
        "reasoning_effort",
        "system",
        "stream_options",
        "chat_template_kwargs",
        "enable_thinking",
        "clear_thinking",
        "include_reasoning",
        "thinking_budget",
        "reasoning_format",
        "include",
    ] {
        assert!(
            body.get(key).is_none(),
            "native option leaked: {key}: {body}"
        );
    }
}

#[tokio::test]
async fn compatibility_answer_uses_one_nonstreaming_user_envelope_and_retains_history() {
    for provider in [
        "openai-chat",
        "openai-responses",
        "anthropic",
        "request",
        "curl",
        "curl-responses",
        "openai-full-endpoint",
    ] {
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            provider,
            "{\"answer\":\"Public final 中文😀\"}",
            false,
        ))])
        .await;
        let mut selected = model(provider, &gateway);
        selected["thinking"] = json!({"type":"enabled","budget_tokens":1024});
        selected["reasoning_effort"] = json!("high");
        selected["extra_body"] = json!({"reasoning":{"effort":"high"},"stream_options":{"include_usage":true},"tool_choice":"required"});
        let messages = vec![
            json!({"role":"system","content":"Keep workspace rules."}),
            json!({"role":"assistant","content":"","tool_calls":[{"id":"earlier-call","type":"function","function":{"name":"file_ops","arguments":"{\"path\":\"probe.txt\",\"operation\":\"read\"}"}}]}),
            json!({"role":"tool","tool_call_id":"earlier-call","content":"real result history fixture"}),
            json!({"role":"user","content":"Return the public final."}),
        ];
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &selected,
            &settings(),
            &messages,
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        let requests = gateway.close().await;
        let turn = result.unwrap().unwrap();
        assert_eq!(turn.content, "Public final 中文😀", "{provider}");
        assert!(turn.tool_calls.is_empty());
        assert_metadata(&turn, provider);
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "POST");
        assert_eq!(
            requests[0].target,
            match provider {
                "anthropic" => "/v1/messages",
                "openai-responses" | "curl-responses" => "/v1/responses",
                _ => "/v1/chat/completions",
            }
        );
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(body["stream"], false);
        assert_no_native_options(&body);
        let rows = body
            .get("messages")
            .or_else(|| body.get("input"))
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["role"], "user");
        let text = rows[0]["content"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| rows[0]["content"][0]["text"].as_str().unwrap().into());
        let (_, context) = text.split_once("Context:\n").unwrap();
        let context: Value = serde_json::from_str(context).unwrap();
        assert_eq!(
            context["tools"][0]["parameters"],
            tools()[0]["function"]["parameters"]
        );
        assert_eq!(context["tools"][0]["description"], "Read a local fixture.");
        assert_eq!(
            context["conversation"][0]["content"],
            "Keep workspace rules."
        );
        assert_eq!(
            context["conversation"][1]["tool_calls"][0]["id"],
            "earlier-call"
        );
        assert_eq!(context["conversation"][2]["tool_call_id"], "earlier-call");
        assert_eq!(
            context["conversation"][2]["content"],
            "real result history fixture"
        );
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| event["type"] == "assistant.delta")
                .map(|event| event["text"].as_str().unwrap())
                .collect::<String>(),
            "Public final 中文😀"
        );
    }
}

#[tokio::test]
async fn compatibility_valid_calls_are_typed_and_fenced_whole_objects_remain_compatible() {
    for provider in ["openai-chat", "openai-responses", "anthropic"] {
        for fenced in [false, true] {
            let action = "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"}},{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"other.txt\"}}]}";
            let text = if fenced {
                format!("```json\n{action}\n```")
            } else {
                action.into()
            };
            let gateway =
                Gateway::start(vec![GatewayReply::Json(response(provider, &text, false))]).await;
            let result = bounded_chat(
                &model(provider, &gateway),
                &settings(),
                &[json!({"role":"user","content":"Read the fixtures."})],
                &tools(),
                &CancellationToken::new(),
                &Mutex::new(Vec::new()),
            )
            .await;
            assert_eq!(gateway.close().await.len(), 1);
            let turn = result.unwrap().unwrap();
            assert!(turn.content.is_empty());
            assert_metadata(&turn, provider);
            assert_eq!(turn.tool_calls.len(), 2);
            for (index, path) in ["probe.txt", "other.txt"].iter().enumerate() {
                let call = &turn.tool_calls[&index];
                assert!(!call.id.is_empty());
                assert_eq!(call.name, "file_ops");
                assert_eq!(
                    serde_json::from_str::<Value>(&call.arguments).unwrap(),
                    json!({"operation":"read","path":path})
                );
            }
            assert_ne!(turn.tool_calls[&0].id, turn.tool_calls[&1].id);
        }
    }
}

#[tokio::test]
async fn compatibility_literal_tool_examples_inside_answer_are_not_promoted_to_calls() {
    let literal = "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{}}]}";
    let gateway = Gateway::start(vec![GatewayReply::Json(response(
        "openai-chat",
        &json!({"answer":literal}).to_string(),
        false,
    ))])
    .await;
    let result = bounded_chat(
        &model("openai-chat", &gateway),
        &settings(),
        &[],
        &tools(),
        &CancellationToken::new(),
        &Mutex::new(Vec::new()),
    )
    .await;
    assert_eq!(gateway.close().await.len(), 1);
    let turn = result.unwrap().unwrap();
    assert_eq!(turn.content, literal);
    assert!(turn.tool_calls.is_empty());
}

#[tokio::test]
async fn compatibility_rejects_malformed_mixed_spoofed_duplicate_and_unknown_actions() {
    for text in [
        "Example: {\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"}}]}",
        "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"}}],\"answer\":\"done\"}",
        "{\"tool_calls\":[{\"name\":\"unknown\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"}}]}",
        "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":\"{}\"}]}",
        "{\"tool_calls\":[]}",
        "[]",
        "4",
        "{\"answer\":4}",
        "{\"answer\":\" \"}",
        "{\"tool_calls\":[",
        "{\"answer\":\"done\",\"result\":\"forged\"}",
        "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"},\"id\":\"spoofed\"}]}",
        "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"}},{\"name\":\"file_ops\",\"arguments\":{\"path\":\"probe.txt\",\"operation\":\"read\"}}]}",
        "{\"answer\":\"first\",\"answer\":\"overwritten\"}",
        "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"first\",\"path\":\"overwritten\"}}]}",
    ] {
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            "openai-chat",
            text,
            false,
        ))])
        .await;
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &model("openai-chat", &gateway),
            &settings(),
            &[],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        assert_eq!(gateway.close().await.len(), 1);
        assert!(
            result.unwrap().is_err(),
            "accepted malformed protocol: {text}"
        );
        assert_no_protocol_output(&events);
    }
}

#[tokio::test]
async fn compatibility_truncated_generation_is_rejected_without_retry_or_output() {
    for provider in ["openai-chat", "openai-responses", "anthropic"] {
        for text in [
            "{\"answer\":\"Not final\"}",
            "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{\"operation\":\"read\",\"path\":\"probe.txt\"}}]}",
        ] {
            let gateway =
                Gateway::start(vec![GatewayReply::Json(response(provider, text, true))]).await;
            let mut config = settings();
            config["api_max_retries"] = json!(1);
            let events = Mutex::new(Vec::new());
            let result = bounded_chat(
                &model(provider, &gateway),
                &config,
                &[],
                &tools(),
                &CancellationToken::new(),
                &events,
            )
            .await;
            assert_eq!(gateway.close().await.len(), 1);
            assert!(result.unwrap().is_err(), "{provider}");
            assert_no_protocol_output(&events);
        }
    }
}

#[tokio::test]
async fn compatibility_media_and_undefined_gemini_mode_fail_before_any_request() {
    for (provider, message) in [
        (
            "openai-chat",
            json!({"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}]}),
        ),
        (
            "openai-chat",
            json!({"role":"user","content":[{"type":"input_audio","input_audio":{"data":"AAAA","format":"wav"}}]}),
        ),
        (
            "openai-chat",
            json!({"role":"user","content":[{"type":"video_url","video_url":{"url":"https://example.invalid/video.mp4"}}]}),
        ),
        (
            "gemini",
            json!({"role":"user","content":"No Gemini compatibility contract."}),
        ),
    ] {
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            provider,
            "{\"answer\":\"must not post\"}",
            false,
        ))])
        .await;
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &model(provider, &gateway),
            &settings(),
            &[message],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        let requests = gateway.close().await;
        assert!(requests.is_empty(), "{provider} posted unsupported content");
        let error = result.unwrap().unwrap_err().to_string().to_lowercase();
        assert!(
            error.contains("text only") || error.contains("gemini"),
            "{error}"
        );
        assert_no_protocol_output(&events);
    }
}

#[tokio::test]
async fn compatibility_accepted_disconnect_timeout_partial_and_server_error_never_replay() {
    for reply in [
        GatewayReply::Disconnect,
        GatewayReply::Hold,
        GatewayReply::Partial,
        GatewayReply::Status(
            503,
            json!({"error":"upstream outcome unknown after accepted body"}),
        ),
    ] {
        let gateway = Gateway::start(vec![
            reply,
            GatewayReply::Json(response(
                "openai-chat",
                "{\"answer\":\"forbidden replay\"}",
                false,
            )),
        ])
        .await;
        let mut selected = model("openai-chat", &gateway);
        selected["request_timeout"] = json!(1);
        let mut config = settings();
        config["api_max_retries"] = json!(1);
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &selected,
            &config,
            &[json!({"role":"user","content":"Do not replay accepted delivery."})],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        let requests = gateway.close().await;
        assert!(result.unwrap().is_err());
        assert_eq!(requests.len(), 1, "accepted body was replayed");
        assert_no_protocol_output(&events);
    }
}

#[tokio::test]
async fn compatibility_cancellation_after_body_acceptance_ends_once_without_replay() {
    let gateway = Gateway::start(vec![
        GatewayReply::Hold,
        GatewayReply::Json(response(
            "openai-chat",
            "{\"answer\":\"forbidden replay\"}",
            false,
        )),
    ])
    .await;
    let mut accepted = gateway.accepted.clone();
    let mut config = settings();
    config["api_max_retries"] = json!(1);
    let cancel = CancellationToken::new();
    let events = Mutex::new(Vec::new());
    let selected = model("openai-chat", &gateway);
    let definitions = tools();
    let cancellation = async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while *accepted.borrow() == 0 {
                accepted.changed().await.unwrap();
            }
            cancel.cancel();
        })
        .await
    };
    let (result, cancelled) = tokio::join!(
        bounded_chat(&selected, &config, &[], &definitions, &cancel, &events),
        cancellation
    );
    let requests = gateway.close().await;
    cancelled.unwrap();
    assert!(
        result
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert_eq!(requests.len(), 1);
    assert_no_protocol_output(&events);
}

#[tokio::test]
async fn compatibility_definite_complete_429_retries_with_identical_body_and_finite_budget() {
    for exhausted in [false, true] {
        let gateway = Gateway::start(vec![
            GatewayReply::Status(429, json!({"error":"rate limited"})),
            if exhausted {
                GatewayReply::Status(429, json!({"error":"still rate limited"}))
            } else {
                GatewayReply::Json(response("openai-chat", "{\"answer\":\"complete\"}", false))
            },
        ])
        .await;
        let mut config = settings();
        config["api_max_retries"] = json!(1);
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &model("openai-chat", &gateway),
            &config,
            &[json!({"role":"user","content":"Keep exactly this body."})],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        let requests = gateway.close().await;
        let result = result.unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0], requests[1]);
        assert_eq!(result.is_err(), exhausted);
        if !exhausted {
            assert_eq!(result.unwrap().content, "complete");
        }
        let events = events.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| event["type"] == "model.retry" && event["attempt"] == 1)
                .count(),
            1
        );
        assert!(
            !events
                .iter()
                .any(|event| event["type"] == "model.compatibility_retry")
        );
    }
}

#[tokio::test]
async fn compatibility_custom_reasoning_is_removed_without_adaptive_replay() {
    for provider in ["openai-chat", "openai-responses", "anthropic"] {
        let gateway = Gateway::start(vec![
            GatewayReply::Status(400, json!({"error":"unsupported thinking parameters"})),
            GatewayReply::Json(response(
                provider,
                "{\"answer\":\"forbidden adaptive replay\"}",
                false,
            )),
        ])
        .await;
        let mut selected = model(provider, &gateway);
        selected["model_source"] = json!("custom");
        selected["custom_provider_id"] = json!(format!("compat-{}", uuid::Uuid::new_v4()));
        selected["reasoning_effort"] = json!("high");
        selected["thinking"] = json!({"type":"enabled","budget_tokens":1024});
        selected["extra_body"] = json!({"chat_template_kwargs":{"enable_thinking":true,"clear_thinking":false},"enable_thinking":true,"include_reasoning":true,"thinking_budget":1024,"reasoning_format":"parsed","reasoning":{"effort":"high"},"include":["reasoning.encrypted_content"]});
        let mut config = settings();
        config["api_max_retries"] = json!(1);
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &selected,
            &config,
            &[],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        let requests = gateway.close().await;
        assert!(result.unwrap().is_err());
        assert_eq!(
            requests.len(),
            1,
            "{provider}: adaptive compatibility replay"
        );
        assert_no_native_options(&serde_json::from_slice::<Value>(&requests[0].body).unwrap());
        assert_no_protocol_output(&events);
    }
}

#[tokio::test]
async fn compatibility_off_keeps_native_text_and_calls_across_transports_by_default() {
    for provider in ["openai-chat", "openai-responses", "anthropic"] {
        for explicit in [false, true] {
            for native_call in [false, true] {
                let text = "{\"tool_calls\":[{\"name\":\"file_ops\",\"arguments\":{}}]}";
                let mut reply = response(provider, text, false);
                if native_call {
                    let args = json!({"operation":"read","path":"probe.txt"});
                    match provider {
                        "anthropic" => {
                            reply["content"] = json!([{"type":"tool_use","id":"native-request","name":"file_ops","input":args}]);
                            reply["stop_reason"] = json!("tool_use");
                        }
                        "openai-responses" => {
                            reply["output"] = json!([{"type":"function_call","call_id":"native-request","name":"file_ops","arguments":args.to_string()}])
                        }
                        _ => {
                            reply["choices"][0]["message"] = json!({"role":"assistant","content":"","tool_calls":[{"id":"native-request","type":"function","function":{"name":"file_ops","arguments":args.to_string()}}]});
                            reply["choices"][0]["finish_reason"] = json!("tool_calls");
                        }
                    }
                }
                let gateway = Gateway::start(vec![GatewayReply::Json(reply)]).await;
                let mut config = json!({"stream_responses":false,"api_max_retries":0});
                if explicit {
                    config["api_compatibility"] = json!(false);
                }
                let result = bounded_chat(
                    &model(provider, &gateway),
                    &config,
                    &[json!({"role":"user","content":"Show an example or a native action."})],
                    &tools(),
                    &CancellationToken::new(),
                    &Mutex::new(Vec::new()),
                )
                .await;
                let requests = gateway.close().await;
                assert_eq!(requests.len(), 1);
                let turn = result.unwrap().unwrap();
                if native_call {
                    assert!(turn.content.is_empty());
                    assert_eq!(turn.tool_calls.len(), 1);
                    assert_eq!(turn.tool_calls[&0].id, "native-request");
                    assert_eq!(turn.tool_calls[&0].name, "file_ops");
                    assert_eq!(
                        serde_json::from_str::<Value>(&turn.tool_calls[&0].arguments).unwrap(),
                        json!({"operation":"read","path":"probe.txt"})
                    );
                } else {
                    assert_eq!(turn.content, text);
                    assert!(turn.tool_calls.is_empty());
                }
                let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
                assert!(body["tools"].as_array().unwrap().iter().any(
                    |tool| tool["function"]["name"] == "file_ops" || tool["name"] == "file_ops"
                ));
                let content =
                    &body.get("messages").or_else(|| body.get("input")).unwrap()[0]["content"];
                let text = content
                    .as_str()
                    .or_else(|| content[0]["text"].as_str())
                    .unwrap();
                assert_eq!(text, "Show an example or a native action.");
            }
        }
    }
}

#[tokio::test]
async fn compatibility_incomplete_429_bodies_never_authorize_replay() {
    let oversized = format!(
        "HTTP/1.1 429 Fixture\r\nContent-Length: 70000\r\nConnection: close\r\n\r\n{}",
        "x".repeat(70000)
    );
    for (bytes, hold) in [
        (b"HTTP/1.1 429 Fixture\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{}".to_vec(), false),
        (b"HTTP/1.1 429 Fixture\r\nContent-Length: 100\r\nConnection: close\r\n\r\n".to_vec(), true),
        (b"HTTP/1.1 429 Fixture\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nnot-a-chunk\r\n".to_vec(), false),
        (oversized.into_bytes(), false),
    ] {
        let gateway = Gateway::start(vec![GatewayReply::Raw { bytes, hold }, GatewayReply::Json(response("openai-chat", "{\"answer\":\"forbidden replay\"}", false))]).await;
        let mut selected = model("openai-chat", &gateway);
        selected["request_timeout"] = json!(1);
        let mut config = settings();
        config["api_max_retries"] = json!(1);
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(&selected, &config, &[], &tools(), &CancellationToken::new(), &events).await;
        let requests = gateway.close().await;
        assert!(result.unwrap().is_err(), "incomplete or oversized429 was accepted");
        assert_eq!(requests.len(), 1, "429 headers alone authorized replay");
        assert_no_protocol_output(&events);
    }
}

#[tokio::test]
async fn compatibility_cancellation_while_draining_429_is_terminal() {
    let gateway = Gateway::start(vec![
        GatewayReply::Raw {
            bytes: b"HTTP/1.1 429 Fixture\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{"
                .to_vec(),
            hold: true,
        },
        GatewayReply::Json(response(
            "openai-chat",
            "{\"answer\":\"forbidden replay\"}",
            false,
        )),
    ])
    .await;
    let mut accepted = gateway.accepted.clone();
    let cancel = CancellationToken::new();
    let mut config = settings();
    config["api_max_retries"] = json!(1);
    let selected = model("openai-chat", &gateway);
    let definitions = tools();
    let events = Mutex::new(Vec::new());
    let cancellation = async {
        tokio::time::timeout(Duration::from_secs(3), async {
            while *accepted.borrow() == 0 {
                accepted.changed().await.unwrap();
            }
            cancel.cancel();
        })
        .await
    };
    let (result, cancelled) = tokio::join!(
        bounded_chat(&selected, &config, &[], &definitions, &cancel, &events),
        cancellation
    );
    let requests = gateway.close().await;
    cancelled.unwrap();
    assert!(
        result
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert_eq!(requests.len(), 1);
    assert_no_protocol_output(&events);
}

#[tokio::test]
async fn compatibility_redirects_cannot_replay_a_post() {
    let gateway = Gateway::start(vec![GatewayReply::Raw { bytes:b"HTTP/1.1 307 Redirect\r\nLocation: /v1/chat/completions\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(), hold:false }, GatewayReply::Json(response("openai-chat", "{\"answer\":\"forbidden redirect\"}", false))]).await;
    let events = Mutex::new(Vec::new());
    let result = bounded_chat(
        &model("openai-chat", &gateway),
        &settings(),
        &[],
        &tools(),
        &CancellationToken::new(),
        &events,
    )
    .await;
    assert_eq!(gateway.close().await.len(), 1, "redirect replayed the POST");
    assert!(result.unwrap().is_err());
    assert_no_protocol_output(&events);
}

#[tokio::test]
async fn compatibility_validates_all_argument_schemas_before_returning_any_call() {
    for arguments in [
        json!({}),
        json!({"operation":4,"path":"probe.txt"}),
        json!({"operation":"read","path":"probe.txt","extra":true}),
    ] {
        let action = json!({"tool_calls":[{"name":"file_ops","arguments":{"operation":"read","path":"valid.txt"}},{"name":"file_ops","arguments":arguments}]}).to_string();
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            "openai-chat",
            &action,
            false,
        ))])
        .await;
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &model("openai-chat", &gateway),
            &settings(),
            &[],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        assert_eq!(gateway.close().await.len(), 1);
        assert!(
            result.unwrap().is_err(),
            "schema-invalid call batch was accepted"
        );
        assert_no_protocol_output(&events);
    }
    for external in [false, true] {
        let definitions = vec![
            json!({"type":"function","function":{"name":"inspect","parameters":{"type":"object","$defs":{"text":{"type":"string"}},"properties":{"value":{"$ref":if external {"https://example.invalid/forbidden.json"} else {"#/$defs/text"}},"$ref":{"type":"string"}},"required":["value","$ref"],"additionalProperties":false}}}),
        ];
        let action = json!({"tool_calls":[{"name":"inspect","arguments":{"value":"valid","$ref":"literal instance property"}}]}).to_string();
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            "openai-chat",
            &action,
            false,
        ))])
        .await;
        let result = bounded_chat(
            &model("openai-chat", &gateway),
            &settings(),
            &[],
            &definitions,
            &CancellationToken::new(),
            &Mutex::new(Vec::new()),
        )
        .await;
        assert_eq!(gateway.close().await.len(), 1);
        let result = result.unwrap();
        assert_eq!(
            result.is_err(),
            external,
            "local refs/literal properties must work; external refs must not resolve"
        );
        if !external {
            assert_eq!(result.unwrap().tool_calls[&0].name, "inspect");
        }
    }
}

#[tokio::test]
async fn compatibility_missing_unknown_and_native_call_completion_never_publish_protocol() {
    for provider in ["openai-chat", "openai-responses", "anthropic"] {
        for kind in ["missing", "unknown", "native"] {
            let mut reply = response(provider, "{\"answer\":\"must not publish\"}", false);
            match (provider, kind) {
                ("openai-responses", "missing") => { reply.as_object_mut().unwrap().remove("status"); }
                ("openai-responses", "unknown") => reply["status"] = json!("mystery"),
                ("openai-responses", _) => reply["output"].as_array_mut().unwrap().push(json!({"type":"function_call","call_id":"native","name":"file_ops","arguments":"{}"})),
                ("anthropic", "missing") => { reply.as_object_mut().unwrap().remove("stop_reason"); }
                ("anthropic", "unknown") => reply["stop_reason"] = json!("mystery"),
                ("anthropic", _) => reply["content"].as_array_mut().unwrap().push(json!({"type":"tool_use","id":"native","name":"file_ops","input":{}})),
                (_, "missing") => { reply["choices"][0].as_object_mut().unwrap().remove("finish_reason"); }
                (_, "unknown") => reply["choices"][0]["finish_reason"] = json!("mystery"),
                _ => reply["choices"][0]["message"]["tool_calls"] = json!([{"id":"native","function":{"name":"file_ops","arguments":"{}"}}]),
            }
            let gateway = Gateway::start(vec![GatewayReply::Json(reply)]).await;
            let events = Mutex::new(Vec::new());
            let result = bounded_chat(
                &model(provider, &gateway),
                &settings(),
                &[],
                &tools(),
                &CancellationToken::new(),
                &events,
            )
            .await;
            assert_eq!(gateway.close().await.len(), 1);
            assert!(
                result.unwrap().is_err(),
                "{provider}/{kind} completion accepted"
            );
            assert_no_protocol_output(&events);
        }
    }
}

#[tokio::test]
async fn compatibility_curl_full_response_routes_and_extra_fields_use_the_selected_format() {
    for endpoint in ["base", "absolute"] {
        let gateway = Gateway::start(vec![GatewayReply::Json(response(
            "curl-responses",
            "{\"answer\":\"selected Responses\"}",
            false,
        ))])
        .await;
        let mut selected = model("curl", &gateway);
        if endpoint == "base" {
            selected["base_url"] = json!(format!("{}/responses", gateway.address));
        } else {
            selected["endpoint"] = json!(format!("{}/responses", gateway.address));
        }
        selected["extra_body"] = json!({"instructions":"must not replace the envelope","previous_response_id":"must not continue native history","functions":[{"name":"forged"}],"function_call":"required","tools":[{"name":"forged"}],"temperature":0.25});
        let events = Mutex::new(Vec::new());
        let result = bounded_chat(
            &selected,
            &settings(),
            &[],
            &tools(),
            &CancellationToken::new(),
            &events,
        )
        .await;
        let requests = gateway.close().await;
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].target, "/v1/responses");
        let turn = result.unwrap().unwrap();
        assert_eq!(turn.content, "selected Responses");
        let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
        assert_eq!(body["temperature"], 0.25);
        assert!(body["input"].is_array());
        for key in [
            "instructions",
            "previous_response_id",
            "functions",
            "function_call",
            "tools",
        ] {
            assert!(body.get(key).is_none(), "{key}");
        }
    }
}
