use super::*;
use crate::mcp::Transport;
use reverie_platform::command::ProcessTree;
use std::{fs, process::Stdio, time::Instant};
use tokio::process::{Child, Command};

const FIXTURE: &str = r#"
const fs = require('node:fs'), http = require('node:http'), readline = require('node:readline');
const [transport, auditPath, readyPath, mode] = process.argv.slice(2);
const audit = value => fs.appendFileSync(auditPath, JSON.stringify(value) + '\n');
audit({event:'spawn', pid:process.pid, transport, mode});
function reply(message) {
  if (message.id === undefined) return;
  const method = message.method, second = message.params?.cursor === 'page-2';
  let result;
  if (method === 'initialize') {
    result = {protocolVersion:mode === 'new_protocol' ? '2025-11-25' : '2025-06-18',
      capabilities:{tools:{}, resources:{}, prompts:{}}, serverInfo:{name:'Health fixture', version:'1'}};
    if (mode === 'bad_protocol') result.protocolVersion = '1900-01-01';
    if (mode === 'missing_protocol') delete result.protocolVersion;
    if (mode === 'bad_capabilities') result.capabilities = [];
  } else if (method === 'tools/list') {
    if (mode === 'hang') return;
    const tool = {name:second ? 'two' : 'one', inputSchema:{type:'object'}};
    if (mode === 'duplicate' && second) tool.name = 'one';
    if (mode === 'empty_name') tool.name = '';
    if (mode === 'missing_name') delete tool.name;
    if (mode === 'array_schema') tool.inputSchema = [];
    if (mode === 'missing_schema') delete tool.inputSchema;
    if (mode === 'bad_schema') tool.inputSchema = {type:42};
    if (mode === 'external_schema') tool.inputSchema = {$ref:'http://127.0.0.1:1/must-not-fetch'};
    result = {tools:mode === 'bad_page' ? [null] : [tool]};
  } else if (method === 'resources/list') {
    if (mode === 'list_error') return {jsonrpc:'2.0', id:message.id, error:{code:-32603, message:'Advertised list failed'}};
    result = {resources:[{uri:'fixture://resource/' + (second ? 'two' : 'one')}]};
  } else if (method === 'resources/templates/list') {
    result = {resourceTemplates:[{uriTemplate:'fixture://template/' + (second ? 'two/{id}' : 'one/{id}')}]};
  } else if (method === 'prompts/list') {
    result = {prompts:[{name:second ? 'prompt-two' : 'prompt-one'}]};
  } else if (method === 'tools/call') {
    result = {content:[{type:'text', text:'A health probe must never execute this'}]};
  } else {
    return {jsonrpc:'2.0', id:message.id, error:{code:-32601, message:'Unknown fixture method'}};
  }
  if (method.endsWith('/list')) {
    if (!second || mode === 'repeat_cursor') result.nextCursor = 'page-2';
    if (mode === 'bad_cursor') result.nextCursor = 7;
  }
  const response = {jsonrpc:'2.0', id:message.id, result};
  if (method === 'initialize' && mode === 'bad_jsonrpc') response.jsonrpc = '1.0';
  if (method === 'initialize' && mode === 'wrong_id') response.id = message.id + 100;
  return response;
}
function received(message, extra = {}) {
  audit({event:'request', method:message.method, params:message.params, id:message.id, ...extra});
  return reply(message);
}
if (transport === 'stdio') {
  const input = readline.createInterface({input:process.stdin});
  input.on('line', line => {
    const response = received(JSON.parse(line));
    if (response) process.stdout.write(JSON.stringify(response) + '\n');
  });
  input.on('close', () => { audit({event:'stdin_closed', pid:process.pid}); process.exit(0); });
} else {
  const server = http.createServer((request, response) => {
    if (request.method === 'DELETE') {
      audit({event:'http_delete', session:request.headers['mcp-session-id'], protocol:request.headers['mcp-protocol-version']});
      response.writeHead(204); response.end(); return;
    }
    let bytes = '';
    request.setEncoding('utf8'); request.on('data', chunk => { bytes += chunk; });
    request.on('end', () => {
      const message = JSON.parse(bytes);
      const result = received(message, {session:request.headers['mcp-session-id'], protocol:request.headers['mcp-protocol-version']});
      if (!result && message.id !== undefined) return;
      const body = result ? JSON.stringify(result) : '';
      response.writeHead(result ? 200 : 202, {'content-type':'application/json', 'content-length':Buffer.byteLength(body), 'mcp-session-id':'health-fixture-session'});
      response.end(body);
    });
  });
  server.listen(0, '127.0.0.1', () => {
    fs.writeFileSync(readyPath + '.tmp', 'http://127.0.0.1:' + server.address().port + '/mcp');
    fs.renameSync(readyPath + '.tmp', readyPath);
  });
}
"#;

fn node() -> String {
    std::env::var("REVERIE_MCP_NODE").unwrap_or_else(|_| "node".into())
}

struct Fixture {
    root: PathBuf,
    _temporary: Option<tempfile::TempDir>,
    audit: PathBuf,
    ready: PathBuf,
    server: ServerConfig,
    child: Option<(Child, ProcessTree)>,
}

impl Fixture {
    fn stdio(mode: &str) -> Self {
        let temporary = match std::env::var_os("REVERIE_MCP_HEALTH_ARTIFACT_ROOT") {
            Some(root) => {
                fs::create_dir_all(&root).unwrap();
                tempfile::Builder::new()
                    .prefix(mode)
                    .tempdir_in(root)
                    .unwrap()
            }
            None => tempfile::tempdir().unwrap(),
        };
        let root = temporary.path().to_owned();
        let temporary = if std::env::var_os("REVERIE_MCP_HEALTH_ARTIFACT_ROOT").is_some() {
            let _ = temporary.keep();
            None
        } else {
            Some(temporary)
        };
        let script = root.join("fixture.cjs");
        let audit = root.join("audit.jsonl");
        let ready = root.join("ready.txt");
        fs::write(&script, FIXTURE).unwrap();
        let server = ServerConfig::parse(
            "health-fixture",
            "manual",
            &json!({"type":"stdio","command":node(),"args":[script,"stdio",audit,ready,mode],"trust":true,"timeout":1500}),
        )
        .unwrap();
        Self {
            root,
            _temporary: temporary,
            audit,
            ready,
            server,
            child: None,
        }
    }

    async fn http(mode: &str) -> Self {
        let mut fixture = Self::stdio(mode);
        let mut command = Command::new(&fixture.server.command);
        let mut arguments = fixture.server.args.clone();
        arguments[1] = "http".into();
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        fixture.child = Some(ProcessTree::spawn(&mut command).unwrap());
        let started = Instant::now();
        while !fixture.ready.is_file() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "HTTP fixture did not start: {}",
                fixture.root.display()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        fixture.server.transport = Transport::Http;
        fixture.server.endpoint = fs::read_to_string(&fixture.ready).unwrap();
        fixture.server.command.clear();
        fixture.server.args.clear();
        fixture
    }

    fn events(&self) -> Vec<Value> {
        match fs::read_to_string(&self.audit) {
            Ok(text) => text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => panic!("Cannot read fixture audit: {error}"),
        }
    }

    fn count(&self, method: &str) -> usize {
        self.events()
            .iter()
            .filter(|event| event["method"] == method)
            .count()
    }

    fn assert_no_tool_calls(&self) {
        assert_eq!(
            self.count("tools/call"),
            0,
            "Health executed a tool: {:?}",
            self.events()
        );
    }

    fn receipt(&self, label: &str) {
        let mut methods = BTreeMap::<String, usize>::new();
        for event in self.events() {
            if let Some(method) = event["method"].as_str() {
                *methods.entry(method.into()).or_default() += 1;
            }
        }
        println!(
            "MCP_HEALTH_RECEIPT {}",
            json!({"label":label,"root":self.root,"methods":methods,"deletes":self.events().iter().filter(|event|event["event"]=="http_delete").count(),"tools_call":self.count("tools/call")})
        );
    }

    async fn wait_for_method(&self, method: &str) {
        let started = Instant::now();
        while self.count(method) == 0 {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "Missing {method}: {:?}",
                self.events()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn assert_stdio_closed(&self) {
        let events = self.events();
        let pid = events
            .iter()
            .find(|event| event["event"] == "spawn")
            .unwrap()["pid"]
            .as_u64()
            .unwrap();
        let started = Instant::now();
        loop {
            let alive = std::process::Command::new(node()).args(["-e", "try { process.kill(Number(process.argv[1]),0); process.exit(0) } catch { process.exit(1) }", &pid.to_string()])
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success();
            if !alive {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "Probe child {pid} survived close"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn assert_http_closed(&self) {
        let events = self.events();
        let closed = events
            .iter()
            .filter(|event| event["event"] == "http_delete")
            .collect::<Vec<_>>();
        assert_eq!(
            closed.len(),
            1,
            "Temporary HTTP session was not closed: {events:?}"
        );
        assert_eq!(closed[0]["session"], "health-fixture-session");
    }

    async fn stop(&mut self) {
        if let Some((mut child, mut tree)) = self.child.take() {
            tree.stop().unwrap();
            child.wait().await.unwrap();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some((child, tree)) = self.child.as_mut() {
            let _ = tree.stop();
            let _ = child.start_kill();
        }
    }
}

fn notify() -> Notify {
    Arc::new(|_| {})
}

fn assert_complete(fixture: &Fixture, result: &Value, protocol: &str) {
    assert_eq!(result["servers"].as_array().unwrap().len(), 1);
    let server = &result["servers"][0];
    assert_eq!(server["server_id"], fixture.server.id());
    assert_eq!(server["status"], "ready");
    assert_eq!(server["protocol_version"], protocol);
    for field in ["tools", "resources", "resource_templates", "prompts"] {
        assert_eq!(server[field], 2, "{field}: {result}");
    }
    assert_eq!(fixture.count("initialize"), 1);
    assert_eq!(fixture.count("notifications/initialized"), 1);
    let initialize = fixture
        .events()
        .into_iter()
        .find(|event| event["method"] == "initialize")
        .unwrap();
    assert!(
        initialize["params"]["capabilities"]
            .get("sampling")
            .is_none()
    );
    assert!(
        initialize["params"]["capabilities"]
            .get("elicitation")
            .is_none()
    );
    for method in [
        "tools/list",
        "resources/list",
        "resources/templates/list",
        "prompts/list",
    ] {
        assert_eq!(fixture.count(method), 2, "{method}: {:?}", fixture.events());
        let pages = fixture
            .events()
            .into_iter()
            .filter(|event| event["method"] == method)
            .collect::<Vec<_>>();
        assert!(pages[0]["params"].get("cursor").is_none());
        assert_eq!(pages[1]["params"]["cursor"], "page-2");
    }
    fixture.assert_no_tool_calls();
}

#[tokio::test]
async fn http_health_initializes_pages_all_advertised_components_and_deletes_session() {
    let mut fixture = Fixture::http("new_protocol").await;
    let runtime = McpRuntime::new();
    let result = runtime
        .probe_approved(
            std::slice::from_ref(&fixture.server),
            &fixture.root,
            notify(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_complete(&fixture, &result, "2025-11-25");
    fixture.assert_http_closed();
    assert!(runtime.clients.lock().unwrap().active.is_empty());
    fixture.receipt("http_complete");
    fixture.stop().await;
}

#[tokio::test]
async fn stdio_health_initializes_pages_all_advertised_components_and_reaps_child() {
    let fixture = Fixture::stdio("valid");
    let runtime = McpRuntime::new();
    let result = runtime
        .probe_approved(
            std::slice::from_ref(&fixture.server),
            &fixture.root,
            notify(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_complete(&fixture, &result, "2025-06-18");
    fixture.assert_stdio_closed().await;
    assert!(runtime.clients.lock().unwrap().active.is_empty());
    fixture.receipt("stdio_complete");
}

#[tokio::test]
async fn health_rejects_duplicate_names_invalid_schemas_and_incomplete_advertised_discovery() {
    for mode in [
        "duplicate",
        "empty_name",
        "missing_name",
        "array_schema",
        "missing_schema",
        "bad_schema",
        "external_schema",
        "bad_page",
        "bad_cursor",
        "repeat_cursor",
        "list_error",
    ] {
        let mut fixture = Fixture::http(mode).await;
        let runtime = McpRuntime::new();
        assert!(
            runtime
                .probe_approved(
                    std::slice::from_ref(&fixture.server),
                    &fixture.root,
                    notify(),
                    &CancellationToken::new()
                )
                .await
                .is_err(),
            "Health accepted {mode}"
        );
        fixture.assert_http_closed();
        fixture.assert_no_tool_calls();
        assert!(runtime.clients.lock().unwrap().active.is_empty());
        fixture.receipt(mode);
        fixture.stop().await;
    }
}

#[tokio::test]
async fn health_rejects_bad_http_and_stdio_handshakes_and_closes_temporary_clients() {
    for mode in [
        "bad_protocol",
        "missing_protocol",
        "bad_capabilities",
        "bad_jsonrpc",
        "wrong_id",
    ] {
        for http in [false, true] {
            let mut fixture = if http {
                Fixture::http(mode).await
            } else {
                Fixture::stdio(mode)
            };
            let runtime = McpRuntime::new();
            assert!(
                runtime
                    .probe_approved(
                        std::slice::from_ref(&fixture.server),
                        &fixture.root,
                        notify(),
                        &CancellationToken::new()
                    )
                    .await
                    .is_err(),
                "Health accepted {mode}"
            );
            assert_eq!(fixture.count("initialize"), 1);
            assert_eq!(fixture.count("notifications/initialized"), 0);
            assert_eq!(fixture.count("tools/list"), 0);
            fixture.assert_no_tool_calls();
            if http {
                fixture.assert_http_closed();
            } else {
                fixture.assert_stdio_closed().await;
            }
            fixture.receipt(mode);
            fixture.stop().await;
        }
    }
}

#[tokio::test]
async fn health_preflight_precancel_and_shutdown_do_not_spawn_candidate() {
    for reason in [
        "disabled",
        "untrusted",
        "credential",
        "cancelled",
        "shutdown",
        "missing_project",
    ] {
        let mut fixture = Fixture::stdio("valid");
        let runtime = McpRuntime::new();
        let cancel = CancellationToken::new();
        match reason {
            "disabled" => fixture.server.enabled = false,
            "untrusted" => fixture.server.trusted = false,
            "credential" => {
                fixture.server.credential_ref = Some("unresolved-fixture-credential".into())
            }
            "cancelled" => cancel.cancel(),
            "shutdown" => runtime.cancel_all(),
            _ => {}
        }
        let project = if reason == "missing_project" {
            fixture.root.join("missing-project")
        } else {
            fixture.root.clone()
        };
        assert!(
            runtime
                .probe_approved(
                    std::slice::from_ref(&fixture.server),
                    &project,
                    notify(),
                    &cancel
                )
                .await
                .is_err(),
            "Health accepted {reason}"
        );
        assert!(
            !fixture.audit.exists(),
            "Preflight {reason} spawned the candidate: {:?}",
            fixture.events()
        );
        assert!(runtime.clients.lock().unwrap().active.is_empty());
        fixture.receipt(reason);
    }
}

#[tokio::test]
async fn health_preflights_the_whole_candidate_batch_before_spawning_any_client() {
    let approved = Fixture::stdio("valid");
    let mut untrusted = Fixture::stdio("valid");
    untrusted.server.name = "untrusted-second".into();
    untrusted.server.trusted = false;
    let runtime = McpRuntime::new();
    assert!(
        runtime
            .probe_approved(
                &[approved.server.clone(), untrusted.server.clone()],
                &approved.root,
                notify(),
                &CancellationToken::new()
            )
            .await
            .is_err()
    );
    let spawned = approved.audit.exists() || untrusted.audit.exists();
    approved.assert_no_tool_calls();
    untrusted.assert_no_tool_calls();
    if approved.audit.exists() {
        approved.assert_stdio_closed().await;
    }
    approved.receipt("batch_preflight_first");
    untrusted.receipt("batch_preflight_second");
    assert!(
        !spawned,
        "A candidate was spawned before a later unapproved configuration was rejected"
    );
}

#[tokio::test]
async fn health_rejects_duplicate_server_identity_before_any_spawn() {
    let first = Fixture::stdio("valid");
    let second = Fixture::stdio("valid");
    assert_eq!(first.server.id(), second.server.id());
    assert_ne!(
        first.server.fingerprint().unwrap(),
        second.server.fingerprint().unwrap()
    );
    let runtime = McpRuntime::new();
    assert!(
        runtime
            .probe_approved(
                &[first.server.clone(), second.server.clone()],
                &first.root,
                notify(),
                &CancellationToken::new()
            )
            .await
            .is_err()
    );
    assert!(!first.audit.exists());
    assert!(!second.audit.exists());
    assert!(runtime.clients.lock().unwrap().active.is_empty());
    first.receipt("duplicate_server_first");
    second.receipt("duplicate_server_second");
}

#[tokio::test]
async fn successful_and_failed_probes_preserve_active_client_and_generation() {
    let active = Fixture::stdio("valid");
    let runtime = McpRuntime::new();
    let cancel = CancellationToken::new();
    let original = runtime
        .discover(
            std::slice::from_ref(&active.server),
            &active.root,
            &BTreeMap::new(),
            notify(),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(original.tools.len(), 2);
    let before = runtime
        .clients
        .lock()
        .unwrap()
        .active
        .iter()
        .map(|(key, client)| (key.clone(), client.clone()))
        .collect::<Vec<_>>();
    assert_eq!(before.len(), 1);
    for mode in ["valid", "duplicate"] {
        let mut candidate = Fixture::http(mode).await;
        assert_eq!(candidate.server.id(), active.server.id());
        assert_ne!(
            candidate.server.fingerprint().unwrap(),
            active.server.fingerprint().unwrap()
        );
        let result = runtime
            .probe_approved(
                std::slice::from_ref(&candidate.server),
                &active.root,
                notify(),
                &cancel,
            )
            .await;
        assert_eq!(result.is_ok(), mode == "valid");
        {
            let registry = runtime.clients.lock().unwrap();
            assert_eq!(registry.active.len(), 1);
            assert!(Arc::ptr_eq(
                registry.active.get(&before[0].0).unwrap(),
                &before[0].1
            ));
            assert!(registry.retired.is_empty());
        }
        let after = runtime
            .discover(
                std::slice::from_ref(&active.server),
                &active.root,
                &BTreeMap::new(),
                notify(),
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(
            original.servers[0]["generation"],
            after.servers[0]["generation"]
        );
        assert_eq!(
            active.count("initialize"),
            1,
            "Active client was restarted by probe"
        );
        active.assert_no_tool_calls();
        candidate.assert_no_tool_calls();
        candidate.assert_http_closed();
        candidate.receipt(mode);
        candidate.stop().await;
    }
    runtime.close().await;
    active.assert_stdio_closed().await;
    active.receipt("active_preserved");
}

#[tokio::test]
async fn cancelling_running_health_closes_http_and_stdio_without_tool_execution() {
    for (http, shutdown) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut fixture = if http {
            Fixture::http("hang").await
        } else {
            Fixture::stdio("hang")
        };
        let runtime = Arc::new(McpRuntime::new());
        let cancel = CancellationToken::new();
        let pending_runtime = runtime.clone();
        let pending_cancel = cancel.clone();
        let project = fixture.root.clone();
        let server = fixture.server.clone();
        let pending = tokio::spawn(async move {
            pending_runtime
                .probe_approved(&[server], &project, notify(), &pending_cancel)
                .await
        });
        fixture.wait_for_method("tools/list").await;
        if shutdown {
            runtime.cancel_all();
        } else {
            cancel.cancel();
        }
        let outcome = tokio::time::timeout(Duration::from_secs(3), pending)
            .await
            .unwrap()
            .unwrap();
        assert!(outcome.is_err());
        if http {
            fixture.assert_http_closed();
        } else {
            fixture.assert_stdio_closed().await;
        }
        fixture.assert_no_tool_calls();
        assert!(runtime.clients.lock().unwrap().active.is_empty());
        fixture.receipt(if shutdown {
            "running_shutdown"
        } else {
            "running_cancel"
        });
        fixture.stop().await;
    }
}
