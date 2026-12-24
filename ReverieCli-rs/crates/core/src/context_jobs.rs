use crate::{
    Result,
    host::{EventSink, KernelHost},
    semantic_resources::{ModelVersion, SemanticResources},
};
use reverie_context::{ContextEngine, Evidence, inference::Device};
use reverie_protocol::Reply;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, TryLockError, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

pub(crate) struct ContextControl {
    pub cancel: CancellationToken,
    action: String,
    root: PathBuf,
    phase: Mutex<String>,
    completed: AtomicUsize,
    total: AtomicUsize,
}

impl ContextControl {
    pub(crate) fn is_owned_action(&self, root: &std::path::Path, actions: &[&str]) -> bool {
        self.root == root && actions.contains(&self.action.as_str())
    }

    pub(crate) fn new(action: &str, root: PathBuf, cancel: CancellationToken) -> Self {
        Self {
            cancel,
            action: action.into(),
            root,
            phase: Mutex::new("queued".into()),
            completed: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContextPayload {
    project_root: Option<String>,
    operation_id: Option<String>,
    expected_revision: Option<u64>,
    directory: Option<String>,
    manifest_sha256: Option<String>,
    device: Option<Device>,
    threads: Option<usize>,
    confirmed: Option<bool>,
    force: Option<bool>,
    query: Option<String>,
    strategy: Option<String>,
    limit: Option<usize>,
    estimated_tokens: Option<usize>,
    rebuild_history: Option<bool>,
}
type JobRegistry = Mutex<HashMap<String, Arc<ContextControl>>>;

pub struct PendingContextJob {
    registry: Weak<JobRegistry>,
    id: String,
    control: Arc<ContextControl>,
    payload: ContextPayload,
    engine: Option<Arc<Mutex<ContextEngine>>>,
    version: Option<Arc<ModelVersion>>,
    semantic_error: Option<String>,
    resources: Arc<SemanticResources>,
    expected: u64,
    workspace: Value,
    monitor_key: PathBuf,
    monitor_configuration: PathBuf,
    history_rebuild: Option<HistoryRebuild>,
}
// The blocking worker may outlive the awaiting request. Only the worker (or
// an abandoned pending job) can release its registration.
impl Drop for PendingContextJob {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.upgrade()
            && let Ok(mut jobs) = registry.lock()
            && jobs
                .get(&self.id)
                .is_some_and(|job| Arc::ptr_eq(job, &self.control))
        {
            jobs.remove(&self.id);
        }
    }
}

struct HistoryRebuild {
    source: crate::session::SessionStore,
    index: crate::memory::MemoryIndexer,
    snapshots: Vec<crate::memory::HistorySnapshot>,
    expected_revision: u64,
}
impl HistoryRebuild {
    fn publish(&self, cancelled: &impl Fn() -> bool) -> Result<Value> {
        // history_sources opens its own read transaction. Reserve a writer on
        // another connection to the same, already initialized store.
        let writer = self.source.reopen_existing()?;
        writer.db.busy_timeout(Duration::from_millis(25))?;
        self.index
            .rebuild_checked(&self.snapshots, self.expected_revision, cancelled, || {
                let start = Instant::now();
                let guard = loop {
                    if cancelled() {
                        return Err("History rebuild cancelled before publication.".into());
                    }
                    match rusqlite::Transaction::new_unchecked(
                        &writer.db,
                        rusqlite::TransactionBehavior::Immediate,
                    ) {
                        Ok(tx) => break tx,
                        Err(error)
                            if error.sqlite_error_code()
                                == Some(rusqlite::ErrorCode::DatabaseBusy)
                                && start.elapsed() < Duration::from_secs(10) =>
                        {
                            continue;
                        }
                        Err(error) => return Err(error.into()),
                    }
                };
                let live = crate::host::history::snapshots(&self.source, &self.index)?;
                if live.len() != self.snapshots.len()
                    || live.iter().zip(&self.snapshots).any(|(a, b)| {
                        a.session_id != b.session_id
                            || a.workspace_id != b.workspace_id
                            || a.revision != b.revision
                            || a.updated_at != b.updated_at
                            || a.record_identities != b.record_identities
                            || a.messages != b.messages
                            || a.summary != b.summary
                    })
                {
                    return Err("History sources changed; retry the explicit rebuild.".into());
                }
                Ok(guard)
            })
    }
}

pub(crate) fn lock_engine<'a>(
    engine: &'a Mutex<ContextEngine>,
    cancelled: &impl Fn() -> bool,
) -> Result<std::sync::MutexGuard<'a, ContextEngine>> {
    loop {
        if cancelled() {
            return Err("Context operation cancelled while waiting for the engine.".into());
        }
        match engine.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
            Err(TryLockError::Poisoned(_)) => {
                return Err("Context Engine lock was poisoned.".into());
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    mutex
        .lock()
        .map_err(|_| "Context operation state lock was poisoned.".into())
}

pub fn retrieve(
    engine: &ContextEngine,
    version: Option<&ModelVersion>,
    query: &str,
    limit: usize,
    budget: usize,
    strategy: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<(Vec<Evidence>, Value)> {
    if !["auto", "basic", "hybrid"].contains(&strategy) {
        return Err("Context strategy must be auto, basic or hybrid.".into());
    }
    if cancelled() {
        return Err("Context retrieval cancelled.".into());
    }
    let reason = if strategy == "basic" {
        "disabled_for_query".to_owned()
    } else {
        let attempt = (|| -> Result<Option<Vec<Evidence>>> {
            let Some(version) = version else {
                return Ok(None);
            };
            if engine
                .semantic_status_for(&version.selection.manifest_sha256)?
                .is_none()
            {
                return Ok(None);
            }
            let models = version.models(cancelled)?;
            Ok(Some(
                engine.query_hybrid(&models, query, limit, budget, cancelled)?,
            ))
        })();
        match attempt {
            Ok(Some(hits)) => return Ok((hits,json!({"strategy":"hybrid","manifest_sha256":version.map(|version|&version.selection.manifest_sha256),"rerank_candidates":limit.clamp(1,200).max(16)}))),
            Err(error) if strategy == "hybrid" || cancelled() => return Err(error),
            Ok(None) if strategy == "hybrid" => return Err("Install local semantic resources and build their semantic index before requesting hybrid retrieval.".into()),
            Err(error) => error.to_string(),
            Ok(None) => "resource_or_index_missing".to_owned(),
        }
    };
    Ok((
        engine.query_with_cancel(query, limit, budget, cancelled)?,
        json!({"strategy":"basic","semantic_unavailable":reason}),
    ))
}

impl KernelHost {
    pub fn is_context_action(action: &str) -> bool {
        [
            "indexWorkspace",
            "queryContext",
            "indexSemanticWorkspace",
            "installSemanticResources",
            "selectSemanticResources",
            "rollbackSemanticResources",
            "disableSemanticResources",
            "removeSemanticResources",
            "warmSemanticResources",
            "unloadSemanticModels",
        ]
        .contains(&action)
    }
    pub fn begin_context_job(&self, action: &str, payload: &Value) -> Result<PendingContextJob> {
        if !Self::is_context_action(action) {
            return Err("Unsupported background Context Engine action.".into());
        }
        let payload: ContextPayload = serde_json::from_value(payload.clone())?;
        if payload.rebuild_history == Some(true) && action != "indexWorkspace" {
            return Err("rebuildHistory is only available on explicit workspace indexing.".into());
        }
        if action == "removeSemanticResources" && payload.confirmed != Some(true) {
            return Err(
                "Explicit confirmation is required to remove managed semantic resources.".into(),
            );
        }
        let mut kernel = lock(&self.kernel)?;
        if let Some(root) = payload.project_root.as_deref() {
            kernel.configure_project(root)?;
        }
        let root = kernel.project_root.clone();
        let resources = kernel.semantic.clone();
        let expected = if [
            "installSemanticResources",
            "selectSemanticResources",
            "rollbackSemanticResources",
            "disableSemanticResources",
            "removeSemanticResources",
        ]
        .contains(&action)
        {
            payload
                .expected_revision
                .map(Ok)
                .unwrap_or_else(|| resources.revision())?
        } else {
            0
        };
        let engine =
            if ["indexWorkspace", "queryContext", "indexSemanticWorkspace"].contains(&action) {
                Some(kernel.shared_context()?)
            } else {
                None
            };
        let (version, semantic_error) = if [
            "queryContext",
            "indexSemanticWorkspace",
            "warmSemanticResources",
        ]
        .contains(&action)
            && !(action == "queryContext" && payload.strategy.as_deref() == Some("basic"))
        {
            match resources.capture() {
                Ok(version) => (version, None),
                Err(error)
                    if action == "queryContext"
                        && payload.strategy.as_deref() != Some("hybrid") =>
                {
                    (None, Some(error.to_string()))
                }
                Err(error) => return Err(error),
            }
        } else {
            (None, None)
        };
        if ["indexSemanticWorkspace", "warmSemanticResources"].contains(&action)
            && version.is_none()
        {
            return Err("No local semantic resource is selected.".into());
        }
        let config = kernel.effective_config(None)?;
        let workspace = kernel.workspace(&config);
        let monitor_key = kernel.project_data_dir.clone();
        let monitor_configuration = kernel.config.path.clone();
        let history_rebuild = if payload.rebuild_history == Some(true) {
            if kernel.assistant_mode {
                return Err("Project history rebuild cannot use assistant conversations.".into());
            }
            let index = crate::memory::MemoryIndexer::new(&monitor_key, &root)?;
            let source = kernel.session_store()?.reopen_existing()?;
            let snapshots = crate::host::history::snapshots(&source, &index)?;
            let expected_revision = index.status()?["revision"]
                .as_u64()
                .ok_or("History index revision is unavailable.")?;
            Some(HistoryRebuild {
                source,
                index,
                snapshots,
                expected_revision,
            })
        } else {
            None
        };
        drop(kernel);
        let id = payload
            .operation_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        if id.trim().is_empty() {
            return Err("Context operation identity must not be empty.".into());
        }
        let control = Arc::new(ContextControl::new(
            action,
            root,
            self.context_cancel.child_token(),
        ));
        let mut jobs = lock(&self.context_jobs)?;
        if jobs.contains_key(&id) {
            return Err("A Context Engine operation already uses this identity.".into());
        }
        jobs.insert(id.clone(), control.clone());
        Ok(PendingContextJob {
            registry: Arc::downgrade(&self.context_jobs),
            id,
            control,
            payload,
            engine,
            version,
            semantic_error,
            resources,
            expected,
            workspace,
            monitor_key,
            monitor_configuration,
            history_rebuild,
        })
    }
    pub async fn complete_context_job(
        &self,
        id: Value,
        job: PendingContextJob,
        sink: EventSink,
    ) -> Reply {
        let operation = job.id.clone();
        let control = job.control.clone();
        let monitor = job.engine.clone().map(|engine| {
            (
                job.monitor_key.clone(),
                control.root.clone(),
                engine,
                job.monitor_configuration.clone(),
            )
        });
        let resource_changed = [
            "installSemanticResources",
            "selectSemanticResources",
            "rollbackSemanticResources",
            "disableSemanticResources",
            "removeSemanticResources",
        ]
        .contains(&control.action.as_str());
        let job_sink = sink.clone();
        let on_abort = control.cancel.clone().drop_guard();
        let result = tokio::task::spawn_blocking(move || job.execute(&job_sink)).await;
        on_abort.disarm();
        match result {
            Ok(Ok((kind, mut value))) => {
                if let Ok(mut kernel) = self.kernel.lock() {
                    if let Some((key, root, engine, configuration)) = monitor {
                        if let Err(error) = kernel.ensure_monitor_at(
                            &key,
                            &root,
                            engine,
                            &configuration,
                            &self.context_cancel,
                            sink,
                        ) {
                            value["watcher_error"] = json!(error.to_string());
                        }
                        if let Some(monitor) = kernel.monitors.get(&key)
                            && value.get("context_engine").is_some()
                        {
                            value["context_engine"]["watcher"] = monitor.status();
                        }
                    }
                    if resource_changed {
                        for monitor in kernel.monitors.values() {
                            monitor.wake();
                        }
                    }
                }
                value["operation_id"] = json!(operation);
                Reply::new(
                    Some(id),
                    kind,
                    value.as_object().cloned().unwrap_or_default(),
                )
            }
            Ok(Err(error)) => Reply::error(
                id,
                if control.cancel.is_cancelled() {
                    format!("Context operation cancelled: {error}")
                } else {
                    error.to_string()
                },
            ),
            Err(error) => Reply::error(id, error),
        }
    }
    pub(crate) fn semantic_inventory(&self) -> Result<(&'static str, Value)> {
        let resources = lock(&self.kernel)?.semantic.clone();
        let mut semantic = resources.inventory();
        let mut operations = lock(&self.context_jobs)?.iter().map(|(id,control)|json!({"operation_id":id,"action":control.action,"project_root":control.root,"phase":lock(&control.phase).map(|phase|phase.clone()).unwrap_or_else(|_|"error".into()),"completed":control.completed.load(Ordering::Relaxed),"total":control.total.load(Ordering::Relaxed)})).collect::<Vec<_>>();
        operations.extend(
            lock(&self.kernel)?
                .monitors
                .values()
                .filter_map(|monitor| monitor.operation())
                .map(|operation| json!(operation)),
        );
        semantic["operations"] = json!(operations);
        Ok(("context.resources", json!({"semantic":semantic})))
    }
    pub(crate) fn stop_context_job(&self, payload: &Value) -> Result<(&'static str, Value)> {
        let id = payload["operationId"]
            .as_str()
            .ok_or("Context operation identity is required.")?;
        let jobs = lock(&self.context_jobs)?;
        let Some(control) = jobs.get(id) else {
            drop(jobs);
            let kernel = lock(&self.kernel)?;
            let project = payload["projectRoot"]
                .as_str()
                .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
                .transpose()?;
            let monitor = kernel.monitors.values().find(|monitor| {
                monitor.operation().is_some_and(|operation| {
                    operation.operation_id == id
                        && project
                            .as_ref()
                            .is_none_or(|root| root.to_string_lossy() == operation.project_root)
                })
            });
            if monitor.is_some_and(|monitor| monitor.cancel_operation(id)) {
                return Ok((
                    "context.control",
                    json!({"operation_id":id,"state":"stopping"}),
                ));
            }
            return Err("Context operation is no longer active.".into());
        };
        if payload["projectRoot"]
            .as_str()
            .map(|root| crate::config::canonical_project(std::path::Path::new(root)))
            .transpose()?
            .is_some_and(|root| root != control.root)
        {
            return Err("Context operation belongs to another project.".into());
        }
        control.cancel.cancel();
        Ok((
            "context.control",
            json!({"operation_id":id,"state":"stopping"}),
        ))
    }
}

impl PendingContextJob {
    pub fn operation_id(&self) -> &str {
        &self.id
    }
    fn progress(&self, sink: &EventSink, phase: &str, completed: usize, total: usize) {
        if let Ok(mut value) = self.control.phase.lock() {
            *value = phase.into();
        }
        self.control.completed.store(completed, Ordering::Relaxed);
        self.control.total.store(total, Ordering::Relaxed);
        sink(
            json!({"type":"context.progress","operation_id":self.id,"project_root":self.control.root,"action":self.control.action,"phase":phase,"completed":completed,"total":total}),
        );
    }
    fn execute(mut self, sink: &EventSink) -> Result<(&'static str, Value)> {
        let cancelled = || self.control.cancel.is_cancelled();
        if cancelled() {
            return Err("Context operation cancelled before starting.".into());
        }
        self.progress(sink, "working", 0, 0);
        let result = match self.control.action.as_str() {
            "indexWorkspace" | "indexSemanticWorkspace" => {
                let engine = self.engine.as_ref().ok_or("Missing Context Engine.")?;
                self.progress(sink, "structure", 0, 0);
                let (result, fork) = {
                    let mut engine = lock_engine(engine, &cancelled)?;
                    let result = engine
                        .index_with_cancel(self.payload.force.unwrap_or(false), &cancelled)?;
                    (result, engine.fork()?)
                };
                if self.control.action == "indexSemanticWorkspace" {
                    let version = self.version.as_ref().ok_or("Missing semantic models.")?;
                    self.progress(sink, "loading", 0, 0);
                    let models = version.models(&cancelled)?;
                    let semantic = fork.index_semantic(&models, &cancelled, &|done, total| {
                        self.progress(sink, "embedding", done, total)
                    })?;
                    let mut status = fork.status()?;
                    status["semantic"] = self.resources.status();
                    (
                        "context.semantic-indexed",
                        json!({"result":semantic,"context_engine":status,"semantic":self.resources.inventory()}),
                    )
                } else {
                    self.workspace["context_engine"] = fork.status()?;
                    self.workspace["context_engine"]["semantic"] = self.resources.status();
                    self.workspace["index_ready"] =
                        self.workspace["context_engine"]["ready"].clone();
                    let mut reply = json!({"result":result,"workspace":self.workspace});
                    if let Some(history) = self.history_rebuild.take() {
                        self.progress(sink, "history", 0, history.snapshots.len());
                        reply["history"] = history.publish(&cancelled)?;
                    }
                    ("workspace.indexed", reply)
                }
            }
            "queryContext" => {
                let fork = lock_engine(
                    self.engine.as_ref().ok_or("Missing Context Engine.")?,
                    &cancelled,
                )?
                .fork()?;
                let query = self
                    .payload
                    .query
                    .as_deref()
                    .ok_or("Context query is required.")?;
                let (hits, mut retrieval) = retrieve(
                    &fork,
                    self.version.as_deref(),
                    query,
                    self.payload.limit.unwrap_or(10),
                    self.payload.estimated_tokens.unwrap_or(12000),
                    self.payload.strategy.as_deref().unwrap_or("auto"),
                    &cancelled,
                )?;
                if let Some(error) = self.semantic_error.as_ref() {
                    retrieval["semantic_unavailable"] = json!(error);
                }
                let mut status = fork.status()?;
                status["semantic"] = self.resources.status();
                (
                    "context.results",
                    json!({"results":hits,"retrieval":retrieval,"context_engine":status}),
                )
            }
            action => {
                let digest = self.payload.manifest_sha256.as_deref().unwrap_or_default();
                let device = self.payload.device.unwrap_or_default();
                let threads = self.payload.threads.unwrap_or(6);
                let result = match action {
                    "installSemanticResources" => {
                        self.progress(sink, "verifying_and_loading", 0, 0);
                        self.resources.install(
                            std::path::Path::new(
                                self.payload
                                    .directory
                                    .as_deref()
                                    .ok_or("Offline bundle directory is required.")?,
                            ),
                            digest,
                            device,
                            threads,
                            self.expected,
                            &cancelled,
                        )?
                    }
                    "selectSemanticResources" => {
                        self.resources
                            .select(digest, device, threads, self.expected, &cancelled)?
                    }
                    "rollbackSemanticResources" => {
                        self.resources.rollback(self.expected, &cancelled)?
                    }
                    "disableSemanticResources" => {
                        self.resources.disable(self.expected, &cancelled)?
                    }
                    "removeSemanticResources" => {
                        self.resources.remove(digest, self.expected, &cancelled)?
                    }
                    "unloadSemanticModels" => self.resources.unload()?,
                    "warmSemanticResources" => {
                        let version = self.version.as_ref().ok_or("Missing semantic resources.")?;
                        let models = version.models(&cancelled)?;
                        json!({"health":models.probe_with_cancel(&cancelled)?,"semantic":self.resources.inventory()})
                    }
                    _ => return Err("Unsupported Context Engine operation.".into()),
                };
                ("context.resources", result)
            }
        };
        self.progress(sink, "finished", 1, 1);
        Ok(result)
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use std::{cell::Cell, fs};

    fn fixture() -> (tempfile::TempDir, KernelHost) {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("a.md"), "# Beacon\n").unwrap();
        let kernel = crate::Kernel::with_app_root(project, root.path().join("app")).unwrap();
        (root, KernelHost::new(kernel))
    }

    #[tokio::test]
    async fn aborted_wait_cancels_worker_before_releasing_id() {
        let (_root, host) = fixture();
        let host = Arc::new(host);
        let payload = json!({"operationId":"aborted"});
        let job = host.begin_context_job("indexWorkspace", &payload).unwrap();
        let control = job.control.clone();
        let running = host.clone();
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let (resume, wait) = std::sync::mpsc::channel();
        let wait = Mutex::new(wait);
        let sink: EventSink = Arc::new(move |event| {
            if event["phase"] == "structure" {
                send.send(()).unwrap();
                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(5));
            }
        });
        let task =
            tokio::spawn(async move { running.complete_context_job(json!(1), job, sink).await });
        tokio::time::timeout(Duration::from_secs(5), receive.recv())
            .await
            .unwrap()
            .unwrap();
        task.abort();
        assert!(task.await.is_err());
        assert!(control.cancel.is_cancelled());
        assert!(host.begin_context_job("indexWorkspace", &payload).is_err());
        resume.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while host.context_jobs.lock().unwrap().contains_key("aborted") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(host.begin_context_job("indexWorkspace", &payload).is_ok());
    }

    #[test]
    fn abandoned_job_releases_only_its_operation_id() {
        let (_root, host) = fixture();
        let payload = json!({"operationId":"retired"});
        let job = host.begin_context_job("indexWorkspace", &payload).unwrap();
        assert!(host.begin_context_job("indexWorkspace", &payload).is_err());
        drop(job);
        assert!(host.begin_context_job("indexWorkspace", &payload).is_ok());
    }

    #[test]
    fn shutdown_also_stops_late_registration() {
        let (_root, host) = fixture();
        host.context_cancel.cancel();
        if let Ok(job) = host.begin_context_job("indexWorkspace", &json!({})) {
            assert!(job.control.cancel.is_cancelled());
        }
    }

    #[test]
    fn cancelled_job_does_not_wait_for_engine_owner() {
        let (_root, host) = fixture();
        let job = host
            .begin_context_job("indexWorkspace", &json!({"operationId":"waiting"}))
            .unwrap();
        let engine = job.engine.clone().unwrap();
        let guard = engine.lock().unwrap();
        let (send, recv) = std::sync::mpsc::channel();
        let (ready, arrived) = std::sync::mpsc::channel();
        let sink: EventSink = Arc::new(move |event| {
            if event["phase"] == "structure" {
                ready.send(()).unwrap();
            }
        });
        let worker = std::thread::spawn(move || {
            let _ = send.send(job.execute(&sink).unwrap_err().to_string());
        });
        arrived
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        host.stop_context_job(&json!({"operationId":"waiting"}))
            .unwrap();
        let result = recv.recv_timeout(std::time::Duration::from_secs(2));
        drop(guard);
        worker.join().unwrap();
        assert!(result.unwrap().contains("cancelled"));
    }

    #[test]
    fn explicit_rebuild_rejects_deleted_or_rewound_sources() {
        for change in ["delete", "rewind", "unchanged"] {
            let (_root, host) = fixture();
            let id = {
                let mut kernel = host.kernel.lock().unwrap();
                let store = kernel.session_store().unwrap();
                let page = store.create(None, Default::default()).unwrap();
                store
                    .append(
                        &page.id,
                        "seed",
                        &[
                            json!({"role":"user","content":"保留"}),
                            json!({"role":"assistant","content":"Retracted answer"}),
                        ],
                    )
                    .unwrap();
                page.id
            };
            let job = host
                .begin_context_job("indexWorkspace", &json!({"rebuildHistory":true}))
                .unwrap();
            let path = job
                .history_rebuild
                .as_ref()
                .unwrap()
                .index
                .database_path
                .clone();
            {
                let mut kernel = host.kernel.lock().unwrap();
                let store = kernel.session_store().unwrap();
                if change == "delete" {
                    store.delete(&id).unwrap();
                }
                if change == "rewind" {
                    let revision = store.context_snapshot(&id).unwrap().source.revision;
                    store.rewind_transcript(&id, revision, 1, true).unwrap();
                }
            }
            let sink: EventSink = Arc::new(|_| {});
            let result = job.execute(&sink);
            if change == "unchanged" {
                result.unwrap();
                assert!(path.exists());
            } else {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("History sources changed")
                );
                assert!(!path.exists(), "{change} published revoked history");
            }
        }
    }

    #[test]
    fn basic_and_auto_fallback_retrieval_propagate_cancellation() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("notes.md"),
            "# Beacon\nSynthetic beacon entry.\n",
        )
        .unwrap();
        let mut engine =
            ContextEngine::open(&project, &directory.path().join("context.sqlite3")).unwrap();
        engine.index(false).unwrap();

        for strategy in ["basic", "auto"] {
            let checks = Cell::new(0);
            let error = retrieve(&engine, None, "beacon", 10, 12000, strategy, &|| {
                let check = checks.get() + 1;
                checks.set(check);
                check >= 2
            })
            .unwrap_err();
            assert!(
                error.to_string().contains("Context query cancelled"),
                "{strategy}: {error}"
            );
            assert_eq!(checks.get(), 2, "{strategy}");
        }
    }
}
