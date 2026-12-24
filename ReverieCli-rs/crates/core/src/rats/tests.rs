use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

fn temp() -> tempfile::TempDir {
    let base =
        PathBuf::from(std::env::var_os("REVERIE_RATS_TEST_ROOT").expect("isolated test root"));
    fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}

fn envelope(id: &str, result: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"id": id, "protocol": PROTOCOL, "ok": true, "result": result, "result_sha256": sha(serde_json::to_string(result).unwrap().as_bytes())})).unwrap()
}

struct FixtureData {
    requests: Mutex<Vec<Value>>,
    definitions: Mutex<BTreeMap<String, Value>>,
    delay: AtomicU64,
    call_started: AtomicBool,
    active: AtomicUsize,
    peak: AtomicUsize,
    opens: AtomicUsize,
    closes: AtomicUsize,
    task_counter: AtomicUsize,
    fault: Mutex<Vec<(String, String)>>,
    service: String,
}

fn native_definition(name: &str, permission: &str) -> Value {
    json!({"name":name,"summary":format!("Native {name}"),"category":"fixture","permission":permission,"main_thread":false,"dry_run":true,"tags":["synthetic"],"request_schema":{"type":"object","properties":{"value":{"type":"integer"}},"additionalProperties":false},"response_schema":{"type":"object"}})
}

fn fixture_caps() -> Value {
    let roles = [
        "hello",
        "session.open",
        "session.close",
        "status",
        "catalog.index",
        "catalog.describe",
        "catalog.search",
        "tool.call",
        "task.status",
        "task.events",
        "task.cancel",
    ];
    let mut map = serde_json::Map::new();
    let mut rows = Vec::new();
    for role in roles {
        let op = if role == "hello" {
            "hello".to_owned()
        } else {
            format!("native/{role}")
        };
        map.insert(role.into(), json!(op));
        rows.push(json!({"role":role,"operation":op,"auth":if role=="hello"{"none"}else if role=="session.open"{"control"}else{"session"},"effects":if role=="tool.call"{"mutating"}else if ["session.open","session.close","task.cancel"].contains(&role){"idempotent"}else{"none"}}));
    }
    json!({"contract":"reverie.rtp.capabilities/1","protocol":PROTOCOL,"roles":map,"operations":rows,"auth_headers":{"control":"X-Fixture-Control","session":"X-Fixture-Session"},"permissions":[{"name":"read","tool_count":80},{"name":"run","tool_count":1}],"features":["catalog.progressive_disclosure","catalog.search","tool.dry_run","tool.idempotency","tool.deadline","task.events","task.cancel","audit.sha256","error.retry_semantics"],"constraints":["single_active_session"],"limits":{"describe_tools":8,"search_results":6,"task_events":7,"request_bytes":1048576,"request_id_bytes":128,"idempotency_key_bytes":16,"client_name_bytes":128,"deadline_ms":2000,"idempotency_wait_ms":15000,"concurrent_sessions":1},"errors":{"default":{"status":400,"retryable":false,"retry":"never","category":"request"},"codes":[{"code":"busy","retryable":true,"retry":"safe","status":503}]}})
}

fn serve(mut stream: TcpStream, data: &FixtureData) {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut received = Vec::new();
    let mut buf = [0; 8192];
    let (start, length) = loop {
        let n = match stream.read(&mut buf) {
            Ok(n) if n > 0 => n,
            _ => return,
        };
        received.extend_from_slice(&buf[..n]);
        if let Some(i) = received.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&received[..i]);
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap();
            break (i + 4, len);
        }
    };
    while received.len() < start + length {
        let n = match stream.read(&mut buf) {
            Ok(n) if n > 0 => n,
            _ => return,
        };
        received.extend_from_slice(&buf[..n]);
    }
    let req: Value = serde_json::from_slice(&received[start..start + length]).unwrap();
    let op = text(&req["op"]);
    let role = op.strip_prefix("native/").unwrap_or(op);
    let headers = String::from_utf8_lossy(&received[..start]);
    let authenticated = role == "hello"
        || if role == "session.open" {
            headers.contains(&format!("X-Fixture-Control: {}", "c".repeat(64)))
        } else {
            headers.contains(&format!("X-Fixture-Session: {}", "d".repeat(64)))
        };
    data.requests.lock().unwrap().push(req.clone());
    assert!(authenticated, "client must honor declared auth headers");
    let fault = {
        let mut faults = data.fault.lock().unwrap();
        faults
            .iter()
            .position(|(r, _)| r == role)
            .map(|i| faults.remove(i).1)
    };
    if fault.as_deref() == Some("drop") {
        return;
    }
    if fault.as_deref() == Some("slow_drop") {
        thread::sleep(Duration::from_secs(3));
        return;
    }
    let result = match role {
        "hello" => {
            json!({"service_id":data.service,"provider_id":"fixture.native","service_kind":"synthetic","product":"Native Fixture","protocol":PROTOCOL,"capabilities":fixture_caps()})
        }
        "session.open" => {
            data.opens.fetch_add(1, Ordering::SeqCst);
            json!({"session_token":"d".repeat(64),"bootstrap_tools":BOOTSTRAP})
        }
        "session.close" => {
            data.closes.fetch_add(1, Ordering::SeqCst);
            json!({"closed":true})
        }
        "status" => json!({"connected":true}),
        "catalog.index" => {
            let defs = data.definitions.lock().unwrap();
            json!({"tools":defs.values().map(|d|json!({"name":d["name"],"category":d["category"],"summary":d["summary"],"permission":d["permission"],"schema":if d["request_schema"].is_object(){json!("inline")}else{Value::Null}})).collect::<Vec<_>>()})
        }
        "catalog.describe" => {
            let defs = data.definitions.lock().unwrap();
            json!({"tools":strings(&req["args"]["names"]).iter().filter_map(|name|defs.get(name).cloned()).collect::<Vec<_>>()})
        }
        "catalog.search" => {
            let defs = data.definitions.lock().unwrap();
            let query = text(&req["args"]["query"]);
            json!({"matches":defs.keys().filter(|n|n.contains(query)).take(req["args"]["limit"].as_u64().unwrap()as usize).map(|n|json!({"name":n,"score":1})).collect::<Vec<_>>()})
        }
        "tool.call" => {
            let active = data.active.fetch_add(1, Ordering::SeqCst) + 1;
            data.peak.fetch_max(active, Ordering::SeqCst);
            data.call_started.store(true, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(data.delay.load(Ordering::SeqCst)));
            data.active.fetch_sub(1, Ordering::SeqCst);
            match text(&req["args"]["name"]) {
                "run.start" => {
                    let id = data.task_counter.fetch_add(1, Ordering::SeqCst);
                    json!({"task":{"task_id":format!("task-{id}"),"tool":"run.start","next_event_sequence":1},"output":{"running":true}})
                }
                "logs.read" => {
                    json!({"output":{"task_id":req["args"]["arguments"]["task_id"],"text":"开".repeat(70000),"next_cursor":70000}})
                }
                _ => json!({"output":{"ok":true,"arguments":req["args"]["arguments"]}}),
            }
        }
        "task.status" => {
            json!({"task_id":req["args"]["task_id"],"state":"running","running":true,"next_cursor":0})
        }
        "task.events" => {
            let cursor = req["args"]["cursor"].as_u64().unwrap();
            let limit = req["args"]["limit"].as_u64().unwrap();
            json!({"events":(cursor+1..=cursor+limit).map(|n|json!({"sequence":n,"type":"progress"})).collect::<Vec<_>>(),"next_cursor":cursor+limit,"truncated":false})
        }
        "task.cancel" => json!({"cancelled":true,"output":{"running":false,"state":"cancelled"}}),
        _ => panic!("unexpected role {role}"),
    };
    let body = if fault.as_deref() == Some("busy") {
        let error = json!({"code":"busy","retryable":true,"retry":"safe"});
        serde_json::to_vec(&json!({"id":req["id"],"protocol":PROTOCOL,"ok":false,"error":error,"result_sha256":sha(serde_json::to_string(&error).unwrap().as_bytes())})).unwrap()
    } else if fault.as_deref() == Some("hash") {
        serde_json::to_vec(&json!({"id":req["id"],"protocol":PROTOCOL,"ok":true,"result":result,"result_sha256":"0".repeat(64)})).unwrap()
    } else {
        envelope(text(&req["id"]), &result)
    };
    let status = if fault.as_deref() == Some("busy") {
        503
    } else {
        200
    };
    let response = format!(
        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.write_all(&body);
}

struct Fixture {
    _root: tempfile::TempDir,
    runtime: Arc<RatsRuntime>,
    data: Arc<FixtureData>,
    path: PathBuf,
    executable: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Fixture {
    fn new(enable: bool, permissions: Value) -> Self {
        let root = temp();
        let runtime = Arc::new(RatsRuntime::open(root.path()).unwrap());
        let executable = std::env::current_exe().unwrap();
        let service = format!(
            "rats-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        );
        let mut defs = BTreeMap::new();
        for name in BOOTSTRAP {
            defs.insert(name.to_string(), native_definition(name, "read"));
        }
        for n in 0..70 {
            let name = format!("read.{n:02}");
            defs.insert(name.clone(), native_definition(&name, "read"));
        }
        defs.insert("run.start".into(), native_definition("run.start", "run"));
        let mut logs = native_definition("logs.read", "read");
        logs["request_schema"] = json!({"type":"object","properties":{"task_id":{"type":"string"},"cursor":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":65536}},"required":["task_id","cursor","limit"],"additionalProperties":false});
        defs.insert("logs.read".into(), logs);
        defs.insert("schema.absent".into(), json!({"name":"schema.absent"}));
        let data = Arc::new(FixtureData {
            requests: Mutex::new(vec![]),
            definitions: Mutex::new(defs),
            delay: AtomicU64::new(0),
            call_started: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            opens: AtomicUsize::new(0),
            closes: AtomicUsize::new(0),
            task_counter: AtomicUsize::new(0),
            fault: Mutex::new(vec![]),
            service,
        });
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let shared = data.clone();
        let thread = thread::spawn(move || {
            let mut children = Vec::new();
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let d = shared.clone();
                        children.push(thread::spawn(move || serve(stream, &d)));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(_) => break,
                }
            }
            for child in children {
                child.join().unwrap();
            }
        });
        let segments = vec![
            "tmp".to_string(),
            format!("fixture-{}", uuid::Uuid::new_v4().simple()),
            "Services".to_string(),
        ];
        runtime.define_custom_provider(&json!({"providerId":"fixture.native","product":"Native Fixture","serviceKinds":["synthetic"],"permissionClasses":["read","run"],"toolTags":["fixture"],"discoveryRoot":segments,"executableIdentity":"path"}),&||false).unwrap();
        let settings = runtime.read_settings().unwrap();
        let spec = &settings.registry()["fixture.native"];
        let dir = spec.root(&executable);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}.json", data.service));
        fs::write(&path,serde_json::to_vec(&json!({"schema":"reverie.rats.discovery/1","protocol":PROTOCOL,"provider_id":"fixture.native","service_kind":"synthetic","product":"Native Fixture","service_id":data.service,"executable":executable,"pid":std::process::id(),"bind_address":"127.0.0.1","port":port,"endpoint":format!("http://127.0.0.1:{port}/rtp"),"control_token":"c".repeat(64)})).unwrap()).unwrap();
        runtime
            .register_provider("fixture.native", &executable, &|| false)
            .unwrap();
        if enable {
            runtime
                .set_provider_enabled("fixture.native", &executable, true, &permissions, &|| false)
                .unwrap();
        }
        Self {
            _root: root,
            runtime,
            data,
            path,
            executable,
            stop,
            thread: Some(thread),
        }
    }
    fn names(&self) -> Vec<String> {
        self.runtime
            .loaded_definition_names()
            .unwrap()
            .into_values()
            .flatten()
            .collect()
    }
    fn describe(&self, names: &[&str]) -> Vec<Value> {
        self.runtime
            .describe(
                "",
                &names.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                "",
                &|| false,
            )
            .unwrap()
    }
    fn call(&self, name: &str) -> RatsResult<Value> {
        self.runtime
            .call_tool("", name, &json!({}), "", CallOptions::default(), &|| false)
    }
    fn wait_call(&self) {
        let end = Instant::now() + Duration::from_secs(2);
        while !self.data.call_started.load(Ordering::SeqCst) {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(2));
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime.shutdown().unwrap();
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().unwrap().join().unwrap();
        let dir = self.path.parent().unwrap();
        fs::remove_file(&self.path).unwrap();
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(dir.parent().unwrap()).unwrap();
    }
}

#[test]
fn raw_float_hash_is_preserved_and_bad_id_is_rejected() {
    let raw = r#"{"value":1.0,"tiny":1e-09,"nested":{"result":{"ignored":true}}}"#;
    let body = format!(
        r#"{{"protocol":"{PROTOCOL}","id":"request","ok":true,"result":{raw},"result_sha256":"{}"}}"#,
        sha(raw.as_bytes())
    );
    assert_eq!(
        wire::verify_response(body.as_bytes(), 200, "request").unwrap()["value"],
        1.0
    );
    assert_eq!(
        wire::verify_response(body.as_bytes(), 200, "other")
            .unwrap_err()
            .code,
        "response_id_mismatch"
    );
    assert_eq!(
        wire::verify_response(body.replace("1.0", "2.0").as_bytes(), 200, "request")
            .unwrap_err()
            .code,
        "result_hash_mismatch"
    );
}

#[test]
fn hostile_chunk_lengths_do_not_panic() {
    assert!(wire::decode_chunked(b"ffffffffffffffff\r\nx\r\n").is_err());
    assert!(wire::decode_chunked(b"1\r\nx\r\nffffffffffffffff\r\nx\r\n").is_err());
}

#[test]
fn non_object_settings_are_preserved_on_configuration_attempt() {
    let root = temp();
    let runtime = RatsRuntime::open(root.path()).unwrap();
    fs::write(&runtime.settings_path, b"[1,2,3]").unwrap();
    assert_eq!(runtime.define_custom_provider(&json!({"providerId":"fixture.new","product":"New","serviceKinds":["native"],"permissionClasses":["read"]}),&||false).unwrap_err().code,"settings_corrupt");
    assert_eq!(fs::read(&runtime.settings_path).unwrap(), b"[1,2,3]");
}

#[test]
fn frozen_empty_features_use_shipped_fallback() {
    let mut value = fixture_caps();
    value["features"] = json!([]);
    let capabilities = Capabilities::parse(&json!({"capabilities":value}));
    assert_eq!(capabilities.features, Capabilities::default().features);
}

#[test]
fn duplicate_envelope_metadata_is_rejected() {
    let body = format!(
        r#"{{"protocol":"{PROTOCOL}","id":"earlier","id":"request","ok":true,"result":{{}},"result_sha256":"{}"}}"#,
        sha(b"{}")
    );
    assert_eq!(
        wire::verify_response(body.as_bytes(), 200, "request")
            .unwrap_err()
            .code,
        "malformed_response"
    );
}

#[test]
fn retry_deadlines_share_one_window_without_shortening_first_tool_call() {
    let start = Instant::now();
    let mut options = wire::RequestOptions {
        timeout: Some(Duration::from_secs(12)),
        ..Default::default()
    };
    assert_eq!(
        options.attempt_deadline(start, start, 1),
        start + Duration::from_secs(12)
    );
    for attempt in [2, 3] {
        let late = start + Duration::from_millis(4999);
        assert_eq!(
            options.attempt_deadline(start, late, attempt),
            start + Duration::from_secs(5)
        );
    }
    options.deadline_ms = Some(80);
    for attempt in [1, 2] {
        let expired = start + Duration::from_millis(81);
        assert!(options.attempt_deadline(start, expired, attempt) < expired);
    }
}

#[test]
fn expired_attempt_during_setup_never_sends_a_request() {
    let f = Fixture::new(true, json!(["read"]));
    let session = f.runtime.session("", "").unwrap();
    let before = f.data.requests.lock().unwrap().len();
    let first_check = AtomicBool::new(true);
    let error = f
        .runtime
        .request(
            &session.descriptor,
            "status",
            json!({}),
            &session.capabilities,
            wire::RequestOptions {
                token: &session.token,
                timeout: Some(Duration::from_millis(40)),
                one_attempt: true,
                ..Default::default()
            },
            &|| {
                if first_check.swap(false, Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(60));
                }
                false
            },
        )
        .unwrap_err();
    assert_eq!(error.code, "transport_error");
    assert_eq!(f.data.requests.lock().unwrap().len(), before);
}

#[test]
fn retry_budget_caps_later_attempt_time() {
    let f = Fixture::new(false, json!(["read"]));
    let value: Value = serde_json::from_slice(&fs::read(&f.path).unwrap()).unwrap();
    let descriptor = runtime::descriptor(
        &value,
        &f.path,
        &f.runtime.read_settings().unwrap().registry(),
    )
    .unwrap();
    f.data.fault.lock().unwrap().extend([
        ("status".into(), "slow_drop".into()),
        ("status".into(), "slow_drop".into()),
    ]);
    let capabilities = Capabilities::parse(&json!({"capabilities":fixture_caps()}));
    let t = Instant::now();
    let result = f.runtime.request(
        &descriptor,
        "status",
        json!({}),
        &capabilities,
        wire::RequestOptions {
            token: &"d".repeat(64),
            timeout: Some(Duration::from_secs(3)),
            ..Default::default()
        },
        &|| false,
    );
    assert!(result.is_err());
    assert!(
        t.elapsed() < Duration::from_millis(5500),
        "retry exceeded wall-clock budget: {:?}",
        t.elapsed()
    );
}

#[test]
fn diagnostics_replace_the_bounded_snapshot_before_returning() {
    let root = temp();
    let runtime = RatsRuntime::open(root.path()).unwrap();
    let path = &runtime.diagnostics_path;
    let original = (0..240)
        .map(|i| format!("{{\"event\":\"old-{i}\"}}\n"))
        .collect::<String>();
    fs::write(path, &original).unwrap();
    let mut reader = fs::File::open(path).unwrap();
    let current = RatsRuntime::open(root.path()).unwrap();
    current.diagnostic(
        "rtp.request",
        "fixture.native",
        "rats-1-fixture",
        "tool.call",
        "cancelled",
        Duration::from_millis(41),
    );
    let mut previous = String::new();
    reader.read_to_string(&mut previous).unwrap();
    assert_eq!(
        previous, original,
        "readers keep the previous complete file"
    );
    let entries = fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 240);
    assert_eq!(entries[0]["event"], "old-1");
    assert_eq!(entries[239]["reason"], "cancelled");
    assert_eq!(entries[239]["durationMs"], 41);
    assert_eq!(
        current.state_cached().unwrap()["diagnostics"],
        json!(entries)
    );
    assert!(!current.settings_path.exists());
    let reopened = RatsRuntime::open(root.path()).unwrap();
    assert_eq!(
        reopened.state_cached().unwrap()["diagnostics"],
        json!(entries)
    );
}

#[test]
fn restored_diagnostics_keep_only_valid_structural_fields() {
    let marker = "c".repeat(64);
    let line = json!({
        "event":"rtp.request", "level":"warning", "reason":"cancelled",
        "timestampUtc":marker, "providerId":marker, "serviceId":marker,
        "operation":marker, "durationMs":-1, "session_token":marker, "arguments":{"body":marker}
    });
    let restored = stored_diagnostic(&line.to_string()).unwrap();
    assert!(!restored.to_string().contains(&marker));
    assert_eq!(restored["event"], "rtp.request");
    assert!(restored.get("durationMs").is_none());
    assert!(stored_diagnostic("[]").is_none());
    assert!(stored_diagnostic("{").is_none());
}

#[test]
fn explicit_enable_is_required_and_tokens_are_not_persisted() {
    let f = Fixture::new(false, json!(["read"]));
    assert_eq!(f.data.opens.load(Ordering::SeqCst), 0);
    assert!(f.names().is_empty());
    f.runtime
        .set_provider_enabled(
            "fixture.native",
            &f.executable,
            true,
            &json!(["read"]),
            &|| false,
        )
        .unwrap();
    assert_eq!(f.names().len(), 4);
    let persisted = fs::read_to_string(&f.runtime.settings_path).unwrap()
        + &fs::read_to_string(&f.runtime.diagnostics_path).unwrap();
    assert!(!persisted.contains(&"c".repeat(64)));
    assert!(!persisted.contains(&"d".repeat(64)));
    assert_eq!(
        f.runtime.state_cached().unwrap()["services"][0]["sessionActive"],
        true
    );
}

#[test]
fn catalog_loading_is_honest_and_lru_cap_preserves_bootstrap() {
    let f = Fixture::new(true, json!(["read"]));
    let before = f.runtime.tool_definitions_snapshot().unwrap().0;
    let results = f
        .runtime
        .search("schema.absent", 5, "", "", true, &|| false)
        .unwrap();
    assert_eq!(results[0]["loaded"], false);
    for chunk in (0..40).collect::<Vec<_>>().chunks(8) {
        f.runtime
            .describe(
                "",
                &chunk
                    .iter()
                    .map(|n| format!("read.{n:02}"))
                    .collect::<Vec<_>>(),
                "",
                &|| false,
            )
            .unwrap();
    }
    let names = f.names();
    assert_eq!(names.len(), 32);
    assert!(!names.contains(&"read.00".into()));
    for name in BOOTSTRAP {
        assert!(names.contains(&name.to_string()));
    }
    assert!(f.runtime.tool_definitions_snapshot().unwrap().0 > before);
    let search = f
        .runtime
        .search("read.", 3, "", "", false, &|| false)
        .unwrap();
    assert!(search.iter().all(|r| r["loaded"] == false));
}

#[test]
fn schema_changes_increment_generation_and_arguments_are_validated() {
    let f = Fixture::new(true, json!(["read"]));
    f.describe(&["read.00"]);
    let before = f.runtime.tool_definitions_snapshot().unwrap();
    f.data
        .definitions
        .lock()
        .unwrap()
        .get_mut("read.00")
        .unwrap()["request_schema"]["required"] = json!(["value"]);
    f.describe(&["read.00"]);
    let after = f.runtime.tool_definitions_snapshot().unwrap();
    assert!(after.0 > before.0);
    assert_ne!(after.1, before.1);
    let calls = f.data.requests.lock().unwrap().len();
    assert_eq!(
        f.call("read.00").unwrap_err().code,
        "invalid_tool_arguments"
    );
    assert_eq!(f.data.requests.lock().unwrap().len(), calls);
}

#[test]
fn native_permission_checks_prevent_ungranted_calls() {
    let f = Fixture::new(true, json!(["read"]));
    f.describe(&["run.start"]);
    assert!(f.call("run.start").is_err());
    f.runtime
        .set_provider_enabled(
            "fixture.native",
            &f.executable,
            true,
            &json!(["read", "run"]),
            &|| false,
        )
        .unwrap();
    f.describe(&["run.start"]);
    assert!(f.call("run.start").is_ok());
    assert_eq!(f.data.opens.load(Ordering::SeqCst), 2);
    assert_eq!(f.data.closes.load(Ordering::SeqCst), 1);
}

#[test]
fn cached_snapshots_remain_responsive_during_serial_io() {
    let f = Fixture::new(true, json!(["read"]));
    f.data.delay.store(250, Ordering::SeqCst);
    let runtime = f.runtime.clone();
    let first = thread::spawn(move || {
        runtime.call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| {
            false
        })
    });
    f.wait_call();
    let started = Instant::now();
    f.runtime.state_cached().unwrap();
    f.runtime.tool_definitions_snapshot().unwrap();
    f.runtime.get_tasks("", "").unwrap();
    assert!(started.elapsed() < Duration::from_millis(100));
    let runtime = f.runtime.clone();
    let second = thread::spawn(move || {
        runtime.call_tool(
            "",
            "version",
            &json!({}),
            "",
            CallOptions::default(),
            &|| false,
        )
    });
    assert!(first.join().unwrap().is_ok());
    assert!(second.join().unwrap().is_ok());
    assert_eq!(f.data.peak.load(Ordering::SeqCst), 1);
}

#[test]
fn cancellation_interrupts_network_and_waiting_session_io() {
    let f = Fixture::new(true, json!(["read"]));
    f.data.delay.store(500, Ordering::SeqCst);
    let cancelled = Arc::new(AtomicBool::new(false));
    let c = cancelled.clone();
    let runtime = f.runtime.clone();
    let active = thread::spawn(move || {
        runtime.call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| {
            c.load(Ordering::SeqCst)
        })
    });
    f.wait_call();
    let t = Instant::now();
    cancelled.store(true, Ordering::SeqCst);
    assert_eq!(active.join().unwrap().unwrap_err().code, "cancelled");
    assert!(t.elapsed() < Duration::from_millis(250));
    assert_eq!(
        f.runtime
            .call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| true)
            .unwrap_err()
            .code,
        "cancelled"
    );
}

#[test]
fn tasks_events_logs_cancel_and_terminal_sync_use_real_wire() {
    let f = Fixture::new(true, json!(["read", "run"]));
    f.describe(&["run.start", "logs.read"]);
    let task = f.call("run.start").unwrap()["task"]["task_id"]
        .as_str()
        .unwrap()
        .to_owned();
    f.runtime
        .task_status("", &task, "", None, &|| false)
        .unwrap();
    for _ in 0..20 {
        f.runtime
            .task_events("", &task, "", None, 7, None, &|| false)
            .unwrap();
    }
    assert_eq!(
        f.runtime.get_tasks("", "").unwrap()[0]["events"]
            .as_array()
            .unwrap()
            .len(),
        128
    );
    let logs = f
        .runtime
        .task_logs("", &task, "", None, 65536, None, &|| false)
        .unwrap();
    assert_eq!(logs["text"].as_str().unwrap().chars().count(), 65536);
    f.runtime
        .cancel_task("", &task, "", None, &|| false)
        .unwrap();
    let calls = f.data.requests.lock().unwrap().len();
    f.runtime.sync_tasks("", "", &|| false).unwrap();
    assert_eq!(f.data.requests.lock().unwrap().len(), calls);
}

#[test]
fn shutdown_drops_inflight_task_writeback_and_is_terminal() {
    let f = Fixture::new(true, json!(["read", "run"]));
    f.describe(&["run.start"]);
    f.data.delay.store(400, Ordering::SeqCst);
    let runtime = f.runtime.clone();
    let call = thread::spawn(move || {
        runtime.call_tool(
            "",
            "run.start",
            &json!({}),
            "",
            CallOptions::default(),
            &|| false,
        )
    });
    f.wait_call();
    f.runtime.shutdown().unwrap();
    assert!(call.join().unwrap().is_err());
    assert!(f.runtime.get_tasks("", "").unwrap().is_empty());
    assert_eq!(f.runtime.define_custom_provider(&json!({"providerId":"other.native","product":"Other","serviceKinds":["test"],"permissionClasses":["read"]}),&||false).unwrap_err().code,"runtime_closed");
}

#[cfg(windows)]
#[test]
fn windows_native_resources_wrapper_and_live_image_are_validated() {
    use std::process::{Command, Stdio};
    let root = PathBuf::from(
        std::env::var_os("REVERIE_RATS_PE_FIXTURE_ROOT")
            .expect("build synthetic native resources first"),
    );
    let engine = root.join("fixture-engine.exe");
    let wrapper = root.join("fixture-engine.terminal.exe");
    let impostor = root.join("fixture-impostor.exe");
    assert_eq!(identity::product_names(&engine), vec!["Reverie Engine"]);
    assert_eq!(
        identity::product_names(&wrapper),
        vec!["Reverie Engine Terminal"]
    );
    let spec = ProviderSpec::engine();
    assert_eq!(
        spec.executable(&wrapper).unwrap(),
        absolute(&engine).unwrap()
    );
    assert!(spec.executable(&impostor).is_err());
    let mut child = Command::new(&engine)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::BufRead;
        let mut ready = String::new();
        std::io::BufReader::new(child.stdout.as_mut().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert_eq!(ready.trim(), "synthetic-rats-identity-ready");
    }
    let pid = child.id();
    assert!(identity::process_matches(pid, &engine).is_ok());
    assert_eq!(
        identity::process_matches(pid, &impostor).unwrap_err().code,
        "process_executable_mismatch"
    );
    child.stdin.take().unwrap().write_all(b"exit\n").unwrap();
    assert!(child.wait().unwrap().success());
    assert!(identity::process_image(pid).is_err());
    assert_eq!(
        identity::process_image(0).unwrap_err().code,
        "invalid_process_id"
    );
}

#[test]
fn descriptor_identity_root_loopback_and_token_rejections_are_strict() {
    let f = Fixture::new(false, json!(["read"]));
    let value: Value = serde_json::from_slice(&fs::read(&f.path).unwrap()).unwrap();
    let registry = f.runtime.read_settings().unwrap().registry();
    assert!(runtime::descriptor(&value, &f.path, &registry).is_ok());
    for (field, bad, code) in [
        ("schema", json!("other"), "unsupported_discovery_schema"),
        ("protocol", json!("other"), "unsupported_protocol"),
        (
            "provider_id",
            json!("missing.native"),
            "unsupported_provider",
        ),
        ("service_kind", json!("other"), "unsupported_service_kind"),
        ("product", json!("Other"), "provider_product_mismatch"),
        ("bind_address", json!("0.0.0.0"), "non_loopback_endpoint"),
        (
            "endpoint",
            json!("http://localhost:1234/rtp"),
            "invalid_endpoint",
        ),
        (
            "control_token",
            json!("C".repeat(64)),
            "invalid_control_token",
        ),
        ("service_id", json!("rats-0-bad"), "invalid_service_id"),
        ("pid", json!(0), "invalid_process_id"),
        (
            "executable",
            json!("relative.exe"),
            "invalid_executable_path",
        ),
    ] {
        let mut bad_value = value.clone();
        bad_value[field] = bad;
        assert_eq!(
            runtime::descriptor(&bad_value, &f.path, &registry)
                .unwrap_err()
                .code,
            code,
            "{field}"
        );
    }
    assert_eq!(
        runtime::descriptor(
            &value,
            &f.path
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("rats-outside.json"),
            &registry
        )
        .unwrap_err()
        .code,
        "descriptor_outside_provider_root"
    );
    let duplicate = f.path.with_file_name("rats-duplicate.json");
    fs::copy(&f.path, &duplicate).unwrap();
    let state = f.runtime.refresh(&|| false).unwrap();
    assert!(state["services"].as_array().unwrap().is_empty());
    assert_eq!(state["rejectedDescriptorCount"], 2);
    fs::remove_file(duplicate).unwrap();
}

#[test]
fn corrupt_future_and_cancelled_settings_preserve_original_bytes() {
    for (bytes, code) in [
        (b"{broken".as_slice(), "settings_corrupt"),
        (
            b"{\"schemaVersion\":99,\"unknown\":true}".as_slice(),
            "settings_future_version",
        ),
    ] {
        let root = temp();
        let runtime = RatsRuntime::open(root.path()).unwrap();
        fs::write(&runtime.settings_path, bytes).unwrap();
        assert_eq!(runtime.refresh(&|| false).unwrap_err().code, code);
        assert_eq!(fs::read(&runtime.settings_path).unwrap(), bytes);
    }
    let root = temp();
    let runtime = RatsRuntime::open(root.path()).unwrap();
    let bytes = b"{\"schemaVersion\":4,\"discoveryRoots\":[]}";
    fs::write(&runtime.settings_path, bytes).unwrap();
    assert_eq!(
        runtime
            .save_settings(&Settings::default(), &|| true)
            .unwrap_err()
            .code,
        "cancelled"
    );
    assert_eq!(fs::read(&runtime.settings_path).unwrap(), bytes);
}

#[test]
fn legacy_schema_migrates_without_live_executable_or_tokens() {
    let root = temp();
    let runtime = RatsRuntime::open(root.path()).unwrap();
    let executable = root.path().join("offline-engine.exe");
    fs::write(&runtime.settings_path,serde_json::to_vec(&json!({"schemaVersion":1,"enabledEngines":[{"executable":executable,"permissions":["read","run"],"session_token":"must-not-persist"}]})).unwrap()).unwrap();
    runtime.refresh(&|| false).unwrap();
    let bytes = fs::read(&runtime.settings_path).unwrap();
    let settings: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(settings["schemaVersion"], 4);
    assert_eq!(
        settings["enabledProviders"][0]["providerId"],
        "reverie.engine"
    );
    assert_eq!(
        settings["enabledProviders"][0]["permissions"],
        json!(["read", "run"])
    );
    assert!(
        !String::from_utf8(bytes)
            .unwrap()
            .contains("must-not-persist")
    );
}

#[test]
fn retry_truth_table_rejects_ambiguous_effects_and_inline_semantics_win() {
    for effects in ["none", "idempotent", "mutating", "unknown"] {
        for retry in ["safe", "unsafe", "never", "unknown"] {
            for retryable in [true, false] {
                let mut caps = Capabilities::default();
                caps.effects.insert("test".into(), effects.into());
                let mut error = failure("published");
                error.retry = retry.into();
                error.retryable = retryable;
                let expected = retryable
                    && (retry == "safe"
                        || retry == "unsafe" && ["none", "idempotent"].contains(&effects));
                assert_eq!(
                    caps.may_retry("test", &error),
                    expected,
                    "{effects}/{retry}/{retryable}"
                );
                let transport = failure("transport_error");
                assert_eq!(
                    caps.may_retry("test", &transport),
                    ["none", "idempotent"].contains(&effects)
                );
            }
        }
    }
    let mut caps = Capabilities::default();
    caps.errors
        .insert("busy".into(), json!({"retryable":true,"retry":"safe"}));
    let mut inline = failure("busy");
    inline.retry = "unsafe".into();
    inline.retryable = false;
    assert!(!caps.may_retry("tool.call", &inline));
}

#[test]
fn real_wire_retries_published_safe_failures_but_never_unknown_mutations() {
    let f = Fixture::new(true, json!(["read"]));
    f.data
        .fault
        .lock()
        .unwrap()
        .push(("tool.call".into(), "busy".into()));
    assert!(f.call("ping").is_ok());
    let count = || {
        f.data
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["op"] == "native/tool.call")
            .count()
    };
    assert_eq!(count(), 2);
    f.data
        .fault
        .lock()
        .unwrap()
        .push(("tool.call".into(), "drop".into()));
    let error = f.call("ping").unwrap_err();
    assert_eq!(error.attempts, 1);
    assert_eq!(count(), 3);
    f.data.fault.lock().unwrap().extend([
        ("tool.call".into(), "busy".into()),
        ("tool.call".into(), "busy".into()),
        ("tool.call".into(), "busy".into()),
    ]);
    let error = f.call("ping").unwrap_err();
    assert_eq!(error.attempts, 3);
    assert_eq!(count(), 6);
}

#[test]
fn cancellation_at_the_final_tool_reply_rejects_the_result() {
    let f = Fixture::new(true, json!(["read"]));
    let error = f
        .runtime
        .call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| {
            f.data.call_started.load(Ordering::SeqCst)
        })
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert_eq!(error.attempts, 1);
    assert!(f.data.call_started.load(Ordering::SeqCst));
}

#[test]
fn explicit_deadline_bounds_first_tool_io() {
    let f = Fixture::new(true, json!(["read"]));
    f.data.delay.store(400, Ordering::SeqCst);
    let start = Instant::now();
    let error = f
        .runtime
        .call_tool(
            "",
            "ping",
            &json!({}),
            "",
            CallOptions {
                deadline_ms: Some(80),
                ..Default::default()
            },
            &|| false,
        )
        .unwrap_err();
    assert_eq!(error.code, "deadline_exceeded");
    assert!(start.elapsed() < Duration::from_millis(250));
}

#[test]
fn task_retention_keeps_all_active_and_only_newest_64_terminal() {
    let f = Fixture::new(true, json!(["read", "run"]));
    let session = f.runtime.session("", "").unwrap();
    for n in 0..70 {
        let id = format!("terminal-{n}");
        f.runtime
            .remember_task(&session, &json!({"task_id":id}), &json!({}))
            .unwrap();
        let mut state = f.runtime.state.lock().unwrap();
        state
            .tasks
            .get_mut(&("fixture.native".into(), f.data.service.clone(), id))
            .unwrap()
            .value["status"] = json!({"state":"completed","running":false});
    }
    for n in 0..10 {
        f.runtime
            .remember_task(
                &session,
                &json!({"task_id":format!("active-{n}")}),
                &json!({}),
            )
            .unwrap();
    }
    let tasks = f.runtime.get_tasks("", "").unwrap();
    assert_eq!(tasks.len(), 74);
    assert!(tasks.iter().all(|v| v["task_id"] != "terminal-0"));
    assert!(tasks.iter().any(|v| v["task_id"] == "terminal-69"));
    f.runtime
        .set_provider_enabled("fixture.native", &f.executable, false, &json!([]), &|| {
            false
        })
        .unwrap();
    assert!(f.runtime.get_tasks("", "").unwrap().is_empty());
}

#[test]
fn synthetic_names_are_bounded_collision_safe_and_metadata_complete() {
    let f = Fixture::new(true, json!(["read"]));
    let long = format!("read.{}", "a".repeat(100));
    for name in ["read.a-b", "read.a_b", long.as_str()] {
        f.data
            .definitions
            .lock()
            .unwrap()
            .insert(name.into(), native_definition(name, "read"));
    }
    f.describe(&["read.a-b", "read.a_b", &long]);
    let (_, definitions) = f.runtime.tool_definitions_snapshot().unwrap();
    let names = definitions
        .iter()
        .map(|v| text(&v["name"]))
        .collect::<BTreeSet<_>>();
    assert_eq!(names.len(), definitions.len());
    assert!(names.iter().all(|n| n.len() <= 64));
    for d in definitions {
        assert_eq!(d["provider_id"], "fixture.native");
        assert!(d["parameters"].is_object());
        assert!(d["tags"].as_array().unwrap().contains(&json!("fixture")));
        assert_eq!(d["read_only"], true);
    }
}

#[test]
fn cancellation_while_waiting_for_session_io_is_prompt() {
    let f = Fixture::new(true, json!(["read"]));
    f.data.delay.store(350, Ordering::SeqCst);
    let runtime = f.runtime.clone();
    let first = thread::spawn(move || {
        runtime.call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| {
            false
        })
    });
    f.wait_call();
    let start = Instant::now();
    let error = f
        .runtime
        .call_tool(
            "",
            "version",
            &json!({}),
            "",
            CallOptions::default(),
            &|| start.elapsed() > Duration::from_millis(30),
        )
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(start.elapsed() < Duration::from_millis(150));
    assert!(first.join().unwrap().is_ok());
}

#[test]
fn call_usage_protects_a_loaded_tool_from_lru_eviction() {
    let f = Fixture::new(true, json!(["read"]));
    for chunk in (0..28).collect::<Vec<_>>().chunks(8) {
        f.runtime
            .describe(
                "",
                &chunk
                    .iter()
                    .map(|n| format!("read.{n:02}"))
                    .collect::<Vec<_>>(),
                "",
                &|| false,
            )
            .unwrap();
    }
    assert!(f.call("read.00").is_ok());
    f.describe(&["read.28"]);
    let names = f.names();
    assert!(names.contains(&"read.00".into()));
    assert!(!names.contains(&"read.01".into()));
}

#[test]
fn published_limits_are_honored_before_sending_native_requests() {
    let f = Fixture::new(true, json!(["read"]));
    assert_eq!(
        f.runtime.request_limits().unwrap(),
        [
            ("describe_tools".into(), 8),
            ("search_results".into(), 6),
            ("task_events".into(), 7)
        ]
        .into()
    );
    let count = f.data.requests.lock().unwrap().len();
    for options in [
        CallOptions {
            deadline_ms: Some(2001),
            ..Default::default()
        },
        CallOptions {
            idempotency_key: "é".repeat(9),
            ..Default::default()
        },
        CallOptions {
            idempotency_key: "x\r\ny".into(),
            ..Default::default()
        },
    ] {
        assert_eq!(
            f.runtime
                .call_tool("", "ping", &json!({}), "", options, &|| false)
                .unwrap_err()
                .code,
            "invalid_request_options"
        );
    }
    assert_eq!(f.data.requests.lock().unwrap().len(), count);
    let reply=f.runtime.catalog(&json!({"operation":"load","names":(0..12).map(|n|format!("read.{n:02}")).collect::<Vec<_>>()}),&||false).unwrap();
    assert_eq!(reply["loaded_for_next_step"].as_array().unwrap().len(), 8);
    assert_eq!(reply["not_loaded"].as_array().unwrap().len(), 4);
}

#[test]
fn full_schema_external_refs_and_ungranted_compact_entries_stay_uncallable() {
    let f = Fixture::new(true, json!(["read"]));
    f.data
        .definitions
        .lock()
        .unwrap()
        .get_mut("read.00")
        .unwrap()["request_schema"] = json!({"$ref":"file:///must-not-read.json"});
    f.describe(&["read.00"]);
    let count = f.data.requests.lock().unwrap().len();
    assert_eq!(f.call("read.00").unwrap_err().code, "invalid_tool_schema");
    assert_eq!(f.data.requests.lock().unwrap().len(), count);
    assert!(f.describe(&["run.start"]).is_empty());
    assert!(
        f.runtime
            .tool_definitions_snapshot()
            .unwrap()
            .1
            .iter()
            .all(|v| v["native_tool_name"] != "run.start")
    );
}

#[test]
fn native_current_process_is_verified_without_subprocess_bridge() {
    assert!(
        identity::process_matches(std::process::id(), &std::env::current_exe().unwrap()).is_ok()
    );
}

#[test]
fn caller_deadline_expires_while_waiting_for_session_io() {
    let f = Fixture::new(true, json!(["read"]));
    f.data.delay.store(350, Ordering::SeqCst);
    let runtime = f.runtime.clone();
    let first = thread::spawn(move || {
        runtime.call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| {
            false
        })
    });
    f.wait_call();
    let start = Instant::now();
    let error = f
        .runtime
        .call_tool(
            "",
            "version",
            &json!({}),
            "",
            CallOptions {
                deadline_ms: Some(40),
                ..Default::default()
            },
            &|| false,
        )
        .unwrap_err();
    assert_eq!(error.code, "deadline_exceeded");
    assert!(
        start.elapsed() < Duration::from_millis(150),
        "deadline waited {:?}",
        start.elapsed()
    );
    assert!(first.join().unwrap().is_ok());
}

#[test]
fn status_failure_reopens_once_and_hello_identity_mismatch_drops_session() {
    let f = Fixture::new(true, json!(["read"]));
    f.data
        .fault
        .lock()
        .unwrap()
        .push(("status".into(), "drop".into()));
    f.runtime.refresh(&|| false).unwrap();
    assert_eq!(f.data.opens.load(Ordering::SeqCst), 2);
    assert_eq!(f.data.closes.load(Ordering::SeqCst), 1);
    let mut value: Value = serde_json::from_slice(&fs::read(&f.path).unwrap()).unwrap();
    value["service_id"] = json!(format!("rats-{}-wrongidentity", std::process::id()));
    fs::write(&f.path, serde_json::to_vec(&value).unwrap()).unwrap();
    let snapshot = f.runtime.refresh(&|| false).unwrap();
    assert!(snapshot["services"].as_array().unwrap().is_empty());
    assert!(!f.runtime.has_connected_services().unwrap());
}

#[test]
fn failed_session_bootstrap_closes_provisional_session() {
    let f = Fixture::new(false, json!(["read"]));
    f.data.fault.lock().unwrap().extend([
        ("catalog.index".into(), "hash".into()),
        ("catalog.index".into(), "hash".into()),
        ("catalog.index".into(), "hash".into()),
    ]);
    f.runtime
        .set_provider_enabled(
            "fixture.native",
            &f.executable,
            true,
            &json!(["read"]),
            &|| false,
        )
        .unwrap();
    assert!(!f.runtime.has_connected_services().unwrap());
    assert_eq!(f.data.opens.load(Ordering::SeqCst), 1);
    assert_eq!(f.data.closes.load(Ordering::SeqCst), 1);
}

#[test]
fn settings_wrong_field_shapes_are_preserved() {
    for bytes in [
        br#"{"schemaVersion":"future"}"#.as_slice(),
        br#"{"schemaVersion":4,"enabledProviders":{"providerId":"fixture.native"}}"#.as_slice(),
        br#"{"schemaVersion":4,"customProviders":"keep-me"}"#.as_slice(),
    ] {
        let root = temp();
        let runtime = RatsRuntime::open(root.path()).unwrap();
        fs::write(&runtime.settings_path, bytes).unwrap();
        assert_eq!(
            runtime.refresh(&|| false).unwrap_err().code,
            "settings_corrupt"
        );
        assert_eq!(fs::read(&runtime.settings_path).unwrap(), bytes);
    }
}

#[test]
fn compact_definition_permission_disagreement_never_grants_native_call() {
    let f = Fixture::new(true, json!(["read"]));
    f.data
        .definitions
        .lock()
        .unwrap()
        .get_mut("run.start")
        .unwrap()["permission"] = json!("read");
    assert!(f.describe(&["run.start"]).is_empty());
    assert!(f.call("run.start").is_err());
}

#[test]
fn task_deadline_expires_while_waiting_for_session_io() {
    let f = Fixture::new(true, json!(["read", "run"]));
    f.describe(&["run.start"]);
    let id = f.call("run.start").unwrap()["task"]["task_id"]
        .as_str()
        .unwrap()
        .to_owned();
    f.data.call_started.store(false, Ordering::SeqCst);
    f.data.delay.store(350, Ordering::SeqCst);
    let runtime = f.runtime.clone();
    let first = thread::spawn(move || {
        runtime.call_tool("", "ping", &json!({}), "", CallOptions::default(), &|| {
            false
        })
    });
    f.wait_call();
    let start = Instant::now();
    let error = f
        .runtime
        .task_status("", &id, "", Some(40), &|| false)
        .unwrap_err();
    assert_eq!(error.code, "deadline_exceeded");
    assert!(start.elapsed() < Duration::from_millis(150));
    assert!(first.join().unwrap().is_ok());
}

#[test]
fn task_log_schema_is_validated_before_native_call() {
    let f = Fixture::new(true, json!(["read", "run"]));
    f.describe(&["run.start"]);
    let id = f.call("run.start").unwrap()["task"]["task_id"]
        .as_str()
        .unwrap()
        .to_owned();
    f.data
        .definitions
        .lock()
        .unwrap()
        .get_mut("logs.read")
        .unwrap()["request_schema"] = json!({"type":"object","required":["forbidden"]});
    let count = f
        .data
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|v| v["op"] == "native/tool.call")
        .count();
    assert_eq!(
        f.runtime
            .task_logs("", &id, "", None, 10, None, &|| false)
            .expect_err("task logs with incompatible schema must not be called")
            .code,
        "invalid_tool_arguments"
    );
    assert_eq!(
        f.data
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|v| v["op"] == "native/tool.call")
            .count(),
        count
    );
}

#[test]
fn malformed_retry_taxonomy_cannot_authorize_mutating_retries() {
    let capabilities = Capabilities::parse(
        &json!({"capabilities":{"contract":"reverie.rtp.capabilities/1","protocol":PROTOCOL,"errors":{"default":{"retryable":false,"retry":"never"},"codes":[{"code":"malformed","retryable":true,"retry":"safe"}]}}}),
    );
    assert!(!capabilities.may_retry("tool.call", &failure("malformed")));
}

#[test]
fn cached_state_has_complete_shape_before_first_refresh() {
    let root = temp();
    let runtime = RatsRuntime::open(root.path()).unwrap();
    let state = runtime.state_cached().unwrap();
    for field in [
        "discoveryRoots",
        "configuredDiscoveryRoots",
        "enabledProviders",
        "enabledEngines",
        "supportedProviders",
        "customProviders",
        "services",
        "diagnostics",
    ] {
        assert!(state[field].is_array(), "missing {field}");
    }
    assert!(state["scanDurationMs"].is_u64());
    assert!(state["rejectedDescriptorCount"].is_u64());
    assert!(state["updatedAt"].is_string());
}

#[cfg(not(windows))]
#[test]
fn pe_only_custom_identity_is_registered_but_not_enabled_on_unix() {
    let root = temp();
    let runtime = RatsRuntime::open(root.path()).unwrap();
    let definition = json!({"providerId":"fixture.peonly","product":"PE Fixture","serviceKinds":["synthetic"],"permissionClasses":["read"],"executableIdentity":"product_name","executableProductNames":["PE Fixture"]});
    runtime
        .define_custom_provider(&definition, &|| false)
        .unwrap();
    let executable = std::env::current_exe().unwrap();
    runtime
        .register_provider("fixture.peonly", &executable, &|| false)
        .unwrap();
    let provider = runtime.read_settings().unwrap().registry()["fixture.peonly"].clone();
    assert_eq!(
        identity::provider_process_matches(&provider, std::process::id(), &executable)
            .unwrap_err()
            .code,
        "identity_unavailable"
    );
    assert!(
        runtime
            .read_settings()
            .unwrap()
            .registry()
            .contains_key("fixture.peonly")
    );
}
