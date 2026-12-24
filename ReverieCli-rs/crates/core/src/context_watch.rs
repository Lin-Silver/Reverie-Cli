use crate::{Result, host::EventSink, semantic_resources::SemanticResources};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use reverie_context::{ContextEngine, scan};
use reverie_protocol::{ContextOperation, ContextWatchState};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

struct Control {
    stopped: CancellationToken,
    wake: SyncSender<()>,
    active: Mutex<Option<(String, CancellationToken)>>,
    state: Mutex<ContextWatchState>,
    watch_error: Mutex<String>,
    changed_paths: Mutex<BTreeSet<PathBuf>>,
    reset_watches: AtomicBool,
}

pub(crate) struct ContextMonitor {
    pub configuration: PathBuf,
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

impl ContextMonitor {
    pub fn start(
        root: PathBuf,
        engine: Arc<Mutex<ContextEngine>>,
        resources: Arc<SemanticResources>,
        configuration: PathBuf,
        stopped: CancellationToken,
        sink: EventSink,
    ) -> Result<Self> {
        let (wake, receiver) = mpsc::sync_channel(1);
        let control = Arc::new(Control {
            stopped,
            wake,
            active: Mutex::new(None),
            watch_error: Mutex::new(String::new()),
            changed_paths: Mutex::new(BTreeSet::new()),
            reset_watches: AtomicBool::new(false),
            state: Mutex::new(ContextWatchState {
                enabled: true,
                status: "starting".into(),
                backend: format!("{:?}", RecommendedWatcher::kind()),
                project_root: root.to_string_lossy().into_owned(),
                revision: 0,
                semantic_revision: 0,
                manifest_sha256: None,
                operation: None,
                error: String::new(),
            }),
        });
        let worker = control.clone();
        let thread = thread::Builder::new()
            .name("reverie-context-watch".into())
            .spawn(move || {
                if let Err(error) = watch(&root, &engine, &resources, &worker, receiver, &sink)
                    && let Ok(mut state) = worker.state.lock()
                {
                    state.enabled = false;
                    state.status = "error".into();
                    state.error = error.to_string();
                    state.operation = None;
                }
            })?;
        Ok(Self {
            configuration,
            control,
            thread: Some(thread),
        })
    }

    pub fn status(&self) -> Value {
        self.control.state.lock().map(|state| json!(*state)).unwrap_or_else(|_| json!({"enabled":false,"status":"error","error":"Context watcher state lock was poisoned."}))
    }
    pub fn operation(&self) -> Option<ContextOperation> {
        self.control.state.lock().ok()?.operation.clone()
    }
    pub fn wake(&self) {
        let _ = self.control.wake.try_send(());
    }
    pub fn cancel_operation(&self, id: &str) -> bool {
        if let Ok(active) = self.control.active.lock()
            && let Some((operation, cancel)) = active.as_ref()
            && operation == id
        {
            cancel.cancel();
            return true;
        }
        false
    }
    pub fn stop(&self) {
        self.control.stopped.cancel();
        if let Ok(mut state) = self.control.state.lock() {
            state.enabled = false;
            state.status = if state.operation.is_some() {
                "stopping"
            } else {
                "stopped"
            }
            .into();
        }
        self.wake();
    }
    pub fn is_stopped(&self) -> bool {
        self.control.stopped.is_cancelled()
    }
}

impl Drop for ContextMonitor {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

fn observe_paths(
    watcher: &mut RecommendedWatcher,
    root: &Path,
    watched: &mut BTreeSet<PathBuf>,
    metadata: &Mutex<Vec<PathBuf>>,
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    let paths = scan::watch_paths(root, cancelled)?;
    *metadata
        .lock()
        .map_err(|_| "Context Git metadata lock was poisoned.")? = paths.git_metadata;
    // Windows child-directory handles prevent renaming their parent directories.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let (desired, mode) = {
        let mut desired = BTreeSet::<PathBuf>::new();
        let candidates = paths
            .directories
            .into_iter()
            .filter(|path| !path.starts_with(root))
            .chain(std::iter::once(root.to_owned()))
            .collect::<BTreeSet<_>>();
        for path in candidates {
            if !desired.iter().any(|parent| path.starts_with(parent)) {
                desired.insert(path);
            }
        }
        (desired, RecursiveMode::Recursive)
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (desired, mode) = (
        paths.directories.into_iter().collect::<BTreeSet<_>>(),
        RecursiveMode::NonRecursive,
    );
    // Keep the set in sync with every successful OS subscription, even if
    // another path disappears or cancellation interrupts reconciliation.
    let removed = watched.difference(&desired).cloned().collect::<Vec<_>>();
    for path in removed {
        if cancelled() {
            return Err("Context watching cancelled.".into());
        }
        if let Err(error) = watcher.unwatch(&path)
            && !matches!(error.kind, notify::ErrorKind::WatchNotFound)
        {
            return Err(error.into());
        }
        watched.remove(&path);
    }
    for path in desired {
        if cancelled() {
            return Err("Context watching cancelled.".into());
        }
        if !watched.contains(&path) && path.is_dir() {
            watcher.watch(&path, mode)?;
            watched.insert(path);
        }
    }
    Ok(())
}

fn progress(control: &Control, sink: &EventSink, phase: &str, completed: usize, total: usize) {
    let event = control.state.lock().ok().and_then(|mut state| {
        state.status = phase.into();
        let operation = state.operation.as_mut()?;
        operation.phase = phase.into(); operation.completed = completed; operation.total = total;
        Some(json!({"type":"context.progress","automatic":true,"operation_id":operation.operation_id,"project_root":operation.project_root,"action":operation.action,"phase":phase,"completed":completed,"total":total}))
    });
    if let Some(event) = event {
        sink(event);
    }
}

fn update(
    engine: &Arc<Mutex<ContextEngine>>,
    resources: &SemanticResources,
    control: &Control,
    sink: &EventSink,
    cycle: &CancellationToken,
) -> Result<()> {
    let cancelled = || control.stopped.is_cancelled() || cycle.is_cancelled();
    progress(control, sink, "structure", 0, 0);
    let (revision, fork) = {
        let mut engine = crate::context_jobs::lock_engine(engine, &cancelled)?;
        // A save can replace a file between its inventory and parse. The engine
        // rolls back that transaction, so take a fresh inventory for this watch cycle.
        let mut structural = engine.index_with_cancel(false, &cancelled);
        if structural.as_ref().is_err_and(|error| {
            error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::Interrupted)
        }) && !cancelled()
        {
            structural = engine.index_with_cancel(false, &cancelled);
        }
        let structural = structural?;
        (
            structural["revision"]
                .as_i64()
                .ok_or("Structural revision is missing.")?,
            engine.fork()?,
        )
    };
    if let Ok(mut state) = control.state.lock() {
        state.revision = revision;
    }
    if cancelled() {
        return Err("Context watching cancelled before semantic indexing.".into());
    }
    let version = resources.capture()?;
    let Some(version) = version else {
        if let Ok(mut state) = control.state.lock() {
            state.manifest_sha256 = None;
            state.semantic_revision = 0;
        }
        return Ok(());
    };
    let digest = &version.selection.manifest_sha256;
    let previous = fork.semantic_status_for(digest)?;
    if let Ok(mut state) = control.state.lock() {
        state.manifest_sha256 = Some(digest.clone());
        state.semantic_revision = previous.as_ref().map_or(0, |state| state.revision);
    }
    if previous
        .as_ref()
        .is_some_and(|state| state.revision == revision && state.ann.is_some())
    {
        return Ok(());
    }
    progress(control, sink, "loading", 0, 0);
    let models = version.models(&cancelled)?;
    let result = fork.index_semantic(&models, &cancelled, &|done, total| {
        progress(control, sink, "embedding", done, total)
    })?;
    if let Ok(mut state) = control.state.lock() {
        state.semantic_revision = result["index"]["revision"]
            .as_i64()
            .ok_or("Semantic revision is missing.")?;
    }
    Ok(())
}

fn finish_cycle(
    control: &Control,
    sink: &EventSink,
    cycle: &CancellationToken,
    result: Result<()>,
) -> Result<()> {
    // Retire the ID before publishing a terminal event; a stop sent from
    // that event must not be accepted for a completed cycle.
    *control
        .active
        .lock()
        .map_err(|_| "Context watcher control lock was poisoned.")? = None;
    // A stop received after update succeeds cannot undo its committed work.
    let cancelled = result.is_err() && (control.stopped.is_cancelled() || cycle.is_cancelled());
    progress(
        control,
        sink,
        if cancelled {
            "cancelled"
        } else if result.is_ok() {
            "finished"
        } else {
            "error"
        },
        1,
        1,
    );
    if let Ok(mut state) = control.state.lock() {
        state.operation = None;
        let native_error = control
            .watch_error
            .lock()
            .map(|mut error| std::mem::take(&mut *error))
            .unwrap_or_else(|_| "Context watcher error lock was poisoned.".into());
        state.error = if cancelled {
            String::new()
        } else {
            result.err().map_or(native_error, |error| error.to_string())
        };
        state.status = if !state.error.is_empty() {
            "error"
        } else if cancelled {
            "cancelled"
        } else {
            "watching"
        }
        .into();
    }
    Ok(())
}

fn watch(
    root: &Path,
    engine: &Arc<Mutex<ContextEngine>>,
    resources: &SemanticResources,
    control: &Arc<Control>,
    receiver: Receiver<()>,
    sink: &EventSink,
) -> Result<()> {
    let event_root = root.to_owned();
    let event_control = control.clone();
    let metadata = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let event_metadata = metadata.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let relevant_path = |path: &Path| {
            scan::watch_event_relevant(&event_root, path)
                || event_metadata
                    .lock()
                    .is_ok_and(|files| files.iter().any(|file| file.starts_with(path)))
        };
        let relevant = match event {
            Ok(event) => {
                if event.need_rescan() {
                    event_control.reset_watches.store(true, Ordering::Relaxed);
                }
                if !matches!(event.kind, EventKind::Access(_))
                    && let Ok(mut paths) = event_control.changed_paths.lock()
                {
                    for path in &event.paths {
                        if relevant_path(path) {
                            if paths.len() < 256 {
                                paths.insert(path.clone());
                            } else {
                                event_control.reset_watches.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
                !matches!(event.kind, EventKind::Access(_))
                    && (event.need_rescan() || event.paths.iter().any(|path| relevant_path(path)))
            }
            Err(error) => {
                event_control.reset_watches.store(true, Ordering::Relaxed);
                if let Ok(mut message) = event_control.watch_error.lock() {
                    *message = error.to_string();
                }
                true
            }
        };
        if relevant {
            let _ = event_control.wake.try_send(());
        }
    })?;
    let mut watched = BTreeSet::new();
    observe_paths(&mut watcher, root, &mut watched, &metadata, &|| {
        control.stopped.is_cancelled()
    })?;
    let mut pending = true;
    while !control.stopped.is_cancelled() {
        if !pending {
            match receiver.recv_timeout(Duration::from_secs(1)) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let started = Instant::now();
        while !control.stopped.is_cancelled() && started.elapsed() < Duration::from_secs(2) {
            if receiver.recv_timeout(Duration::from_millis(250)).is_err() {
                break;
            }
        }
        if control.stopped.is_cancelled() {
            break;
        }
        let changed = std::mem::take(
            &mut *control
                .changed_paths
                .lock()
                .map_err(|_| "Context watcher path lock was poisoned.")?,
        );
        let reset = control.reset_watches.swap(false, Ordering::Relaxed);
        let invalidated = watched
            .iter()
            .filter(|path| reset || changed.iter().any(|changed| path.starts_with(changed)))
            .cloned()
            .collect::<Vec<_>>();
        for path in invalidated {
            if let Err(error) = watcher.unwatch(&path)
                && !matches!(error.kind, notify::ErrorKind::WatchNotFound)
            {
                return Err(error.into());
            }
            watched.remove(&path);
        }
        let id = format!("watch-{}", uuid::Uuid::new_v4().simple());
        let cycle = CancellationToken::new();
        *control
            .active
            .lock()
            .map_err(|_| "Context watcher control lock was poisoned.")? =
            Some((id.clone(), cycle.clone()));
        if let Ok(mut state) = control.state.lock() {
            state.operation = Some(ContextOperation {
                operation_id: id,
                action: "watchWorkspace".into(),
                project_root: root.to_string_lossy().into_owned(),
                phase: "queued".into(),
                completed: 0,
                total: 0,
            });
        }
        let result = observe_paths(&mut watcher, root, &mut watched, &metadata, &|| {
            control.stopped.is_cancelled() || cycle.is_cancelled()
        })
        .and_then(|_| update(engine, resources, control, sink, &cycle));
        let retry = control
            .watch_error
            .lock()
            .is_ok_and(|error| !error.is_empty());
        finish_cycle(control, sink, &cycle, result)?;
        pending = receiver.try_recv().is_ok() || (retry && !cycle.is_cancelled());
    }
    if let Ok(mut state) = control.state.lock() {
        state.enabled = false;
        state.status = "stopped".into();
        state.operation = None;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn wait(monitor: &ContextMonitor, predicate: impl Fn(&Value) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let state = monitor.status();
            assert_ne!(state["status"], "error", "{state}");
            if predicate(&state) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Native watch did not reach its boundary: {state}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn recovered_watch_clears_transient_error_and_can_cancel_while_queued() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("workspace");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("fixture.md"), "# Ready").unwrap();
        let engine = Arc::new(Mutex::new(
            ContextEngine::open(&root, &temp.path().join("data/db")).unwrap(),
        ));
        let monitor = ContextMonitor::start(
            root,
            engine.clone(),
            Arc::new(SemanticResources::new(temp.path().join("models"))),
            temp.path().join("config.json"),
            CancellationToken::new(),
            Arc::new(|_| {}),
        )
        .unwrap();
        wait(&monitor, |state| state["status"] == "watching");
        *monitor.control.watch_error.lock().unwrap() = "transient native failure".to_owned();
        monitor.wake();
        let deadline = Instant::now() + Duration::from_secs(6);
        while monitor.status()["status"] != "error" && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(monitor.status()["error"], "transient native failure");
        let guard = engine.lock().unwrap();
        monitor.wake();
        let deadline = Instant::now() + Duration::from_secs(5);
        let op = loop {
            if let Some(op) = monitor.operation()
                && op.phase == "structure"
            {
                break op;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        assert!(monitor.cancel_operation(&op.operation_id));
        let deadline = Instant::now() + Duration::from_secs(2);
        while monitor.operation().is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        let queued = monitor.operation().is_some();
        drop(guard);
        assert!(!queued, "cancel waited for the engine");
        monitor.wake();
        wait(&monitor, |state| {
            state["status"] == "watching" && state["error"] == ""
        });
    }

    #[test]
    fn stop_at_watch_completion_reports_the_committed_outcome() {
        const OPERATION: &str = "watch-fixture";
        for (stop_before_commit, expected_phase, expected_status) in [
            (true, "cancelled", "cancelled"),
            (false, "finished", "watching"),
        ] {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().join("workspace");
            fs::create_dir(&root).unwrap();
            let root = crate::config::canonical_project(&root).unwrap();
            fs::write(root.join("source.md"), "# Committed watch evidence\n").unwrap();
            let database = temporary.path().join("application/context.sqlite3");
            let engine = Arc::new(Mutex::new(ContextEngine::open(&root, &database).unwrap()));
            let resources = SemanticResources::new(temporary.path().join("resources"));
            let cycle = CancellationToken::new();
            let (wake, _receiver) = mpsc::sync_channel(1);
            let monitor = Arc::new(ContextMonitor {
                configuration: temporary.path().join("application/config.json"),
                control: Arc::new(Control {
                    stopped: CancellationToken::new(),
                    wake,
                    active: Mutex::new(Some((OPERATION.into(), cycle.clone()))),
                    watch_error: Mutex::new(String::new()),
                    changed_paths: Mutex::new(BTreeSet::new()),
                    reset_watches: AtomicBool::new(false),
                    state: Mutex::new(ContextWatchState {
                        enabled: true,
                        status: "starting".into(),
                        backend: "fixture".into(),
                        project_root: root.to_string_lossy().into_owned(),
                        revision: 0,
                        semantic_revision: 0,
                        manifest_sha256: None,
                        operation: Some(ContextOperation {
                            operation_id: OPERATION.into(),
                            project_root: root.to_string_lossy().into_owned(),
                            action: "watchWorkspace".into(),
                            phase: "queued".into(),
                            completed: 0,
                            total: 0,
                        }),
                        error: String::new(),
                    }),
                }),
                thread: None,
            });
            let events = Arc::new(Mutex::new(Vec::new()));
            let received = events.clone();
            let watcher = monitor.clone();
            let sink: EventSink = Arc::new(move |event| {
                if stop_before_commit && event["phase"] == "structure" {
                    assert!(watcher.cancel_operation(OPERATION));
                } else if matches!(event["phase"].as_str(), Some("finished" | "cancelled")) {
                    assert!(!watcher.cancel_operation(OPERATION));
                }
                received.lock().unwrap().push(event);
            });
            let result = update(&engine, &resources, &monitor.control, &sink, &cycle);
            assert_eq!(result.is_err(), stop_before_commit);
            let revision = i64::from(!stop_before_commit);
            // The test controls when the token flips, and proves that the completed
            // branch already committed its revision through a separate read-only connection.
            let persisted = reverie_context::database_status(&database).unwrap();
            assert_eq!(persisted["revision"], revision);
            assert_eq!(persisted["files"], revision);
            if !stop_before_commit {
                assert!(monitor.cancel_operation(OPERATION));
            }
            finish_cycle(&monitor.control, &sink, &cycle, result).unwrap();
            let events = events.lock().unwrap();
            assert_eq!(events.len(), 2);
            assert_eq!(events[1]["operation_id"], OPERATION);
            assert_eq!(events[1]["phase"], expected_phase);
            let status = monitor.status();
            assert_eq!(status["status"], expected_status);
            assert_eq!(status["revision"], revision);
            assert_eq!(status["error"], "");
            assert!(monitor.operation().is_none());
            assert!(!monitor.cancel_operation(OPERATION));
        }
    }

    #[test]
    fn native_watch_follows_external_gitfile_metadata_and_releases_old_roots() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("workspace");
        let git = temporary.path().join("metadata");
        let common = temporary.path().join("common");
        let next = temporary.path().join("next");
        for directory in [&root, &git, &common.join("info"), &next.join("info")] {
            fs::create_dir_all(directory).unwrap();
        }
        let root = crate::config::canonical_project(&root).unwrap();
        fs::write(root.join(".git"), "gitdir: ../metadata\n").unwrap();
        fs::write(git.join("commondir"), "../common\n").unwrap();
        fs::write(common.join("info/exclude"), "").unwrap();
        fs::write(next.join("info/exclude"), "").unwrap();
        fs::write(root.join("source.md"), "# ExternalGitMetadataEvidence\n").unwrap();
        let engine = Arc::new(Mutex::new(
            ContextEngine::open(&root, &temporary.path().join("application/context.sqlite3"))
                .unwrap(),
        ));
        let cycles = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = cycles.clone();
        let monitor = ContextMonitor::start(
            root.clone(),
            engine.clone(),
            Arc::new(SemanticResources::new(temporary.path().join("resources"))),
            temporary.path().join("application/config.json"),
            CancellationToken::new(),
            Arc::new(move |event| {
                if event["phase"] == "structure" {
                    observed.fetch_add(1, Ordering::Relaxed);
                }
            }),
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > 0 && state["status"] == "watching"
        });
        let visible = || {
            !engine
                .lock()
                .unwrap()
                .query("ExternalGitMetadataEvidence", 10, 12000)
                .unwrap()
                .is_empty()
        };
        assert!(visible());
        let mut revision = monitor.status()["revision"].as_i64().unwrap();
        let advance = |revision| {
            wait(&monitor, |state| {
                state["revision"].as_i64().unwrap_or_default() > revision
                    && state["status"] == "watching"
            })
        };
        fs::write(common.join("info/exclude"), "/source.md\n").unwrap();
        advance(revision);
        assert!(!visible());
        revision = monitor.status()["revision"].as_i64().unwrap();
        fs::rename(common.join("info"), common.join("info.previous")).unwrap();
        advance(revision);
        assert!(visible());
        revision = monitor.status()["revision"].as_i64().unwrap();
        fs::create_dir(common.join("info")).unwrap();
        fs::write(common.join("info/exclude"), "/source.md\n").unwrap();
        advance(revision);
        assert!(!visible());
        revision = monitor.status()["revision"].as_i64().unwrap();
        fs::write(git.join("commondir"), "../next\n").unwrap();
        advance(revision);
        assert!(visible());
        revision = monitor.status()["revision"].as_i64().unwrap();
        thread::sleep(Duration::from_millis(600));
        let quiet_cycles = cycles.load(Ordering::Relaxed);
        fs::write(common.join("info/exclude"), "").unwrap();
        fs::write(next.join("HEAD"), "ignored native event\n").unwrap();
        thread::sleep(Duration::from_millis(600));
        assert_eq!(monitor.status()["revision"], revision);
        assert_eq!(cycles.load(Ordering::Relaxed), quiet_cycles);
        fs::write(next.join("info/exclude"), "/source.md\n").unwrap();
        advance(revision);
        assert!(!visible());
        monitor.stop();
        drop(monitor);
        fs::rename(next, temporary.path().join("released")).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn native_watch_missing_gitdir_does_not_lock_workspace_parent() {
        let temporary = tempfile::tempdir().unwrap();
        let parent = temporary.path().join("scope");
        let root = parent.join("workspace");
        fs::create_dir_all(&root).unwrap();
        let root = crate::config::canonical_project(&root).unwrap();
        fs::write(root.join(".git"), "gitdir: ../missing\n").unwrap();
        fs::write(root.join("source.md"), "# Missing metadata directory\n").unwrap();
        let engine = Arc::new(Mutex::new(
            ContextEngine::open(&root, &temporary.path().join("application/context.sqlite3"))
                .unwrap(),
        ));
        let monitor = ContextMonitor::start(
            root,
            engine,
            Arc::new(SemanticResources::new(temporary.path().join("resources"))),
            temporary.path().join("application/config.json"),
            CancellationToken::new(),
            Arc::new(|_| {}),
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > 0 && state["status"] == "watching"
        });
        let renamed = fs::rename(&parent, temporary.path().join("moved"));
        monitor.stop();
        drop(monitor);
        renamed.unwrap();
    }

    #[test]
    fn native_watch_updates_git_exclude_without_source_changes() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("workspace");
        fs::create_dir_all(root.join(".git/info")).unwrap();
        let root = crate::config::canonical_project(&root).unwrap();
        fs::write(root.join("source.md"), "# GitExcludeEvidence\n").unwrap();
        fs::write(root.join("stable.md"), "# Stable workspace file\n").unwrap();
        fs::create_dir_all(root.join("nested/.git/info")).unwrap();
        fs::write(root.join("nested/.git/info/exclude"), "").unwrap();
        fs::write(root.join("nested/note.md"), "# NestedRepositoryEvidence\n").unwrap();
        fs::write(root.join(".git/info/exclude"), "source.md\n").unwrap();
        let engine = Arc::new(Mutex::new(
            ContextEngine::open(&root, &temporary.path().join("application/context.sqlite3"))
                .unwrap(),
        ));
        let monitor = ContextMonitor::start(
            root.clone(),
            engine.clone(),
            Arc::new(SemanticResources::new(temporary.path().join("resources"))),
            temporary.path().join("application/config.json"),
            CancellationToken::new(),
            Arc::new(|_| {}),
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > 0 && state["status"] == "watching"
        });
        let revision = monitor.status()["revision"].as_i64().unwrap();
        assert!(
            engine
                .lock()
                .unwrap()
                .query("GitExcludeEvidence", 10, 12000)
                .unwrap()
                .is_empty()
        );
        fs::write(root.join(".git/info/exclude"), "").unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > revision
                && state["status"] == "watching"
        });
        assert_eq!(
            engine
                .lock()
                .unwrap()
                .query("GitExcludeEvidence", 10, 12000)
                .unwrap()[0]
                .file_path,
            "source.md"
        );
        let revision = monitor.status()["revision"].as_i64().unwrap();
        fs::write(root.join(".git/info/exclude"), "source.md\n").unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > revision
                && state["status"] == "watching"
        });
        assert!(
            engine
                .lock()
                .unwrap()
                .query("GitExcludeEvidence", 10, 12000)
                .unwrap()
                .is_empty()
        );
        let revision = monitor.status()["revision"].as_i64().unwrap();
        fs::rename(root.join(".git"), root.join(".git.previous")).unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > revision
                && state["status"] == "watching"
        });
        assert_eq!(
            engine
                .lock()
                .unwrap()
                .query("GitExcludeEvidence", 10, 12000)
                .unwrap()[0]
                .file_path,
            "source.md"
        );
        let revision = monitor.status()["revision"].as_i64().unwrap();
        fs::create_dir_all(root.join(".git/info")).unwrap();
        fs::write(root.join(".git/info/exclude"), "source.md\n").unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > revision
                && state["status"] == "watching"
        });
        assert!(
            engine
                .lock()
                .unwrap()
                .query("GitExcludeEvidence", 10, 12000)
                .unwrap()
                .is_empty()
        );
        let revision = monitor.status()["revision"].as_i64().unwrap();
        fs::rename(root.join("nested"), root.join("nested.previous")).unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > revision
                && state["status"] == "watching"
        });
        assert_eq!(
            engine
                .lock()
                .unwrap()
                .query("NestedRepositoryEvidence", 10, 12000)
                .unwrap()[0]
                .file_path,
            "nested.previous/note.md"
        );
        monitor.stop();
    }

    #[test]
    fn native_watch_updates_nested_files_ignore_rules_and_releases_on_stop() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let root = crate::config::canonical_project(&root).unwrap();
        fs::write(root.join("source.md"), "# First note\n原始证据\n").unwrap();
        let database = temporary.path().join("application/context.sqlite3");
        let engine = Arc::new(Mutex::new(ContextEngine::open(&root, &database).unwrap()));
        let resources = Arc::new(SemanticResources::new(temporary.path().join("resources")));
        let events = Arc::new(Mutex::new(Vec::new()));
        let received = events.clone();
        let sink: EventSink = Arc::new(move |event| received.lock().unwrap().push(event));
        let monitor = ContextMonitor::start(
            root.clone(),
            engine.clone(),
            resources,
            temporary.path().join("application/config.json"),
            CancellationToken::new(),
            sink,
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > 0 && state["status"] == "watching"
        });
        let original = monitor.status()["revision"].as_i64().unwrap();
        fs::create_dir(root.join(".runtime")).unwrap();
        fs::write(
            root.join(".runtime/cache.md"),
            "Cached output must be excluded",
        )
        .unwrap();
        thread::sleep(Duration::from_millis(600));
        assert_eq!(monitor.status()["revision"], original);
        fs::create_dir_all(root.join("stories/chapter")).unwrap();
        fs::write(
            root.join("stories/chapter/new.md"),
            "# Next chapter\n新增线索\n",
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > original
                && state["status"] == "watching"
        });
        let next = monitor.status()["revision"].as_i64().unwrap();
        assert_eq!(
            engine.lock().unwrap().query("新增线索", 10, 12000).unwrap()[0].file_path,
            "stories/chapter/new.md"
        );
        fs::rename(root.join("stories/chapter"), root.join("stories/old")).unwrap();
        fs::create_dir(root.join("stories/chapter")).unwrap();
        fs::write(
            root.join("stories/chapter/new.md"),
            "# Replaced directory\n重建目录线索\n",
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > next && state["status"] == "watching"
        });
        let replaced = monitor.status()["revision"].as_i64().unwrap();
        fs::write(
            root.join("stories/chapter/new.md"),
            "# Changed again\n后续目录线索\n",
        )
        .unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > replaced
                && state["status"] == "watching"
        });
        assert_eq!(
            engine
                .lock()
                .unwrap()
                .query("后续目录线索", 10, 12000)
                .unwrap()[0]
                .file_path,
            "stories/chapter/new.md"
        );
        let next = monitor.status()["revision"].as_i64().unwrap();
        fs::write(root.join(".gitignore"), "stories/\n").unwrap();
        wait(&monitor, |state| {
            state["revision"].as_i64().unwrap_or_default() > next && state["status"] == "watching"
        });
        assert!(
            engine
                .lock()
                .unwrap()
                .query("新增线索", 10, 12000)
                .unwrap()
                .is_empty()
        );
        let final_revision = monitor.status()["revision"].as_i64().unwrap();
        monitor.stop();
        assert_eq!(monitor.status()["enabled"], false);
        drop(monitor);
        fs::write(root.join("source.md"), "# Stopped\n停止后不再更新\n").unwrap();
        assert_eq!(
            engine.lock().unwrap().status().unwrap()["revision"],
            final_revision
        );
        let events = events.lock().unwrap();
        assert!(
            !events
                .iter()
                .any(|event| event["automatic"] == true && event["phase"] == "embedding")
        );
        assert!(
            events
                .iter()
                .any(|event| event["automatic"] == true && event["phase"] == "finished")
        );
    }
}
