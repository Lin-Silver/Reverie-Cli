use super::*;
use wire::RequestOptions;

fn task_key(session: &Session, id: &str) -> TaskKey {
    (
        session.descriptor.provider_id.clone(),
        session.descriptor.service_id.clone(),
        id.trim().into(),
    )
}
fn current(state: &State, session: &Arc<Session>) -> bool {
    !state.closed
        && state
            .sessions
            .get(&(
                session.descriptor.provider_id.clone(),
                session.descriptor.service_id.clone(),
            ))
            .is_some_and(|s| Arc::ptr_eq(s, session))
}
fn terminal(task: &Value) -> bool {
    task["cancelled"] == true
        || task["status"]["running"] == false
        || [
            "completed",
            "succeeded",
            "success",
            "failed",
            "cancelled",
            "canceled",
            "stopped",
            "finished",
            "done",
            "error",
        ]
        .contains(&text(&task["status"]["state"]).to_lowercase().as_str())
}
fn prune(state: &mut State, session: &Session) {
    let mut terminal = state
        .tasks
        .iter()
        .filter(|((p, s, _), entry)| {
            p == &session.descriptor.provider_id
                && s == &session.descriptor.service_id
                && terminal(&entry.value)
        })
        .map(|(key, entry)| (entry.sequence, key.clone()))
        .collect::<Vec<_>>();
    terminal.sort();
    let remove = terminal.len().saturating_sub(64);
    for (_, key) in terminal.into_iter().take(remove) {
        state.tasks.remove(&key);
    }
}

impl RatsRuntime {
    pub(super) fn remember_task(
        &self,
        session: &Arc<Session>,
        task: &Value,
        result: &Value,
    ) -> RatsResult<()> {
        let id = text(&task["task_id"]);
        if id.is_empty() {
            return Err(failure("invalid_task"));
        }
        let mut state = lock(&self.state)?;
        if !current(&state, session) {
            return Err(failure("session_unavailable"));
        }
        let key = task_key(session, id);
        if !state.tasks.contains_key(&key) {
            state.task_sequence += 1;
            let sequence = state.task_sequence;
            state.tasks.insert(key.clone(),TaskEntry{sequence,value:json!({"provider_id":session.descriptor.provider_id,"service_id":session.descriptor.service_id,"task_id":id,"cursor":0,"log_cursor":0,"events":[],"error":""})});
        }
        let value = &mut state.tasks.get_mut(&key).unwrap().value;
        for field in [
            "tool",
            "status_operation",
            "cancel_operation",
            "deadline_msec",
            "first_event_sequence",
            "next_event_sequence",
        ] {
            if let Some(field_value) = task.get(field) {
                value[field] = field_value.clone();
            }
        }
        value["start_result"] = result.clone();
        value["error"] = json!("");
        prune(&mut state, session);
        Ok(())
    }
    #[allow(clippy::too_many_arguments)] // Keeps the frozen service/task/provider action boundary explicit.
    fn task_request(
        &self,
        service: &str,
        id: &str,
        provider: &str,
        role: &str,
        args: Value,
        deadline: Option<u64>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        let started = Instant::now();
        let budget = deadline.map(Duration::from_millis);
        let caller_cancel = cancel;
        let bounded_cancel = || caller_cancel() || budget.is_some_and(|d| started.elapsed() >= d);
        let cancel = &bounded_cancel;
        let result = (|| {
            check(cancel)?;
            let session = self.session(service, provider)?;
            if deadline.is_some_and(|d| d > session.capabilities.limit("deadline_ms")) {
                return Err(failure("invalid_request_options"));
            }
            let _io = cancellable_lock(&session.io, cancel)?;
            self.require_current(&session)?;
            let key = task_key(&session, id);
            let (sequence, cached) = {
                let state = lock(&self.state)?;
                if !current(&state, &session) {
                    return Err(failure("session_unavailable"));
                }
                let entry = state
                    .tasks
                    .get(&key)
                    .ok_or_else(|| failure("task_unavailable"))?;
                (entry.sequence, entry.value.clone())
            };
            let mut args = args;
            if role == "task.events" {
                if !session.capabilities.features.contains("task.events") {
                    return Err(failure("task_events_unavailable"));
                }
                let limit = args["limit"].as_u64().unwrap_or(0);
                if limit == 0 || limit > session.capabilities.limit("task_events") {
                    return Err(failure("invalid_task_limit"));
                }
                if args["cursor"].is_null() {
                    args["cursor"] = cached["cursor"].clone();
                }
            }
            if role == "task.cancel" && !session.capabilities.features.contains("task.cancel") {
                return Err(failure("task_cancel_unavailable"));
            }
            let actual_role = if role == "task.logs" {
                "tool.call"
            } else {
                role
            };
            if role == "task.logs" {
                let limit = args["limit"].as_u64().unwrap_or(0);
                if limit == 0 || limit > 65536 {
                    return Err(failure("invalid_task_limit"));
                }
                if args["cursor"].is_null() {
                    args["cursor"] = cached["log_cursor"].clone();
                }
                let definitions =
                    self.fetch_descriptions(&session, &["logs.read".into()], cancel)?;
                if definitions.is_empty() {
                    return Err(failure("task_logs_unavailable"));
                }
                catalog::validate_tool_arguments(&definitions[0], &args)?;
                args = json!({"name":"logs.read","arguments":args,"dry_run":false});
            }
            let result = self.session_request(
                &session,
                actual_role,
                args,
                RequestOptions {
                    timeout: Some(Duration::from_secs(12)),
                    deadline_ms: budget
                        .map(|d| d.saturating_sub(started.elapsed()).as_millis() as u64),
                    ..Default::default()
                },
                cancel,
            );
            let mut state = lock(&self.state)?;
            if !current(&state, &session) {
                return Err(failure("session_unavailable"));
            }
            let entry = state
                .tasks
                .get_mut(&key)
                .filter(|e| e.sequence == sequence)
                .ok_or_else(|| failure("task_unavailable"))?;
            let result = match result {
                Ok(v) => v,
                Err(e) => {
                    entry.value["error"] = json!(e.code);
                    return Err(e);
                }
            };
            let task = &mut entry.value;
            task["error"] = json!("");
            let returned = match role {
                "task.status" => {
                    task["status"] = result.clone();
                    if let Some(cursor) = result["next_cursor"].as_u64() {
                        task["cursor"] = json!(cursor);
                    }
                    result
                }
                "task.events" => {
                    let mut events = array(&task["events"]).to_vec();
                    events.extend_from_slice(array(&result["events"]));
                    let remove = events.len().saturating_sub(128);
                    events.drain(..remove);
                    task["events"] = json!(events);
                    let cursor = result["next_cursor"]
                        .as_u64()
                        .unwrap_or_else(|| task["cursor"].as_u64().unwrap_or(0));
                    task["cursor"] = json!(cursor);
                    task["next_event_sequence"] = json!(
                        task["next_event_sequence"]
                            .as_u64()
                            .unwrap_or(0)
                            .max(cursor.saturating_add(1))
                    );
                    task["truncated"] = json!(result["truncated"] == true);
                    result
                }
                "task.cancel" => {
                    task["status"] = result["output"].clone();
                    task["cancelled"] = json!(result["cancelled"] == true);
                    result
                }
                "task.logs" => {
                    let mut output = if result["output"].is_object() {
                        result["output"].clone()
                    } else {
                        json!({})
                    };
                    if let Some(text) = output["text"].as_str()
                        && text.chars().count() > 65536
                    {
                        output["text"] = json!(text.chars().take(65536).collect::<String>());
                        output["truncated"] = json!(true);
                    }
                    task["log_cursor"] = json!(
                        output["next_cursor"]
                            .as_u64()
                            .unwrap_or_else(|| task["log_cursor"].as_u64().unwrap_or(0))
                    );
                    task["logs"] = output.clone();
                    output
                }
                _ => return Err(failure("invalid_task_operation")),
            };
            prune(&mut state, &session);
            Ok(returned)
        })();
        result.map_err(|error| {
            if error.code == "cancelled"
                && !caller_cancel()
                && budget.is_some_and(|d| started.elapsed() >= d)
            {
                failure("deadline_exceeded")
            } else {
                error
            }
        })
    }
    pub fn task_status(
        &self,
        service: &str,
        id: &str,
        provider: &str,
        deadline: Option<u64>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        self.task_request(
            service,
            id,
            provider,
            "task.status",
            json!({"task_id":id.trim()}),
            deadline,
            cancel,
        )
    }
    #[allow(clippy::too_many_arguments)] // Mirrors the existing public RTP task action inputs.
    pub fn task_events(
        &self,
        service: &str,
        id: &str,
        provider: &str,
        cursor: Option<u64>,
        limit: u64,
        deadline: Option<u64>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        self.task_request(
            service,
            id,
            provider,
            "task.events",
            json!({"task_id":id.trim(),"cursor":cursor,"limit":limit}),
            deadline,
            cancel,
        )
    }
    pub fn cancel_task(
        &self,
        service: &str,
        id: &str,
        provider: &str,
        deadline: Option<u64>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        self.task_request(
            service,
            id,
            provider,
            "task.cancel",
            json!({"task_id":id.trim()}),
            deadline,
            cancel,
        )
    }
    #[allow(clippy::too_many_arguments)] // Mirrors the existing public RTP task action inputs.
    pub fn task_logs(
        &self,
        service: &str,
        id: &str,
        provider: &str,
        cursor: Option<u64>,
        limit: u64,
        deadline: Option<u64>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        self.task_request(
            service,
            id,
            provider,
            "task.logs",
            json!({"task_id":id.trim(),"cursor":cursor,"limit":limit}),
            deadline,
            cancel,
        )
    }
    pub fn get_tasks(&self, service: &str, provider: &str) -> RatsResult<Vec<Value>> {
        let state = lock(&self.state)?;
        let mut tasks = state
            .tasks
            .iter()
            .filter(|((p, s, _), _)| {
                (provider.is_empty() || p == provider) && (service.is_empty() || s == service)
            })
            .map(|(_, entry)| (entry.sequence, entry.value.clone()))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|(sequence, _)| *sequence);
        Ok(tasks.into_iter().map(|(_, value)| value).collect())
    }
    pub fn sync_tasks(
        &self,
        service: &str,
        provider: &str,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Vec<Value>> {
        let selected = self
            .get_tasks(service, provider)?
            .into_iter()
            .filter(|v| !terminal(v))
            .collect::<Vec<_>>();
        for task in selected {
            check(cancel)?;
            let p = text(&task["provider_id"]);
            let s = text(&task["service_id"]);
            let id = text(&task["task_id"]);
            if let Err(e) = self.task_status(s, id, p, None, cancel) {
                if e.code == "cancelled" {
                    return Err(e);
                }
                continue;
            }
            let limit = self.request_limits()?["task_events"].min(32);
            if let Err(e) = self.task_events(s, id, p, None, limit, None, cancel)
                && e.code == "cancelled"
            {
                return Err(e);
            }
        }
        self.get_tasks(service, provider)
    }
}
