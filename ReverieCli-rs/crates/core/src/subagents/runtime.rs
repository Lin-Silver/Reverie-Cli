use super::*;
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
    time::Duration,
};
use tokio::sync::Notify;

fn lock<T>(value: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    value
        .lock()
        .map_err(|_| "Subagent state lock was poisoned.".into())
}

struct Job {
    owner: SubagentOwner,
    cancel: CancellationToken,
    log: Mutex<Value>,
    changed: Notify,
    persistence_error: Mutex<Option<String>>,
}

struct Inner {
    owner: SubagentOwner,
    roster: Mutex<Roster>,
    runtime: Arc<dyn ChildRuntime>,
    slots: ExecutionSlots,
    store: SubagentStore,
    jobs: Mutex<BTreeMap<String, Arc<Job>>>,
    sink: EventSink,
}

#[derive(Clone)]
pub struct SubagentManager {
    inner: Arc<Inner>,
}

impl SubagentManager {
    pub fn new(
        owner: SubagentOwner,
        roster: Roster,
        runtime: Arc<dyn ChildRuntime>,
        slots: ExecutionSlots,
        sink: EventSink,
    ) -> Result<Self> {
        let store = SubagentStore::new(owner.clone())?;
        Ok(Self {
            inner: Arc::new(Inner {
                owner,
                roster: Mutex::new(roster),
                runtime,
                slots,
                store,
                jobs: Mutex::new(BTreeMap::new()),
                sink,
            }),
        })
    }
    pub fn replace_roster(&self, roster: Roster) -> Result<()> {
        *lock(&self.inner.roster)? = roster;
        Ok(())
    }
    pub fn roster(&self) -> Result<Roster> {
        Ok(lock(&self.inner.roster)?.clone())
    }
    pub fn context(&self, id: &str, keys: Option<&[String]>) -> Result<Value> {
        if lock(&self.inner.roster)?.get(id).is_none() {
            return Err("Unknown Subagent.".into());
        }
        let context = self.inner.store.context(id)?;
        Ok(match keys {
            Some(keys) => policy::selected(&context, keys),
            None => Value::Object(context),
        })
    }
    pub fn remember(&self, id: &str, key: &str, value: &Value) -> Result<Value> {
        self.context(id, Some(&[]))?;
        Ok(Value::Object(self.inner.store.change_context(
            id,
            Some(key),
            Some(value),
        )?))
    }
    pub fn forget(&self, id: &str, key: &str) -> Result<bool> {
        let existed = self.context(id, None)?.get(key).is_some();
        self.inner.store.change_context(id, Some(key), None)?;
        Ok(existed)
    }
    pub fn clear_context(&self, id: &str) -> Result<()> {
        self.context(id, Some(&[]))?;
        self.inner.store.change_context(id, None, None)?;
        Ok(())
    }

    pub fn start(&self, parent: ParentContext, assignment: Assignment) -> Result<SubagentRun> {
        if !parent.owner.same_scope(&self.inner.owner) {
            return Err("Subagent task belongs to another owner.".into());
        }
        if parent.cancel.is_cancelled() {
            return Err("Parent cancelled before Subagent preparation.".into());
        }
        let policy = ChildPolicy::derive(&parent, &assignment)?;
        if !mode_available(parent.configuration["mode"].as_str().unwrap_or("reverie")) {
            return Err(
                "Subagents are only available in Reverie, computer-controller and AiO modes."
                    .into(),
            );
        }
        let roster = lock(&self.inner.roster)?;
        if !roster.enabled {
            return Err("Subagents are disabled in this configuration.".into());
        }
        let spec = roster
            .get(&assignment.subagent_id)
            .ok_or("Unknown Subagent.")?;
        if !spec.enabled {
            return Err("Subagent is disabled.".into());
        }
        config::safe_id(&spec.id)?;
        let source = roster.definition_source(&spec.id);
        drop(roster);
        let context = policy::selected(
            &self.inner.store.context(&spec.id)?,
            &assignment.context_keys,
        );
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| "Subagent start requires the host's async runtime.")?;
        let run = SubagentRun {
            run_id: format!("{}-{}", spec.id, uuid::Uuid::new_v4().simple()),
            subagent_id: spec.id.clone(),
            task_id: uuid::Uuid::new_v4().simple().to_string(),
            status: "queued".into(),
            started_at: now(),
            ended_at: String::new(),
            summary: String::new(),
            error: String::new(),
            log_path: String::new(),
        };
        let mut log = json!({"run":run,"subagent":spec,"model":{},"assignment":assignment.task,"events":[],"policy":policy,"definition_source":source});
        let path = self.inner.store.save(&parent.owner, &log)?;
        log["run"]["log_path"] = json!(path);
        let run: SubagentRun = serde_json::from_value(log["run"].clone())?;
        let mut configuration = parent.configuration;
        configuration["mode"] = json!(spec.mode);
        let request = ChildRequest {
            owner: parent.owner.clone(),
            spec,
            run_id: run.run_id.clone(),
            task_id: run.task_id.clone(),
            configuration,
            assignment: assignment.clone(),
            prompt: policy::prompt(
                &serde_json::from_value(log["subagent"].clone())?,
                &assignment,
                &context,
            ),
            selected_context: context,
            policy,
            definition_source: source,
        };
        let job = Arc::new(Job {
            owner: parent.owner,
            cancel: parent.cancel.child_token(),
            log: Mutex::new(log),
            changed: Notify::new(),
            persistence_error: Mutex::new(None),
        });
        lock(&self.inner.jobs)?.insert(run.run_id.clone(), job.clone());
        let manager = self.clone();
        runtime.spawn(async move {
            let worker_manager = manager.clone();
            let worker_job = job.clone();
            let joined =
                tokio::spawn(async move { worker_manager.execute_job(worker_job, request).await })
                    .await;
            let result = match joined {
                Ok(result) => result,
                Err(error) => Err(format!("Subagent host callback failed: {error}").into()),
            };
            let _ = manager.finish(&job, result, assignment.retain_summary);
        });
        Ok(run)
    }

    fn persist(&self, job: &Job) -> Result<()> {
        let log = lock(&job.log)?;
        self.inner.store.save(&job.owner, &log)?;
        Ok(())
    }
    fn update_status(&self, job: &Job, status: &str) -> Result<()> {
        {
            let mut log = lock(&job.log)?;
            if serde_json::from_value::<SubagentRun>(log["run"].clone())?.terminal() {
                return Ok(());
            }
            log["run"]["status"] = json!(status);
        }
        self.persist(job)?;
        job.changed.notify_waiters();
        Ok(())
    }
    fn event(&self, job: &Job, event: Value) {
        let result = (|| -> Result<Value> {
            let mut log = lock(&job.log)?;
            let run: SubagentRun = serde_json::from_value(log["run"].clone())?;
            if run.terminal() {
                return Ok(Value::Null);
            }
            let mut event = event.as_object().cloned().unwrap_or_default();
            for (key, value) in [
                ("agent_id", json!(run.subagent_id)),
                ("agent_color", log["subagent"]["color"].clone()),
                ("parent_agent_id", json!("main")),
                ("run_id", json!(run.run_id)),
                ("task_id", json!(run.task_id)),
            ] {
                event.insert(key.into(), value);
            }
            let safe = store::redact(&Value::Object(event));
            log["events"]
                .as_array_mut()
                .ok_or("Subagent event list is invalid.")?
                .push(safe.clone());
            self.inner.store.save(&job.owner, &log)?;
            Ok(safe)
        })();
        match result {
            Ok(event) if !event.is_null() => (self.inner.sink)(event),
            Ok(_) => {}
            Err(error) => {
                if let Ok(mut last) = job.persistence_error.lock() {
                    *last = Some(error.to_string());
                }
                job.cancel.cancel();
            }
        }
    }
    async fn execute_job(&self, job: Arc<Job>, request: ChildRequest) -> Result<ChildResult> {
        let _lease = self.inner.slots.acquire(&job.cancel).await?;
        if job.cancel.is_cancelled() {
            return Err("Subagent cancelled before host execution.".into());
        }
        self.update_status(&job, "running")?;
        self.event(
            &job,
            json!({"category":"SubAgent","message":"Started delegated work","status":"working"}),
        );
        if job.cancel.is_cancelled() {
            return Err("Subagent cancelled before host execution.".into());
        }
        let manager = self.clone();
        let event_job = job.clone();
        let sink: EventSink = Arc::new(move |event| manager.event(&event_job, event));
        let mut future = self
            .inner
            .runtime
            .execute(request, job.cancel.clone(), sink);
        tokio::select! {biased;
            _=job.cancel.cancelled()=>{
                if let Err(error)=self.update_status(&job,"cancelling"){*lock(&job.persistence_error)?=Some(format!("Failed to persist cancellation: {error}"));}
                future.await
            },
            result=&mut future=>result,
        }
    }
    fn finish(&self, job: &Job, result: Result<ChildResult>, retain: bool) -> Result<()> {
        let persistence_error = lock(&job.persistence_error)?.clone();
        let (status, summary, error, model) =
            match (persistence_error, job.cancel.is_cancelled(), result) {
                (Some(error), _, _) => ("failed", String::new(), error, Value::Null),
                (_, true, _) => ("cancelled", String::new(), String::new(), Value::Null),
                (_, false, Ok(result)) => {
                    ("completed", result.summary, String::new(), result.model)
                }
                (_, false, Err(error)) => ("failed", String::new(), error.to_string(), Value::Null),
            };
        let (outcome, event) = {
            let mut log = lock(&job.log)?;
            log["run"]["status"] = json!(status);
            log["run"]["summary"] = json!(summary);
            log["run"]["error"] = json!(error);
            log["run"]["ended_at"] = json!(now());
            log["model"] = json!({"model":model["model"].as_str().unwrap_or_default(),"display_name":model["display_name"].as_str().unwrap_or_default(),"provider":model["provider"].as_str().unwrap_or_default()});
            let event = json!({"category":"SubAgent","message":format!("Subagent {status}"),"status":status,"agent_id":log["run"]["subagent_id"],"agent_color":log["subagent"]["color"],"parent_agent_id":"main","run_id":log["run"]["run_id"],"task_id":log["run"]["task_id"]});
            log["events"].as_array_mut().unwrap().push(event.clone());
            let outcome = (|| -> Result<()> {
                self.inner.store.save(&job.owner, &log)?;
                if status == "completed" && retain {
                    self.inner.store.change_context(
                        log["run"]["subagent_id"].as_str().unwrap(),
                        Some("last_summary"),
                        Some(&json!(summary)),
                    )?;
                }
                Ok(())
            })();
            if let Err(error) = &outcome {
                log["run"]["status"] = json!("failed");
                log["run"]["summary"] = json!("");
                log["run"]["error"] =
                    json!(format!("Failed to persist Subagent completion: {error}"));
                let mut event = event;
                event["status"] = json!("failed");
                event["message"] = json!("Subagent persistence failed");
                *log["events"].as_array_mut().unwrap().last_mut().unwrap() = event.clone();
                let _ = self.inner.store.save(&job.owner, &log);
                (outcome, event)
            } else {
                (outcome, event)
            }
        };
        job.changed.notify_waiters();
        (self.inner.sink)(store::redact(&event));
        outcome
    }
    pub fn status(&self, run: &str) -> Result<Option<SubagentRun>> {
        let job = lock(&self.inner.jobs)?.get(run).cloned();
        if let Some(job) = job {
            let log = lock(&job.log)?;
            return Ok(Some(serde_json::from_value(store::redact(&log["run"]))?));
        }
        self.inner
            .store
            .run_log(run)?
            .map(|log| serde_json::from_value(log["run"].clone()).map_err(Into::into))
            .transpose()
    }
    pub fn cancel(&self, run: &str) -> Result<Option<SubagentRun>> {
        let job = lock(&self.inner.jobs)?.get(run).cloned();
        if let Some(job) = job {
            let current = self.status(run)?.unwrap();
            if !current.terminal() {
                job.cancel.cancel();
                self.update_status(&job, "cancelling")?;
            }
            return self.status(run);
        }
        self.status(run)
    }
    pub fn cancel_all(&self) -> Result<usize> {
        let jobs: Vec<_> = lock(&self.inner.jobs)?.values().cloned().collect();
        let mut active = Vec::new();
        for job in jobs {
            if !serde_json::from_value::<SubagentRun>(lock(&job.log)?["run"].clone())?.terminal() {
                job.cancel.cancel();
                active.push(job);
            }
        }
        let mut error = None;
        for job in &active {
            if let Err(next) = self.update_status(job, "cancelling")
                && error.is_none()
            {
                error = Some(next);
            }
        }
        if let Some(error) = error {
            return Err(error);
        }
        Ok(active.len())
    }
    pub async fn wait(&self, run: &str, timeout: Option<Duration>) -> Result<Option<SubagentRun>> {
        let job = lock(&self.inner.jobs)?.get(run).cloned();
        let Some(job) = job else {
            return self.status(run);
        };
        let pending = async {
            loop {
                let notified = job.changed.notified();
                let state = self.status(run)?.ok_or("Subagent run disappeared.")?;
                if state.terminal() {
                    return Ok(Some(state));
                }
                notified.await;
            }
        };
        match timeout {
            Some(timeout) => match tokio::time::timeout(timeout, pending).await {
                Ok(result) => result,
                Err(_) => self.status(run),
            },
            None => pending.await,
        }
    }
    pub fn run_log(&self, run: &str) -> Result<Option<Value>> {
        let job = lock(&self.inner.jobs)?.get(run).cloned();
        if let Some(job) = job {
            return Ok(Some(store::redact(&*lock(&job.log)?)));
        }
        self.inner.store.run_log(run)
    }
    pub fn live_logs(&self) -> Result<Vec<Value>> {
        let jobs = lock(&self.inner.jobs)?
            .values()
            .cloned()
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|job| {
                let mut log = lock(&job.log)?.clone();
                log["schema"] = json!("reverie.subagent-run.v1");
                log["owner"] = serde_json::to_value(&job.owner)?;
                Ok(store::redact(&log))
            })
            .collect()
    }
    pub async fn wait_all(&self) -> Result<()> {
        let ids = lock(&self.inner.jobs)?.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            self.wait(&id, None).await?;
        }
        Ok(())
    }
    pub fn state(&self, mode: &str) -> Result<Value> {
        let roster = lock(&self.inner.roster)?;
        let mut runs: BTreeMap<String, Value> = self
            .inner
            .store
            .recent_logs()?
            .into_iter()
            .map(|log| {
                (
                    log["run"]["run_id"].as_str().unwrap_or_default().into(),
                    log["run"].clone(),
                )
            })
            .collect();
        for (id, job) in lock(&self.inner.jobs)?.iter() {
            runs.insert(id.clone(), store::redact(&lock(&job.log)?["run"]));
        }
        let mut runs: Vec<_> = runs.into_values().collect();
        runs.sort_by(|a, b| b["started_at"].as_str().cmp(&a["started_at"].as_str()));
        runs.truncate(100);
        Ok(
            json!({"available":roster.enabled&&mode_available(mode),"agents":roster.specs(),"runs":runs}),
        )
    }
}
