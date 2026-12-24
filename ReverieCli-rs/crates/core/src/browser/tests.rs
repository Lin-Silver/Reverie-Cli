use super::*;
use crate::host::EventSink;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Barrier, Mutex, mpsc},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[test]
fn browser_failure_not_started_is_explicit_without_changing_wire_result() {
    let failure = BrowserFailure {
        code: FailureCode::AdapterRejected,
        delivery: Delivery::NotStarted,
    };
    assert_eq!(
        failure.to_string(),
        "Browser adapter rejected the requested operation. The browser action was not sent."
    );
    assert_eq!(
        serde_json::to_value(&failure).unwrap(),
        json!({"code":"adapter_rejected","delivery":"not_started"})
    );
    let completed = BrowserFailure {
        delivery: Delivery::Completed,
        ..failure
    };
    assert_eq!(
        completed.to_string(),
        "Browser adapter rejected the requested operation."
    );
    assert_eq!(
        serde_json::to_value(completed).unwrap(),
        json!({"code":"adapter_rejected","delivery":"completed"})
    );
}

#[test]
fn browser_failure_unknown_warns_against_automatic_retry_without_changing_wire_result() {
    let failure = BrowserFailure {
        code: FailureCode::AdapterRejected,
        delivery: Delivery::Unknown,
    };
    assert_eq!(
        failure.to_string(),
        concat!(
            "Browser adapter rejected the requested operation. ",
            "The browser action may already have been sent. ",
            "Check the page first; do not retry automatically."
        )
    );
    assert_eq!(
        serde_json::to_value(failure).unwrap(),
        json!({"code":"adapter_rejected","delivery":"unknown"})
    );
}

struct Fixture {
    _directory: tempfile::TempDir,
    runtime: BrowserRuntime,
    key: AdapterKey,
    scope: BrowserScope,
    profile: BrowserProfile,
}

fn descriptor() -> AdapterDescriptor {
    AdapterDescriptor {
        host_id: "fixture-host".into(),
        engine: "Rust test adapter".into(),
        engine_version: "fixture-1".into(),
        actions: ActionKind::ALL.to_vec(),
        profile_modes: vec![ProfileMode::Ephemeral],
    }
}

fn fixture() -> Fixture {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(".runtime/rust-3.0/browser-library-tests");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(root)
        .unwrap();
    let scope = BrowserScope::new(directory.path(), "fixture-session", "fixture-run").unwrap();
    let runtime = BrowserRuntime::new();
    let key = runtime.register_adapter(descriptor(), true).unwrap();
    Fixture {
        _directory: directory,
        runtime,
        key,
        scope,
        profile: BrowserProfile {
            mode: ProfileMode::Ephemeral,
            profile_id: "explicit-fixture-profile".into(),
        },
    }
}

fn rejected<T>(result: BrowserResult<T>) -> BrowserFailure {
    match result {
        Err(error) => error,
        Ok(_) => panic!("The browser boundary unexpectedly accepted the operation"),
    }
}

fn begin(fixture: &Fixture, action: BrowserAction) -> BrowserResult<PendingBrowserRequest> {
    fixture.runtime.begin_request(
        fixture.scope.clone(),
        fixture.profile.clone(),
        fixture.key.host().clone(),
        action,
    )
}

fn request(event: &Value) -> BrowserRequest {
    assert_eq!(event["type"], "browser.request");
    let mut body = event.as_object().unwrap().clone();
    body.remove("type");
    serde_json::from_value(Value::Object(body)).unwrap()
}

fn completion(request: &BrowserRequest, result: AdapterResult) -> BrowserCompletion {
    BrowserCompletion {
        protocol: BROWSER_PROTOCOL.into(),
        request_id: request.request_id.clone(),
        host: request.host.clone(),
        scope: request.scope.clone(),
        profile: request.profile.clone(),
        outcome: AdapterOutcome::Completed { result },
    }
}

fn tab(revision: u64) -> BrowserTab {
    BrowserTab {
        tab_id: "fixture-tab".into(),
        revision,
        url: "https://example.test/start".into(),
        title: "Fixture page".into(),
    }
}

fn observation(tab: BrowserTab) -> AdapterResult {
    AdapterResult::Observed {
        observation: PageObservation {
            tab,
            viewport: Viewport {
                width: 800.0,
                height: 600.0,
                device_scale_factor: 1.25,
            },
            elements: vec![
                BrowserElement {
                    element_id: "input-1".into(),
                    frame_id: "frame-1".into(),
                    role: "textbox".into(),
                    name: "Input".into(),
                    text: String::new(),
                    editable: true,
                    origin: None,
                    upload_directory: None,
                    post_download_url: None,
                    bounds: Rectangle {
                        x: 10.0,
                        y: 20.0,
                        width: 120.0,
                        height: 30.0,
                    },
                },
                BrowserElement {
                    element_id: "button-1".into(),
                    frame_id: "frame-1".into(),
                    role: "button".into(),
                    name: "Submit".into(),
                    text: "Submit".into(),
                    editable: false,
                    origin: None,
                    upload_directory: None,
                    post_download_url: Some("https://example.test/export".into()),
                    bounds: Rectangle {
                        x: 140.0,
                        y: 20.0,
                        width: 80.0,
                        height: 30.0,
                    },
                },
            ],
            screenshot: Some(ScreenshotRef {
                image_id: "fixture-image".into(),
                returned_width: 400,
                returned_height: 300,
                capture: Rectangle {
                    x: 0.0,
                    y: 0.0,
                    width: 800.0,
                    height: 600.0,
                },
            }),
        },
    }
}

async fn perform(fixture: &Fixture, action: BrowserAction, result: AdapterResult) -> BrowserReply {
    let pending = begin(fixture, action).unwrap();
    let runtime = fixture.runtime.clone();
    let key = fixture.key.clone();
    let sink: EventSink = Arc::new(move |event| {
        if event["type"] == "browser.request" {
            runtime
                .complete(&key, completion(&request(&event), result.clone()))
                .unwrap();
        }
    });
    let reply = pending
        .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(reply.delivery, Delivery::Completed);
    reply
}

async fn open(fixture: &Fixture) {
    perform(
        fixture,
        BrowserAction::Open {
            url: tab(1).url.clone(),
        },
        AdapterResult::Opened { tab: tab(1) },
    )
    .await;
}

async fn observe(fixture: &Fixture, record: BrowserTab) -> BrowserTarget {
    perform(
        fixture,
        BrowserAction::Observe {
            tab_id: record.tab_id.clone(),
        },
        observation(record),
    )
    .await
    .target()
    .unwrap()
}

fn trace_sink(trace: &Arc<Mutex<Vec<Value>>>) -> EventSink {
    let trace = trace.clone();
    Arc::new(move |event| trace.lock().unwrap().push(event))
}

fn trace_events(trace: &Arc<Mutex<Vec<Value>>>) -> Vec<Value> {
    trace.lock().unwrap().clone()
}

#[test]
fn registration_and_json_boundaries_are_explicit() {
    let runtime = BrowserRuntime::new();
    assert_eq!(
        rejected(runtime.register_adapter(descriptor(), false)).code,
        FailureCode::NotTrusted
    );
    assert!(runtime.adapters().unwrap().is_empty());
    let key = runtime.register_adapter(descriptor(), true).unwrap();
    let public = serde_json::to_string(&runtime.adapters().unwrap()).unwrap();
    assert!(!public.contains(key.private_token()));
    assert!(!format!("{key:?}").contains(key.private_token()));
    assert_eq!(
        rejected(runtime.authenticate_adapter(key.host(), "wrong-token")).code,
        FailureCode::WrongHost
    );
    assert!(
        serde_json::from_value::<BrowserProfile>(json!({"profile_id":"missing-mode"})).is_err()
    );
    assert!(
        serde_json::from_value::<BrowserAction>(
            json!({"action":"cdp","command":"Runtime.evaluate"})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<BrowserAction>(
            json!({"action":"open","url":"https://example.test","script":"arbitrary"})
        )
        .is_err()
    );
    assert!(serde_json::from_value::<BrowserKey>(json!("F12")).is_err());

    let fixture = fixture();
    let persistent = BrowserProfile {
        mode: ProfileMode::Persistent,
        profile_id: "explicit-persistent".into(),
    };
    assert_eq!(
        rejected(fixture.runtime.begin_request(
            fixture.scope.clone(),
            persistent,
            fixture.key.host().clone(),
            BrowserAction::List
        ))
        .code,
        FailureCode::InvalidRequest
    );
    for url in [
        "javascript:alert(1)",
        "file:///private",
        "data:text/html,x",
        "about:config",
        "https://user:fixture-secret@example.test/",
    ] {
        let error = rejected(begin(&fixture, BrowserAction::Open { url: url.into() }));
        assert_eq!(error.delivery, Delivery::NotStarted);
        assert!(!error.to_string().contains("fixture-secret"));
    }
}

#[tokio::test]
async fn finite_actions_use_owned_observations() {
    let fixture = fixture();
    open(&fixture).await;
    let mut record = tab(1);
    let listed = perform(
        &fixture,
        BrowserAction::List,
        AdapterResult::Listed {
            tabs: vec![record.clone()],
        },
    )
    .await;
    assert!(matches!(listed.result, AdapterResult::Listed { .. }));
    let target = observe(&fixture, record.clone()).await;
    let click = BrowserAction::Click {
        target: target.clone(),
        element_id: "button-1".into(),
    };
    record.revision += 1;
    perform(
        &fixture,
        click,
        AdapterResult::Changed {
            tab: record.clone(),
        },
    )
    .await;
    assert_eq!(
        rejected(begin(
            &fixture,
            BrowserAction::Click {
                target,
                element_id: "button-1".into()
            }
        ))
        .code,
        FailureCode::StaleObservation
    );

    let target = observe(&fixture, record.clone()).await;
    assert_eq!(
        rejected(begin(
            &fixture,
            BrowserAction::Type {
                target: target.clone(),
                element_id: "button-1".into(),
                text: "text".into(),
                replace: true
            }
        ))
        .code,
        FailureCode::InvalidRequest
    );
    let action = BrowserAction::Type {
        target,
        element_id: "input-1".into(),
        text: "Hello 世界".into(),
        replace: true,
    };
    record.revision += 1;
    perform(
        &fixture,
        action,
        AdapterResult::Changed {
            tab: record.clone(),
        },
    )
    .await;

    let target = observe(&fixture, record.clone()).await;
    let action = BrowserAction::Scroll {
        target,
        element_id: None,
        delta_x: 10,
        delta_y: 80,
    };
    record.revision += 1;
    perform(
        &fixture,
        action,
        AdapterResult::Changed {
            tab: record.clone(),
        },
    )
    .await;
    let target = observe(&fixture, record.clone()).await;
    let action = BrowserAction::Key {
        target,
        key: BrowserKey::ArrowDown,
        shift: false,
    };
    record.revision += 1;
    perform(
        &fixture,
        action,
        AdapterResult::Changed {
            tab: record.clone(),
        },
    )
    .await;
    let target = observe(&fixture, record.clone()).await;
    record.revision += 1;
    record.url = "https://example.test/next".into();
    perform(
        &fixture,
        BrowserAction::Navigate {
            target,
            url: record.url.clone(),
        },
        AdapterResult::Changed {
            tab: record.clone(),
        },
    )
    .await;
    for action in ["back", "forward", "reload"] {
        let target = observe(&fixture, record.clone()).await;
        let action: BrowserAction =
            serde_json::from_value(json!({ "action": action, "target": target })).unwrap();
        record.revision += 1;
        perform(
            &fixture,
            action.clone(),
            AdapterResult::Changed {
                tab: record.clone(),
            },
        )
        .await;
        assert_eq!(
            rejected(begin(&fixture, action)).code,
            FailureCode::StaleObservation
        );
    }
    let target = observe(&fixture, record).await;
    perform(
        &fixture,
        BrowserAction::Close { target },
        AdapterResult::Closed {
            tab_id: "fixture-tab".into(),
        },
    )
    .await;
    assert_eq!(
        rejected(begin(
            &fixture,
            BrowserAction::Observe {
                tab_id: "fixture-tab".into()
            }
        ))
        .code,
        FailureCode::UnknownTab
    );
}

#[tokio::test]
async fn unsent_completion_and_pre_dispatch_cancellation_do_not_emit() {
    let fixture = fixture();
    let pending = begin(
        &fixture,
        BrowserAction::Open {
            url: "about:blank".into(),
        },
    )
    .unwrap();
    let unsolicited = BrowserCompletion {
        protocol: BROWSER_PROTOCOL.into(),
        request_id: pending.request_id().into(),
        host: fixture.key.host().clone(),
        scope: fixture.scope.clone(),
        profile: fixture.profile.clone(),
        outcome: AdapterOutcome::Completed {
            result: AdapterResult::Opened { tab: tab(1) },
        },
    };
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, unsolicited)).code,
        FailureCode::InvalidResult
    );
    let trace = Arc::new(Mutex::new(Vec::new()));
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = pending
        .wait(trace_sink(&trace), &cancel, Duration::from_secs(10))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        BrowserFailure {
            code: FailureCode::Cancelled,
            delivery: Delivery::NotStarted
        }
    );
    assert!(trace_events(&trace).is_empty());
    drop(begin(&fixture, BrowserAction::List).unwrap());
    drop(begin(&fixture, BrowserAction::List).unwrap());
}

#[tokio::test]
async fn invalid_completion_bindings_do_not_consume_the_waiter() {
    let fixture = fixture();
    let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
    let (sent, mut events) = tokio::sync::mpsc::unbounded_channel();
    let sink: EventSink = Arc::new(move |event| {
        let _ = sent.send(event);
    });
    let waiter = tokio::spawn(async move {
        pending
            .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
            .await
    });
    let request = request(
        &tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .unwrap(),
    );
    let valid = completion(&request, AdapterResult::Opened { tab: tab(1) });
    let mut bad = valid.clone();
    bad.request_id = "nonexistent-request".into();
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, bad)).code,
        FailureCode::UnknownRequest
    );
    let mut bad = valid.clone();
    bad.host.generation = "wrong-generation".into();
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, bad)).code,
        FailureCode::WrongHost
    );
    let mut bad = valid.clone();
    bad.scope.run_id = "other-run".into();
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, bad)).code,
        FailureCode::ScopeMismatch
    );
    let mut bad = valid.clone();
    bad.profile.profile_id = "other-profile".into();
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, bad)).code,
        FailureCode::ScopeMismatch
    );
    let bad = completion(&request, AdapterResult::Changed { tab: tab(1) });
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, bad)).code,
        FailureCode::InvalidResult
    );
    let mut raw = serde_json::to_value(&valid).unwrap();
    raw["arbitrary_command"] = json!("Runtime.evaluate");
    assert_eq!(
        rejected(fixture.runtime.complete_json(&fixture.key, raw)).code,
        FailureCode::InvalidResult
    );
    assert!(!waiter.is_finished());
    fixture
        .runtime
        .complete_json(&fixture.key, serde_json::to_value(&valid).unwrap())
        .unwrap();
    assert_eq!(waiter.await.unwrap().unwrap().delivery, Delivery::Completed);
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, valid)).code,
        FailureCode::UnknownRequest
    );
}

#[tokio::test]
async fn reentrant_cancellation_follows_the_request_and_rejects_late_completion() {
    let fixture = fixture();
    let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let runtime = fixture.runtime.clone();
    let key = fixture.key.clone();
    let recorder = trace.clone();
    let sink: EventSink = Arc::new(move |event| {
        if event["type"] == "browser.request" {
            let request = request(&event);
            runtime
                .cancel_request(&request.scope, &request.request_id)
                .unwrap();
            assert_eq!(
                rejected(runtime.complete(
                    &key,
                    completion(&request, AdapterResult::Opened { tab: tab(1) })
                ))
                .code,
                FailureCode::UnknownRequest
            );
            assert_eq!(
                rejected(runtime.begin_request(
                    request.scope.clone(),
                    request.profile.clone(),
                    request.host.clone(),
                    BrowserAction::List
                ))
                .code,
                FailureCode::Busy
            );
        }
        recorder.lock().unwrap().push(event);
    });
    let error = pending
        .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        BrowserFailure {
            code: FailureCode::Cancelled,
            delivery: Delivery::Unknown
        }
    );
    let events = trace_events(&trace);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["type"], "browser.request");
    assert_eq!(events[1]["type"], "browser.cancel");
    for field in ["request_id", "host", "scope", "profile"] {
        assert_eq!(events[0][field], events[1][field]);
    }
    assert_eq!(events[1]["delivery"], "unknown");
    assert!(
        !serde_json::to_string(&events)
            .unwrap()
            .contains(fixture.key.private_token())
    );
    drop(begin(&fixture, BrowserAction::List).unwrap());
}

#[test]
fn concurrent_cancellation_cannot_overtake_an_emitting_request() {
    let fixture = fixture();
    let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
    let request_id = pending.request_id().to_owned();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let sink: EventSink = {
        let entered = entered.clone();
        let release = release.clone();
        let recorder = trace.clone();
        Arc::new(move |event| {
            if event["type"] == "browser.request" {
                entered.wait();
                release.wait();
            }
            recorder.lock().unwrap().push(event);
        })
    };
    let waiter = std::thread::spawn(move || {
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(pending.wait(sink, &CancellationToken::new(), Duration::from_secs(10)))
    });
    entered.wait();
    let runtime = fixture.runtime.clone();
    let scope = fixture.scope.clone();
    let (done, result) = mpsc::channel();
    let canceller = std::thread::spawn(move || {
        let _ = done.send(runtime.cancel_request(&scope, &request_id));
    });
    let cancelled_before_release = result.recv_timeout(Duration::from_secs(2));
    let during_emit = trace_events(&trace);
    let blocked = rejected(begin(&fixture, BrowserAction::List));
    release.wait();
    let result = waiter.join().unwrap();
    canceller.join().unwrap();
    assert!(cancelled_before_release.unwrap().is_ok());
    assert!(during_emit.is_empty());
    assert_eq!(blocked.code, FailureCode::Busy);
    assert_eq!(result.unwrap_err().delivery, Delivery::Unknown);
    let events = trace_events(&trace);
    assert_eq!(
        events
            .iter()
            .map(|event| event["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["browser.request", "browser.cancel"]
    );
}

#[tokio::test]
async fn committed_completion_survives_a_later_cancel() {
    let fixture = fixture();
    let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
    let runtime = fixture.runtime.clone();
    let key = fixture.key.clone();
    let cancel = CancellationToken::new();
    let callback_cancel = cancel.clone();
    let sink: EventSink = Arc::new(move |event| {
        assert_eq!(event["type"], "browser.request");
        let request = request(&event);
        runtime
            .complete(
                &key,
                completion(&request, AdapterResult::Opened { tab: tab(1) }),
            )
            .unwrap();
        assert_eq!(
            rejected(runtime.cancel_request(&request.scope, &request.request_id)).code,
            FailureCode::UnknownRequest
        );
        callback_cancel.cancel();
    });
    assert_eq!(
        pending
            .wait(sink, &cancel, Duration::from_secs(10))
            .await
            .unwrap()
            .delivery,
        Delivery::Completed
    );
}

#[tokio::test]
async fn scope_disconnect_and_close_defer_cancellation_during_emission() {
    for code in [
        FailureCode::Cancelled,
        FailureCode::AdapterUnavailable,
        FailureCode::Closed,
    ] {
        let fixture = fixture();
        let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
        let trace = Arc::new(Mutex::new(Vec::new()));
        let runtime = fixture.runtime.clone();
        let key = fixture.key.clone();
        let scope = fixture.scope.clone();
        let recorder = trace.clone();
        let sink: EventSink = Arc::new(move |event| {
            if event["type"] == "browser.request" {
                match code {
                    FailureCode::Cancelled => {
                        assert_eq!(runtime.cancel_scope(&scope).unwrap(), 1);
                    }
                    FailureCode::AdapterUnavailable => runtime.unregister_adapter(&key).unwrap(),
                    FailureCode::Closed => runtime.close().unwrap(),
                    _ => unreachable!(),
                }
            }
            recorder.lock().unwrap().push(event);
        });
        let error = pending
            .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
            .await
            .unwrap_err();
        assert_eq!(
            error,
            BrowserFailure {
                code,
                delivery: Delivery::Unknown
            }
        );
        let events = trace_events(&trace);
        assert_eq!(
            events
                .iter()
                .map(|event| event["type"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["browser.request", "browser.cancel"]
        );
    }
}

#[tokio::test]
async fn transmitted_cancellation_timeout_and_drop_are_unknown_without_replay() {
    let fixture = fixture();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let pending = begin(&fixture, BrowserAction::List).unwrap();
    let error = pending
        .wait(
            trace_sink(&trace),
            &CancellationToken::new(),
            Duration::from_millis(1),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error,
        BrowserFailure {
            code: FailureCode::Timeout,
            delivery: Delivery::Unknown
        }
    );
    let events = trace_events(&trace);
    assert_eq!(events.len(), 2);
    let late = completion(&request(&events[0]), AdapterResult::Listed { tabs: vec![] });
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, late)).code,
        FailureCode::UnknownRequest
    );

    for abort in [false, true] {
        let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
        let (sent, mut entered) = tokio::sync::mpsc::unbounded_channel();
        let recorder = trace.clone();
        let sink: EventSink = Arc::new(move |event| {
            recorder.lock().unwrap().push(event.clone());
            let _ = sent.send(event);
        });
        let cancel = CancellationToken::new();
        let waiter_cancel = cancel.clone();
        let waiter = tokio::spawn(async move {
            pending
                .wait(sink, &waiter_cancel, Duration::from_secs(10))
                .await
        });
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), entered.recv())
                .await
                .unwrap()
                .unwrap()["type"],
            "browser.request"
        );
        if abort {
            waiter.abort();
            assert!(waiter.await.unwrap_err().is_cancelled());
        } else {
            cancel.cancel();
            assert_eq!(
                waiter.await.unwrap().unwrap_err(),
                BrowserFailure {
                    code: FailureCode::Cancelled,
                    delivery: Delivery::Unknown
                }
            );
        }
    }
    let events = trace_events(&trace);
    assert_eq!(events.len(), 6);
    for pair in events.chunks_exact(2) {
        assert_eq!(pair[0]["type"], "browser.request");
        assert_eq!(pair[1]["type"], "browser.cancel");
        assert_eq!(pair[0]["request_id"], pair[1]["request_id"]);
        assert_eq!(pair[1]["delivery"], "unknown");
    }
    assert_eq!(
        events
            .iter()
            .step_by(2)
            .map(|event| event["request_id"].as_str().unwrap())
            .collect::<HashSet<_>>()
            .len(),
        3
    );
    drop(begin(&fixture, BrowserAction::List).unwrap());
}

#[tokio::test]
async fn stale_observations_are_rechecked_at_dispatch_and_completion() {
    let fixture = fixture();
    open(&fixture).await;
    let target = observe(&fixture, tab(1)).await;
    fixture
        .runtime
        .invalidate_tab(
            &fixture.key,
            &fixture.scope,
            &fixture.profile,
            "fixture-tab",
            2,
        )
        .unwrap();
    assert_eq!(
        rejected(begin(
            &fixture,
            BrowserAction::Click {
                target,
                element_id: "button-1".into()
            }
        ))
        .code,
        FailureCode::StaleObservation
    );
    let target = observe(&fixture, tab(2)).await;
    let pending = begin(
        &fixture,
        BrowserAction::Click {
            target,
            element_id: "button-1".into(),
        },
    )
    .unwrap();
    fixture
        .runtime
        .invalidate_tab(
            &fixture.key,
            &fixture.scope,
            &fixture.profile,
            "fixture-tab",
            3,
        )
        .unwrap();
    let trace = Arc::new(Mutex::new(Vec::new()));
    assert_eq!(
        pending
            .wait(
                trace_sink(&trace),
                &CancellationToken::new(),
                Duration::from_secs(10)
            )
            .await
            .unwrap_err(),
        BrowserFailure {
            code: FailureCode::StaleObservation,
            delivery: Delivery::NotStarted
        }
    );
    assert!(trace_events(&trace).is_empty());

    let pending = begin(
        &fixture,
        BrowserAction::Observe {
            tab_id: "fixture-tab".into(),
        },
    )
    .unwrap();
    let runtime = fixture.runtime.clone();
    let key = fixture.key.clone();
    let sink: EventSink = Arc::new(move |event| {
        let request = request(&event);
        runtime
            .invalidate_tab(&key, &request.scope, &request.profile, "fixture-tab", 4)
            .unwrap();
        assert_eq!(
            rejected(runtime.complete(&key, completion(&request, observation(tab(3))))).code,
            FailureCode::StaleObservation
        );
        runtime
            .complete(&key, completion(&request, observation(tab(4))))
            .unwrap();
    });
    let reply = pending
        .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(reply.target().unwrap().revision, 4);
}

#[tokio::test]
async fn invalid_observation_and_cross_scope_tab_results_are_rejected() {
    let fixture = fixture();
    open(&fixture).await;
    let pending = begin(
        &fixture,
        BrowserAction::Observe {
            tab_id: "fixture-tab".into(),
        },
    )
    .unwrap();
    let runtime = fixture.runtime.clone();
    let key = fixture.key.clone();
    let sink: EventSink = Arc::new(move |event| {
        let request = request(&event);
        let mut invalid = observation(tab(1));
        if let AdapterResult::Observed { observation } = &mut invalid {
            observation.elements.push(observation.elements[0].clone());
        }
        assert_eq!(
            rejected(runtime.complete(&key, completion(&request, invalid))).code,
            FailureCode::InvalidResult
        );
        let mut invalid = observation(tab(1));
        if let AdapterResult::Observed { observation } = &mut invalid {
            observation.screenshot.as_mut().unwrap().capture.width = 900.0;
        }
        assert_eq!(
            rejected(runtime.complete(&key, completion(&request, invalid))).code,
            FailureCode::InvalidResult
        );
        runtime
            .complete(&key, completion(&request, observation(tab(1))))
            .unwrap();
    });
    pending
        .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
        .await
        .unwrap();
    let mut other_scope = fixture.scope.clone();
    other_scope.run_id = "other-run".into();
    let pending = fixture
        .runtime
        .begin_request(
            other_scope,
            fixture.profile.clone(),
            fixture.key.host().clone(),
            BrowserAction::List,
        )
        .unwrap();
    let runtime = fixture.runtime.clone();
    let key = fixture.key.clone();
    let sink: EventSink = Arc::new(move |event| {
        let request = request(&event);
        assert_eq!(
            rejected(runtime.complete(
                &key,
                completion(&request, AdapterResult::Listed { tabs: vec![tab(1)] })
            ))
            .code,
            FailureCode::ScopeMismatch
        );
        runtime
            .complete(
                &key,
                completion(&request, AdapterResult::Listed { tabs: vec![] }),
            )
            .unwrap();
    });
    pending
        .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
        .await
        .unwrap();
    observe(&fixture, tab(1)).await;
}

#[tokio::test]
async fn emitter_panic_releases_the_pending_scope_without_reentering_the_sink() {
    let fixture = fixture();
    let pending = begin(&fixture, BrowserAction::Open { url: tab(1).url }).unwrap();
    let trace = Arc::new(Mutex::new(Vec::new()));
    let recorder = trace.clone();
    let sink: EventSink = Arc::new(move |event| {
        recorder.lock().unwrap().push(event);
        panic!("Fixture emitter failure");
    });
    let waiter = tokio::spawn(async move {
        pending
            .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
            .await
    });
    assert!(waiter.await.unwrap_err().is_panic());
    assert_eq!(trace_events(&trace).len(), 1);
    drop(begin(&fixture, BrowserAction::List).unwrap());
}

#[test]
fn adapter_generation_changes_retire_old_credentials() {
    let fixture = fixture();
    fixture.runtime.unregister_adapter(&fixture.key).unwrap();
    let replacement = fixture
        .runtime
        .register_adapter(descriptor(), true)
        .unwrap();
    assert_ne!(fixture.key.host().generation, replacement.host().generation);
    assert_eq!(
        rejected(
            fixture
                .runtime
                .authenticate_adapter(fixture.key.host(), fixture.key.private_token())
        )
        .code,
        FailureCode::WrongHost
    );
    assert_eq!(
        rejected(begin(&fixture, BrowserAction::List)).code,
        FailureCode::WrongHost
    );
    let kinds = fixture.runtime.adapters().unwrap()[0]
        .descriptor
        .actions
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    assert_eq!(kinds.len(), ActionKind::ALL.len());
}

#[tokio::test]
async fn adapter_replacement_rejects_late_reply_without_resolving_fresh_request() {
    let mut fixture = fixture();
    let (old_sink, mut old_events) = tokio::sync::mpsc::unbounded_channel();
    let old_pending = begin(&fixture, BrowserAction::List).unwrap();
    let old_waiter = tokio::spawn(async move {
        old_pending
            .wait(
                Arc::new(move |event| {
                    let _ = old_sink.send(event);
                }),
                &CancellationToken::new(),
                Duration::from_secs(10),
            )
            .await
    });
    let old_request = request(
        &tokio::time::timeout(Duration::from_secs(5), old_events.recv())
            .await
            .unwrap()
            .unwrap(),
    );
    let late = completion(&old_request, AdapterResult::Listed { tabs: vec![tab(1)] });
    let retired = fixture.key.clone();
    fixture.runtime.unregister_adapter(&retired).unwrap();
    let cancel = old_events.try_recv().unwrap();
    assert_eq!(cancel["type"], "browser.cancel");
    assert_eq!(cancel["request_id"], old_request.request_id);
    assert_eq!(cancel["delivery"], "unknown");
    assert!(old_events.try_recv().is_err());
    assert_eq!(
        old_waiter.await.unwrap().unwrap_err(),
        BrowserFailure {
            code: FailureCode::AdapterUnavailable,
            delivery: Delivery::Unknown,
        }
    );

    fixture.key = fixture
        .runtime
        .register_adapter(descriptor(), true)
        .unwrap();
    assert_eq!(retired.host().host_id, fixture.key.host().host_id);
    assert_ne!(retired.host().generation, fixture.key.host().generation);
    let (new_sink, mut new_events) = tokio::sync::mpsc::unbounded_channel();
    let fresh_pending = begin(&fixture, BrowserAction::List).unwrap();
    let fresh_waiter = tokio::spawn(async move {
        fresh_pending
            .wait(
                Arc::new(move |event| {
                    let _ = new_sink.send(event);
                }),
                &CancellationToken::new(),
                Duration::from_secs(10),
            )
            .await
    });
    let fresh_request = request(
        &tokio::time::timeout(Duration::from_secs(5), new_events.recv())
            .await
            .unwrap()
            .unwrap(),
    );
    assert_eq!(&fresh_request.host, fixture.key.host());
    assert_ne!(fresh_request.request_id, old_request.request_id);
    for key in [&retired, &fixture.key] {
        assert_eq!(
            rejected(fixture.runtime.complete(key, late.clone())),
            BrowserFailure {
                code: FailureCode::WrongHost,
                delivery: Delivery::NotStarted,
            }
        );
    }
    // Even a new-generation envelope cannot settle the retired request ID.
    let mut late = late;
    late.host = fresh_request.host.clone();
    assert_eq!(
        rejected(fixture.runtime.complete(&fixture.key, late)),
        BrowserFailure {
            code: FailureCode::UnknownRequest,
            delivery: Delivery::NotStarted,
        }
    );
    assert!(!fresh_waiter.is_finished());
    fixture
        .runtime
        .complete(
            &fixture.key,
            completion(&fresh_request, AdapterResult::Listed { tabs: vec![] }),
        )
        .unwrap();
    let fresh_reply = fresh_waiter.await.unwrap().unwrap();
    assert_eq!(fresh_reply.delivery, Delivery::Completed);
    assert_eq!(fresh_reply.request_id, fresh_request.request_id);
    assert!(matches!(fresh_reply.result, AdapterResult::Listed { tabs } if tabs.is_empty()));
    assert!(new_events.try_recv().is_err());
    assert_eq!(
        rejected(begin(
            &fixture,
            BrowserAction::Observe {
                tab_id: tab(1).tab_id
            }
        ))
        .code,
        FailureCode::UnknownTab,
    );
}

#[tokio::test]
async fn adapter_replacement_list_never_restores_old_owner_or_observation() {
    let mut fixture = fixture();
    open(&fixture).await;
    let retired = observe(&fixture, tab(1)).await;
    let click = |target| BrowserAction::Click {
        target,
        element_id: "button-1".into(),
    };
    let former_scope = fixture.scope.clone();

    fixture.runtime.unregister_adapter(&fixture.key).unwrap();
    fixture.key = fixture
        .runtime
        .register_adapter(descriptor(), true)
        .unwrap();
    fixture.scope.run_id = "new-fixture-run".into();
    assert_eq!(
        rejected(begin(&fixture, click(retired.clone()))).code,
        FailureCode::UnknownTab,
    );
    // A fresh list may contain an identical tab ID and revision, but no observation.
    perform(
        &fixture,
        BrowserAction::List,
        AdapterResult::Listed { tabs: vec![tab(1)] },
    )
    .await;
    assert_eq!(
        rejected(begin(&fixture, click(retired.clone()))),
        BrowserFailure {
            code: FailureCode::StaleObservation,
            delivery: Delivery::NotStarted,
        }
    );

    let current = observe(&fixture, tab(1)).await;
    assert_eq!(current.tab_id, retired.tab_id);
    assert_eq!(current.revision, retired.revision);
    assert_ne!(current.observation_id, retired.observation_id);
    assert_eq!(
        rejected(begin(&fixture, click(retired))).code,
        FailureCode::StaleObservation,
    );
    assert_eq!(
        rejected(fixture.runtime.begin_request(
            former_scope,
            fixture.profile.clone(),
            fixture.key.host().clone(),
            click(current.clone()),
        )),
        BrowserFailure {
            code: FailureCode::ScopeMismatch,
            delivery: Delivery::NotStarted,
        }
    );
    perform(
        &fixture,
        click(current),
        AdapterResult::Changed { tab: tab(2) },
    )
    .await;
}

#[test]
fn generated_types_follow_the_serialized_contract_without_credentials() {
    let definitions = typescript_types();
    assert_eq!(
        definitions
            .lines()
            .filter(|line| line.starts_with("export "))
            .count(),
        24
    );
    assert!(definitions.contains("export type BrowserAction"));
    assert!(definitions.contains("export type BrowserCompletion"));
    assert!(definitions.contains("\"not_started\""));
    assert!(definitions.contains("\"page_up\""));
    assert_eq!(definitions.matches("revision: number").count(), 2);
    assert!(!definitions.contains("bigint"));
    assert!(!definitions.contains("AdapterKey"));
    assert!(!definitions.contains("token:"));
    assert_eq!(
        serde_json::to_value(Delivery::NotStarted).unwrap(),
        json!("not_started")
    );
    assert_eq!(
        serde_json::to_value(ProfileMode::Ephemeral).unwrap(),
        json!("ephemeral")
    );
}

#[tokio::test]
async fn post_download_requires_adapter_opt_in_and_a_current_same_origin_target() {
    let current = fixture();
    open(&current).await;
    let target = observe(&current, tab(1)).await;
    let action = |target: BrowserTarget, element: &str, origin: &str, url: &str| {
        BrowserAction::DownloadPost {
            target,
            element_id: element.into(),
            origin: origin.into(),
            url: url.into(),
            path: "export.bin".into(),
        }
    };
    let origin = "https://example.test";
    let endpoint = "https://example.test/export";
    drop(
        begin(
            &current,
            action(target.clone(), "button-1", origin, endpoint),
        )
        .unwrap(),
    );
    for (element, form_origin, url) in [
        ("missing", origin, endpoint),
        ("button-1", origin, "https://example.test/changed"),
        ("input-1", origin, endpoint),
        ("button-1", origin, "https://foreign.test/export"),
        (
            "button-1",
            "https://foreign.test",
            "https://foreign.test/export",
        ),
        (
            "button-1",
            origin,
            "https://example.test/export?key=example",
        ),
    ] {
        assert_eq!(
            rejected(begin(
                &current,
                action(target.clone(), element, form_origin, url)
            ))
            .code,
            FailureCode::InvalidRequest
        );
    }
    let mut stale = target.clone();
    stale.revision += 1;
    assert_eq!(
        rejected(begin(&current, action(stale, "button-1", origin, endpoint))).code,
        FailureCode::StaleObservation
    );

    let mut legacy = fixture();
    legacy.runtime.unregister_adapter(&legacy.key).unwrap();
    let mut actions = descriptor();
    actions
        .actions
        .retain(|action| *action != ActionKind::DownloadPost);
    legacy.key = legacy.runtime.register_adapter(actions, true).unwrap();
    open(&legacy).await;
    let legacy_target = observe(&legacy, tab(1)).await;
    assert_eq!(
        rejected(begin(
            &legacy,
            action(legacy_target, "button-1", origin, endpoint)
        ))
        .code,
        FailureCode::InvalidRequest
    );
}

#[tokio::test]
async fn staged_upload_dispatch_preserves_approved_directory_kind_and_frame_origin() {
    for directory in [true, false] {
        let f = fixture();
        open(&f).await;
        let mut result = observation(tab(1));
        let AdapterResult::Observed { observation } = &mut result else {
            unreachable!()
        };
        let origin = "https://child.test";
        let input = &mut observation.elements[0];
        input.editable = false;
        input.origin = Some(origin.into());
        input.upload_directory = Some(directory);
        let target = perform(
            &f,
            BrowserAction::Observe {
                tab_id: tab(1).tab_id,
            },
            result,
        )
        .await
        .target()
        .unwrap();
        let action = |folder: bool, source: &str| BrowserAction::Upload {
            target: target.clone(),
            element_id: "input-1".into(),
            origin: source.into(),
            path: if folder { "payload/" } else { "payload" }.into(),
        };
        for wrong in [
            action(!directory, origin),
            action(directory, "https://example.test"),
        ] {
            assert_eq!(rejected(begin(&f, wrong)).code, FailureCode::InvalidRequest);
        }

        let pending = begin(&f, action(directory, origin)).unwrap();
        // transfer::prepare returns a private absolute PathBuf without a trailing slash.
        let staged = f._directory.path().join("payload");
        if directory {
            std::fs::create_dir(&staged).unwrap();
        } else {
            std::fs::write(&staged, b"fixture").unwrap();
        }
        pending
            .set_transfer_path(staged.to_str().unwrap().to_owned())
            .unwrap();
        let key = f.key.clone();
        let runtime = f.runtime.clone();
        let sink: EventSink = Arc::new(move |event| {
            let emitted = request(&event);
            let BrowserAction::Upload {
                path,
                origin: actual,
                ..
            } = &emitted.action
            else {
                panic!("Expected an upload")
            };
            assert_eq!(actual, origin);
            assert_eq!(path, staged.to_str().unwrap());
            assert_eq!(staged.is_dir(), directory);
            runtime
                .complete(
                    &key,
                    completion(&emitted, AdapterResult::Changed { tab: tab(2) }),
                )
                .unwrap();
        });
        let reply = pending
            .wait(sink, &CancellationToken::new(), Duration::from_secs(10))
            .await
            .unwrap();
        assert_eq!(reply.delivery, Delivery::Completed);
        assert_eq!(
            rejected(begin(&f, action(directory, origin))).code,
            FailureCode::StaleObservation
        );
    }
}
