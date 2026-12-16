use super::{EventSink, KernelHost, RunControl, lock};
use crate::{Result, models, modes::aio};
use reverie_protocol::Reply;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};
use uuid::Uuid;

pub(super) fn task_authority(
    store: &crate::session::SessionStore,
    session: &str,
    metadata: &serde_json::Map<String, Value>,
) -> Result<Option<Value>> {
    use rusqlite::OptionalExtension;
    if session == aio::MAINLINE
        || (!metadata.contains_key("task_id") && !session.starts_with("aio-task-"))
    {
        return Ok(None);
    }
    let event: Option<(String,String)> = store.db.query_row(
        "SELECT t.id,e.payload FROM aio_tasks t JOIN aio_events e ON e.id=t.id AND e.branch=t.branch AND e.kind='task.created' JOIN conversations c ON c.id=t.branch WHERE t.branch=? AND c.deleted=0 AND t.configuration=json_extract(e.payload,'$.configuration')",
        [session], |row|Ok((row.get(0)?,row.get(1)?)),
    ).optional()?;
    let Some((id, raw)) = event else {
        if metadata.get("task_id").is_some() {
            return Err("AiO task authority is unavailable or inconsistent.".into());
        }
        return Ok(None);
    };
    let mut event: Value = serde_json::from_str(&raw)?;
    if metadata.get("task_id").and_then(Value::as_str) != Some(id.as_str())
        || metadata.get("parent").and_then(Value::as_str) != Some(aio::MAINLINE)
    {
        return Err(
            "AiO task branch identity no longer matches its durable creation record.".into(),
        );
    }
    let actor = event["actor"]
        .as_str()
        .unwrap_or_else(|| {
            if event["configuration"]["settings"]["mode"] == "aio" {
                "main"
            } else {
                "worker"
            }
        })
        .to_owned();
    if !matches!(actor.as_str(), "main" | "worker")
        || metadata.get("executor_role").and_then(Value::as_str) != Some(actor.as_str())
    {
        return Err("AiO task executor role conflicts with its creation record.".into());
    }
    if !matches!(event["runType"].as_str(), Some("prompt" | "review")) {
        return Err("AiO task has no supported saved execution role.".into());
    }
    event["actor"] = json!(actor);
    Ok(Some(event))
}

pub enum PendingAioDecision {
    Finished(Value),
    Model(Box<AioModelDecision>),
}
pub struct AioModelDecision {
    id: String,
    root: PathBuf,
    observation: Value,
    workspaces: Vec<String>,
    context: Value,
    revision: u64,
    snapshot: Value,
    configuration: Value,
    model: Value,
    urgent: bool,
    control: Arc<RunControl>,
}

fn observation(
    state: &Value,
    payload: &Value,
    available: bool,
    read: impl FnOnce(&[u32]) -> Option<Value>,
) -> Value {
    if !available {
        return json!({"observation":null,"available":false,"status":"unsupported_platform"});
    }
    if state["enabled"] != true || state["proactive"] != true || state["paused"] == true {
        return json!({"observation":null,"available":true,"status":"inactive"});
    }
    let excluded = payload["excludePids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pid| pid.as_u64().and_then(|pid| u32::try_from(pid).ok()))
        .collect::<Vec<_>>();
    let Some(foreground) = read(&excluded) else {
        return json!({"observation":null,"available":true,"status":"filtered"});
    };
    json!({"observation":{
        "foreground":foreground,
        "idle_seconds":payload["idleSeconds"].as_u64().unwrap_or(0),
        "observed_at":chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
        "source":"win32-foreground",
        "event_id":format!("aio-observation-{}",Uuid::new_v4().simple()),
    },"available":true,"status":"observed"})
}

fn decision_capabilities(observation_available: bool, execution_available: bool) -> Value {
    let mut modes = vec!["reverie", "reverie-atlas", "writer"];
    if execution_available {
        modes.push("aio");
    }
    json!({
        "desktop_observation":observation_available,
        "desktop_execution":execution_available,
        "desktop_capability_status":if execution_available { "available" }
            else if observation_available { "native_execution_unavailable" }
            else { "unsupported_platform" },
        "decision_tools":false,
        "available_task_modes":modes,
    })
}

fn validate_task_capabilities(decision: &Value, desktop_execution: bool) -> Result<()> {
    for task in decision["tasks"].as_array().into_iter().flatten() {
        if let Ok(mode) = crate::modes::normalize(task["mode"].as_str().unwrap_or("reverie"))
            && (mode == "reverie-gamer" || (mode == "aio" && !desktop_execution))
        {
            return Err("This decision requires a native desktop or Gamer runtime that is not available; no task was queued.".into());
        }
    }
    Ok(())
}

impl KernelHost {
    pub(super) fn is_aio_action(action: &str) -> bool {
        matches!(
            action,
            "aioState"
                | "aioControl"
                | "aioObserve"
                | "aioMessages"
                | "aioPendingSignals"
                | "aioAcknowledgeSignal"
                | "aioPendingTasks"
                | "aioRecoverHost"
                | "aioMessageState"
                | "aioReply"
                | "aioTaskState"
                | "aioMemory"
        )
    }
    fn aio_store(&self) -> Result<MutexGuard<'_, Option<aio::AioStore>>> {
        let app = lock(&self.kernel)?.app_root.clone();
        let mut store = lock(&self.aio)?;
        if store.is_none() {
            *store = Some(aio::AioStore::open(&app)?);
        }
        Ok(store)
    }
    pub(super) fn aio_action(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        if payload["assistantId"] != "aio" {
            return Err("AiO requests require assistantId=aio.".into());
        }
        let snapshot = if action == "aioControl" && payload["enable"] == true {
            let mut kernel = lock(&self.kernel)?;
            if let Some(root) = payload["projectRoot"].as_str() {
                kernel.configure_project(root)?;
            }
            Some(models::capture(&kernel.scoped_effective()?))
        } else {
            None
        };
        let result = {
            let mut store = self.aio_store()?;
            let store = store.as_mut().expect("aio_store initializes the store");
            if let Some(snapshot) = snapshot {
                Ok(("aio.state", json!({"aio":store.enable(&snapshot)?})))
            } else if action == "aioObserve" {
                Ok((
                    "aio.observation",
                    observation(&store.state()?, payload, cfg!(windows), |excluded| {
                        #[cfg(windows)]
                        {
                            reverie_platform::desktop::observe_foreground(excluded)
                                .map(|sample| json!(sample.foreground))
                        }
                        #[cfg(not(windows))]
                        {
                            let _ = excluded;
                            None
                        }
                    }),
                ))
            } else {
                store.handle(action, payload)
            }
        }?;
        if action == "aioControl"
            && (result.1["aio"]["enabled"] == false || result.1["aio"]["paused"] == true)
        {
            let disable = result.1["aio"]["enabled"] == false;
            for control in lock(&self.active)?.values().filter(|control| {
                control.assistant && (disable || control.session_id == aio::MAINLINE)
            }) {
                control.request_cancel()?;
            }
        }
        Ok(result)
    }
    pub fn begin_aio_decision(&self, payload: &Value) -> Result<PendingAioDecision> {
        if payload["assistantId"] != "aio" {
            return Err("AiO decisions require assistantId=aio.".into());
        }
        let observation = payload["observation"]
            .as_object()
            .cloned()
            .map(Value::Object)
            .ok_or("AiO observation must be an object.")?;
        let event = observation["event_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("AiO decisions require a stable observation event_id.")?;
        let workspaces = payload["workspaces"]
            .as_array()
            .ok_or("AiO decisions require an explicit workspace list.")?
            .iter()
            .map(|value| {
                let path = value.as_str().ok_or("AiO workspace must be text.")?;
                Ok(
                    crate::config::canonical_project(std::path::Path::new(path))?
                        .to_string_lossy()
                        .into_owned(),
                )
            })
            .collect::<Result<Vec<_>>>()?;
        let urgent = payload["urgent"].as_bool().unwrap_or(false);
        let mut active = lock(&self.active)?;
        if active
            .values()
            .any(|control| control.assistant && control.session_id == aio::MAINLINE)
        {
            return Err("An AiO mainline operation is already active.".into());
        }
        let (root, defaults) = {
            let kernel = lock(&self.kernel)?;
            (kernel.project_root.clone(), kernel.global_effective()?)
        };
        let (state, snapshot, context) = {
            let mut store = self.aio_store()?;
            let store = store.as_mut().unwrap();
            if store.accepted(event)? {
                return Ok(PendingAioDecision::Finished(
                    json!({"speech":"","tasks":[],"memories":[],"skipped":"already_accepted"}),
                ));
            }
            let state = store.state()?;
            if state["enabled"] != true
                || state["paused"] == true
                || (!urgent && state["proactive"] != true)
            {
                return Ok(PendingAioDecision::Finished(
                    json!({"speech":"","tasks":[],"memories":[],"skipped":"disabled_or_paused"}),
                ));
            }
            (state, store.configuration()?, store.context(&observation)?)
        };
        if !urgent
            && lock(&self.aio_last_decision)?
                .as_ref()
                .is_some_and(|last| last.elapsed().as_secs() < 60)
        {
            return Ok(PendingAioDecision::Finished(
                json!({"speech":"","tasks":[],"memories":[],"skipped":"throttled"}),
            ));
        }
        let configuration = models::resolve(&defaults, &snapshot)?;
        let mut model = models::active_for_execution(&configuration)?
            .ok_or("Select an available AiO model before making a decision.")?;
        let maximum = model["max_output_tokens"]
            .as_u64()
            .or(model["max_tokens"].as_u64())
            .unwrap_or(4096)
            .min(4096);
        model["max_output_tokens"] = json!(maximum);
        model["max_tokens"] = json!(maximum);
        let id = format!("aio-decision-{}", Uuid::new_v4().simple());
        let control = Arc::new(RunControl {
            commit_gate: Default::default(),
            output: Default::default(),
            cancel: self.context_cancel.child_token(),
            pause_phase: Mutex::new(super::PausePhase::Running),
            pause_changed: Default::default(),
            session_id: aio::MAINLINE.into(),
            project_root: root.clone(),
            assistant: true,
            approval_ready: Default::default(),
            approvals: Mutex::new(HashMap::new()),
            questions: Mutex::new(HashMap::new()),
            shutdown_question: Default::default(),
            pause_for_resume: Default::default(),
        });
        let revision = state["native_revision"]
            .as_u64()
            .ok_or("AiO state revision is missing.")?;
        active.insert(id.clone(), control.clone());
        *lock(&self.aio_last_decision)? = Some(Instant::now());
        Ok(PendingAioDecision::Model(Box::new(AioModelDecision {
            id,
            root,
            observation,
            workspaces,
            context,
            revision,
            snapshot,
            configuration,
            model,
            urgent,
            control,
        })))
    }
    pub async fn complete_aio_decision(
        &self,
        id: Value,
        pending: PendingAioDecision,
        sink: EventSink,
    ) -> Reply {
        let result = match pending {
            PendingAioDecision::Finished(value) => Ok(value),
            PendingAioDecision::Model(pending) => {
                let result = self.aio_model(&pending, sink).await;
                if let Ok(mut active) = self.active.lock() {
                    active.remove(&pending.id);
                }
                result
            }
        };
        match result {
            Ok(decision) => Reply::new(
                Some(id),
                "aio.decision",
                serde_json::Map::from_iter([("decision".into(), decision)]),
            ),
            Err(error) => Reply::error(id, error),
        }
    }
    async fn aio_model(&self, pending: &AioModelDecision, sink: EventSink) -> Result<Value> {
        let emit = |mut event: Value| {
            event["assistant_id"] = json!("aio");
            event["project_root"] = json!(pending.root);
            event["session_id"] = json!(aio::MAINLINE);
            event["run_id"] = json!(pending.id);
            sink(event);
        };
        emit(json!({"type":"aio.decision.started","event_id":pending.observation["event_id"]}));
        let desktop_execution = super::computer::execution_available(&pending.configuration);
        let user = json!({"observation":pending.observation,"workspaces":pending.workspaces,"context":pending.context,"capabilities":decision_capabilities(cfg!(windows),desktop_execution)});
        let mut messages = vec![
            json!({"role":"system","content":aio::decision_rules()}),
            json!({"role":"user","content":serde_json::to_string(&user)?}),
        ];
        for attempt in 0..=2 {
            let raw = self
                .text_model(
                    &pending.model,
                    &pending.configuration,
                    &messages,
                    &pending.control.cancel,
                    &emit,
                    false,
                )
                .await?;
            if pending.control.cancel.is_cancelled() {
                return Err("AiO decision cancelled before persistent effects.".into());
            }
            match aio::parse_decision(&raw) {
                Ok(decision)=>{
                    validate_task_capabilities(&decision, desktop_execution)?;
                    let result={let mut store=self.aio_store()?;store.as_mut().unwrap().accept_decision(&decision,&pending.observation,&pending.workspaces,&pending.snapshot,pending.revision,pending.urgent)?};
                    emit(json!({"type":"aio.decision.finished","event_id":pending.observation["event_id"]}));return Ok(result);
                }
                Err(error) if attempt<2=>{
                    messages.push(json!({"role":"assistant","content":raw}));messages.push(json!({"role":"user","content":format!("Return one valid decision JSON object matching the declared speech/tasks/memories contract. No tool calls. Validation error: {error}")}));
                }
                Err(error)=>return Err(format!("AiO decision remained invalid after two JSON repair attempts; no tasks or memories were committed: {error}").into()),
            }
        }
        unreachable!("the bounded decision loop always returns")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn investigation_task_permissions_come_from_the_saved_role_before_any_tool_effect() {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let kernel =
            crate::Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        crate::config::atomic_json(&kernel.config.path,&json!({"mode":"reverie","auto_index":false,
            "active_model_source":"standard","active_model_index":0,"models":[{"model":"fixture","profile_id":"fixture","provider":"openai-chat","base_url":"http://127.0.0.1:1"}],
            "security":{"permission_mode":"full_access","permission_level":"full_control"}})).unwrap();
        let snapshot = models::capture(&kernel.scoped_effective().unwrap());
        let mut store = aio::AioStore::open(app.path()).unwrap();
        store.enable(&snapshot).unwrap();
        let revision = store.state().unwrap()["native_revision"].as_u64().unwrap();
        let root = crate::config::canonical_project(project.path()).unwrap();
        let accepted = store.accept_decision(&json!({"speech":"","memories":[],"tasks":[{
            "workspace":root,"actor":"worker","mode":"reverie","role":"investigate",
            "prompt":"  Inspect exact evidence\r\n保留原文  ","acceptance":"  Read only\r\n不得修改  "}]}),
            &json!({"event_id":"readonly-native-test"}),&[root.to_str().unwrap().into()],&snapshot,revision,true).unwrap();
        let task = &accepted["tasks"][0];
        drop(store);
        let host = KernelHost::new(kernel);
        let pending = host.begin_prompt(&json!({"assistantId":"aio","projectRoot":root,
            "sessionId":task["branch"],"prompt":task["prompt"],"promptAlreadySaved":true,
            "configuration":task["configuration"],"actor":"main","executor_role":"main","runType":"prompt","noIndex":true})).unwrap();
        assert_eq!(
            pending.run.config["security"]["permission_level"],
            "read_only"
        );
        let args = json!({"path":"must-not-exist.txt","content":"forbidden side effect"});
        let call = crate::provider::ToolCall {
            id: "readonly-forged-write".into(),
            name: "create_file".into(),
            arguments: args.to_string(),
        };
        let result = host
            .start_tool(
                &pending.run,
                &pending.control,
                &call,
                &args,
                None,
                &mut std::collections::VecDeque::new(),
                &|_| {},
            )
            .await;
        assert!(result.unwrap_err().to_string().contains("permission"));
        assert!(!root.join("must-not-exist.txt").exists());
        let saved = lock(&pending.run.store)
            .unwrap()
            .list_runs(&pending.run.session, 10)
            .unwrap();
        assert_eq!(saved[0]["request"]["actor"], "worker");
        assert_eq!(saved[0]["request"]["runType"], "review");
        assert_eq!(saved[0]["request"]["acceptance"], task["acceptance"]);
    }
    use std::{
        sync::{TryLockError, mpsc},
        thread,
        time::Duration,
    };

    #[test]
    fn observation_controls_gate_the_native_reader() {
        for state in [
            json!({"enabled":false,"proactive":true,"paused":false}),
            json!({"enabled":true,"proactive":false,"paused":false}),
            json!({"enabled":true,"proactive":true,"paused":true}),
        ] {
            let result = observation(&state, &json!({}), true, |_| {
                panic!("inactive AiO must not inspect the foreground window")
            });
            assert!(result["observation"].is_null());
            assert_eq!(result["available"], true);
            assert_eq!(result["status"], "inactive");
        }
        let result = observation(&json!({}), &json!({}), false, |_| {
            panic!("unsupported hosts must not inspect the foreground window")
        });
        assert_eq!(result["available"], false);
        assert_eq!(result["status"], "unsupported_platform");
    }

    #[test]
    fn observations_keep_native_metadata_and_generate_unique_host_event_ids() {
        let state = json!({"enabled":true,"proactive":true,"paused":false});
        let foreground = json!({"name":"Fixture","pid":123,"window_title":"原文 😀"});
        let payload = json!({"excludePids":[456],"idleSeconds":17,"event_id":"forged"});
        let first = observation(&state, &payload, true, |excluded| {
            assert_eq!(excluded, [456]);
            Some(foreground.clone())
        });
        let second = observation(&state, &payload, true, |_| Some(Value::Null));
        assert_eq!(first["observation"]["foreground"], foreground);
        assert_eq!(first["observation"]["idle_seconds"], 17);
        assert_eq!(first["observation"]["source"], "win32-foreground");
        assert!(first["observation"]["observed_at"].as_f64().unwrap() > 0.0);
        let event = first["observation"]["event_id"].as_str().unwrap();
        assert!(event.starts_with("aio-observation-"));
        assert_ne!(event, "forged");
        assert_ne!(
            first["observation"]["event_id"],
            second["observation"]["event_id"]
        );
        assert!(second["observation"]["foreground"].is_null());
        let filtered = observation(&state, &payload, true, |_| None);
        assert!(filtered["observation"].is_null());
        assert_eq!(filtered["status"], "filtered");
    }

    #[test]
    fn task_capabilities_require_the_runtime_and_keep_gamer_unavailable() {
        for available in [false, true] {
            let capabilities = decision_capabilities(true, available);
            assert_eq!(capabilities["desktop_observation"], true);
            assert_eq!(capabilities["desktop_execution"], available);
            assert_eq!(
                capabilities["available_task_modes"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("aio")),
                available
            );
            assert!(
                validate_task_capabilities(&json!({"tasks":[{"mode":"reverie-gamer"}]}), available)
                    .is_err()
            );
            assert!(
                validate_task_capabilities(&json!({"tasks":[{"mode":"reverie"}]}), available)
                    .is_ok()
            );
        }
        let main = json!({"tasks":[{"mode":"aio","actor":"main"}]});
        assert!(validate_task_capabilities(&main, false).is_err());
        assert!(validate_task_capabilities(&main, true).is_ok());
        assert_eq!(
            decision_capabilities(false, false)["desktop_capability_status"],
            "unsupported_platform"
        );
    }

    #[test]
    fn aio_control_pause_and_disable_wait_for_the_active_context_commit() {
        for changes in [json!({"paused":true}), json!({"enabled":false})] {
            let directory = tempfile::Builder::new()
                .prefix("aio-commit-")
                .tempdir_in(env!("CARGO_MANIFEST_DIR"))
                .unwrap();
            let kernel = crate::Kernel::with_app_root(
                directory.path().to_owned(),
                directory.path().to_owned(),
            )
            .unwrap();
            let host = Arc::new(KernelHost::new(kernel));
            host.aio_action("aioControl", &json!({"assistantId":"aio","enable":true}))
                .unwrap();
            let control = Arc::new(RunControl {
                cancel: tokio_util::sync::CancellationToken::new(),
                commit_gate: Default::default(),
                output: Default::default(),
                pause_phase: Mutex::new(super::super::PausePhase::Running),
                pause_changed: Default::default(),
                session_id: aio::MAINLINE.into(),
                project_root: host.project_root().unwrap(),
                assistant: true,
                approval_ready: Default::default(),
                approvals: Mutex::new(HashMap::new()),
                questions: Mutex::new(HashMap::new()),
                shutdown_question: Default::default(),
                pause_for_resume: Default::default(),
            });
            lock(&host.active)
                .unwrap()
                .insert("active-aio-context".into(), control.clone());
            let commit = lock(&control.commit_gate).unwrap();
            let (started_sender, started_receiver) = mpsc::channel();
            let (finished_sender, finished_receiver) = mpsc::channel();
            let worker_host = host.clone();
            let request = reverie_protocol::Request {
                id: json!("aio-control-commit-check"),
                action: "aioControl".into(),
                payload: json!({"assistantId":"aio","changes":changes.clone()}),
            };
            let worker = thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                started_sender.send(()).unwrap();
                let reply = runtime.block_on(worker_host.dispatch(request, Arc::new(|_| {})));
                finished_sender.send(reply).unwrap();
            });
            started_receiver
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut premature_reply = None;
            let entered_cancel = loop {
                if let Ok(reply) = finished_receiver.try_recv() {
                    premature_reply = Some(reply);
                    break false;
                }
                if control.cancel.is_cancelled() || Instant::now() >= deadline {
                    break false;
                }
                match host.active.try_lock() {
                    Err(TryLockError::WouldBlock) => break true,
                    Err(TryLockError::Poisoned(_)) => break false,
                    Ok(active) => drop(active),
                }
                thread::yield_now();
            };
            let waited_for_commit = if entered_cancel {
                match finished_receiver.recv_timeout(Duration::from_millis(50)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => true,
                    Ok(reply) => {
                        premature_reply = Some(reply);
                        false
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => false,
                }
            } else {
                false
            };
            let unchanged_during_commit = !control.cancel.is_cancelled();
            drop(commit);
            let reply = premature_reply
                .map(Ok)
                .unwrap_or_else(|| finished_receiver.recv_timeout(Duration::from_secs(5)));
            worker.join().unwrap();
            let reply = reply.unwrap();
            assert!(
                entered_cancel,
                "The actual aioControl did not reach cancellation: {reply:?}"
            );
            assert!(
                waited_for_commit,
                "aioControl completed while the commit was still locked"
            );
            assert!(
                unchanged_during_commit,
                "AiO cancellation changed before commit release"
            );
            assert_eq!(reply.kind, "aio.state");
            for (key, expected) in changes.as_object().unwrap() {
                assert_eq!(&reply.fields["aio"][key], expected);
            }
            assert!(control.cancel.is_cancelled());
        }
    }
}
