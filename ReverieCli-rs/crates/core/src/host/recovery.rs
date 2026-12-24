//! Private orchestration for the native tracked-file recovery ledger.

use crate::{
    Result,
    recovery::{Checkpoint, RecoveryOwner, RecoveryStore, RollbackJournal, RootLease},
    session::{
        SessionStore,
        context::ContextCheckpoint,
        disk_recovery::{DiskRecoveryEvent, PreparedDiskRecovery},
    },
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

pub const CHECKPOINT_KEY: &str = "_native_recovery_checkpoint";
pub(crate) const DEFERRED_KEY: &str = "_native_recovery_deferred";

pub struct RecoveryRun {
    pub store: RecoveryStore,
    pub owner: RecoveryOwner,
    pub lease: RootLease,
    pub run_id: String,
    checkpoint: Checkpoint,
    queued_request: Option<Value>,
}

impl RecoveryRun {
    /// Resolve queued identity only from the actual session database, never caller checkpoint fields.
    pub(crate) fn prepare_host(
        app_root: &Path,
        sessions: &SessionStore,
        session_id: &str,
        run_id: &str,
        root: &Path,
        request: &Value,
    ) -> Result<Self> {
        sessions.check_saved_prompt(session_id, run_id, request)?;
        if request.get("_native_recovery_invalidated").is_some() {
            return Err(
                "This recovery continuation was invalidated by a committed restore.".into(),
            );
        }
        if request.get(DEFERRED_KEY).is_some()
            && sessions.deferred_recovery(session_id, run_id)?.is_none()
        {
            return Err("Caller metadata cannot establish a native deferred queue.".into());
        }
        let existing: Option<(String, String, String, String)> = read_session(sessions)?
            .query_row(
                "SELECT session_id,state,request,execution_root FROM task_runs WHERE id=?",
                [run_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        if let Some((owner, state, encoded, execution_root)) = existing {
            let saved: Value = serde_json::from_str(&encoded)?;
            if owner != session_id
                || !["queued", "running"].contains(&state.as_str())
                || saved["_native_started"] == true
                || (saved["promptAlreadySaved"] == true) != (request["promptAlreadySaved"] == true)
                || saved.get("_native_recovery_invalidated").is_some()
                || saved_root(&execution_root)?.canonicalize()? != root.canonicalize()?
            {
                return Err(
                    "Recovery run owner, state or original execution root does not match.".into(),
                );
            }
            if saved.get(CHECKPOINT_KEY).is_some() {
                if request
                    .get(CHECKPOINT_KEY)
                    .is_some_and(|value| saved.get(CHECKPOINT_KEY) != Some(value))
                {
                    return Err("The caller checkpoint differs from its saved run.".into());
                }
                let mut prepared =
                    Self::prepare(app_root, sessions, session_id, run_id, root, &saved, true)?;
                if saved.get(DEFERRED_KEY).is_some() {
                    let (_, queued) = sessions
                        .deferred_recovery(session_id, run_id)?
                        .ok_or("The deferred queue has no original native binding.")?;
                    if !queued.ready
                        || queued.root_identity.as_deref() != Some(prepared.lease.identity()?)
                    {
                        return Err(
                            "Deferred recovery is not ready at its original directory identity."
                                .into(),
                        );
                    }
                    prepared.queued_request = Some(saved);
                }
                return Ok(prepared);
            }
            if saved.get(DEFERRED_KEY).is_some() {
                sessions
                    .deferred_recovery(session_id, run_id)?
                    .ok_or("The deferred queue has no original native binding.")?;
                return Err(
                    "The deferred queue must prepare its final execution root before Host start."
                        .into(),
                );
            }
        }
        if request.get(CHECKPOINT_KEY).is_some() {
            return Err("Caller-provided recovery checkpoints cannot authorize a new run.".into());
        }
        Self::prepare(app_root, sessions, session_id, run_id, root, request, false)
    }

    pub fn prepare(
        app_root: &Path,
        sessions: &SessionStore,
        session_id: &str,
        run_id: &str,
        root: &Path,
        saved_request: &Value,
        resume_original: bool,
    ) -> Result<Self> {
        if !saved_request.is_object() || saved_request.get("_native_recovery_invalidated").is_some()
        {
            return Err(
                "Recovery requires an object request with a valid original continuation.".into(),
            );
        }
        let owner = RecoveryOwner::new(&sessions.database_path, session_id)?;
        let store = RecoveryStore::open(app_root)?;
        let lease = store.shared_lease(root)?;
        let checkpoint = if resume_original {
            let (reference, execution_root) = run_request(sessions, session_id, run_id)?
                .ok_or("Original recovery run reference is missing.")?;
            let checkpoint = store
                .checkpoint_for_run(&owner, run_id)?
                .ok_or("Original recovery checkpoint is missing.")?;
            if reference != *saved_request
                || reference[CHECKPOINT_KEY].as_str() != Some(checkpoint.id.as_str())
                || saved_root(&execution_root)?.canonicalize()? != lease.root()
            {
                return Err(
                    "Original recovery checkpoint does not match its committed run request.".into(),
                );
            }
            managed_checkpoint(sessions, &owner, &checkpoint)?;
            checkpoint
        } else {
            let source = sessions.context_snapshot(session_id)?;
            let context = sessions.checkpoint_context(&source)?;
            let checkpoint = store.prepare_checkpoint(
                &owner,
                run_id,
                serde_json::to_value(context)?,
                "Before request",
                source.source.message_count.try_into()?,
            )?;
            if checkpoint.state != "prepared" {
                return Err(
                    "An existing bound recovery run must use its original resume path.".into(),
                );
            }
            checkpoint
        };
        Ok(Self {
            store,
            owner,
            lease,
            run_id: run_id.into(),
            checkpoint,
            queued_request: None,
        })
    }

    /// Persist root intent before crossing ledgers, then the exact reference, bind, and ready.
    /// Every session step is a queued/revision/source CAS; failures preserve their real boundary.
    pub(crate) fn prepare_queued(
        app_root: &Path,
        sessions: &mut SessionStore,
        session_id: &str,
        run_id: &str,
        root: &Path,
        revision: i64,
    ) -> Result<(Self, i64)> {
        let (saved, queued) = sessions
            .deferred_recovery(session_id, run_id)?
            .ok_or("Task is not a native deferred queue.")?;
        if saved["state"] != "queued"
            || saved["revision"] != revision
            || saved["request"]["_native_started"] == true
            || saved["request"]
                .get("_native_recovery_invalidated")
                .is_some()
        {
            return Err("Queued recovery state or revision conflict.".into());
        }
        sessions.check_saved_prompt(session_id, run_id, &saved["request"])?;
        let source = sessions.context_snapshot(session_id)?;
        if source.source != queued.context.source {
            return Err("The queued original context changed before root preparation.".into());
        }
        sessions.verify_context_checkpoint(&source, &queued.context)?;
        if queued.ready {
            let prepared = Self::prepare_host(
                app_root,
                sessions,
                session_id,
                run_id,
                root,
                &saved["request"],
            )?;
            return Ok((prepared, revision));
        }
        let owner = RecoveryOwner::new(&sessions.database_path, session_id)?;
        let store = RecoveryStore::open(app_root)?;
        let lease = store.shared_lease(root)?;
        let revision = sessions.prepare_queued_root(session_id, run_id, revision, &lease)?;
        let checkpoint = store.prepare_checkpoint(
            &owner,
            run_id,
            serde_json::to_value(&queued.context)?,
            "Before request",
            queued.context.source.message_count.try_into()?,
        )?;
        let prepared = Self {
            store,
            owner,
            lease,
            run_id: run_id.into(),
            checkpoint,
            queued_request: None,
        };
        let revision = sessions.reference_queued_checkpoint(
            session_id,
            run_id,
            revision,
            prepared.checkpoint_id(),
            false,
        )?;
        prepared.bind(sessions)?;
        prepared.lease.identity()?;
        let revision = sessions.reference_queued_checkpoint(
            session_id,
            run_id,
            revision,
            prepared.checkpoint_id(),
            true,
        )?;
        Ok((prepared, revision))
    }

    pub(super) fn check_root_identity(&self, expected: &str) -> Result<()> {
        if self.lease.identity()? != expected {
            return Err("AiO acceptance review directory identity changed.".into());
        }
        Ok(())
    }

    pub fn checkpoint_id(&self) -> &str {
        &self.checkpoint.id
    }

    pub fn request_with_checkpoint(&self, request: &Value) -> Result<Value> {
        let mut saved = self
            .queued_request
            .clone()
            .unwrap_or_else(|| request.clone());
        if self.queued_request.is_some() {
            for (key, value) in request
                .as_object()
                .ok_or("Recovery request must be an object.")?
            {
                if saved.get(key).is_some_and(|original| original != value)
                    && !matches!(key.as_str(), "executionRoot" | "goalContext")
                {
                    return Err(
                        "The started request differs from its complete original queued content."
                            .into(),
                    );
                }
                saved[key] = value.clone();
            }
        }
        let mut request = saved;
        let object = request
            .as_object_mut()
            .ok_or("Recovery request must be an object.")?;
        if object
            .get(CHECKPOINT_KEY)
            .is_some_and(|value| value.as_str() != Some(self.checkpoint_id()))
        {
            return Err("Recovery request already refers to another checkpoint.".into());
        }
        object.insert(CHECKPOINT_KEY.into(), json!(self.checkpoint_id()));
        Ok(request)
    }

    /// Bind only after the session transaction has committed this exact run reference.
    pub fn bind(&self, sessions: &SessionStore) -> Result<()> {
        check_owner(sessions, &self.owner)?;
        let (reference, execution_root) =
            run_request(sessions, &self.owner.session_id, &self.run_id)?
                .ok_or("Recovery run has not committed its session reference.")?;
        if reference[CHECKPOINT_KEY].as_str() != Some(self.checkpoint_id())
            || saved_root(&execution_root)?.canonicalize()? != self.lease.root()
        {
            return Err("Recovery run references a different checkpoint.".into());
        }
        self.store
            .bind_checkpoint(&self.owner, self.checkpoint_id(), &self.run_id)?;
        Ok(())
    }
}

fn read_session(sessions: &SessionStore) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        &sessions.database_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn run_request(
    sessions: &SessionStore,
    session_id: &str,
    run_id: &str,
) -> Result<Option<(Value, String)>> {
    let request: Option<(String, String)> = read_session(sessions)?
        .query_row(
            "SELECT request,execution_root FROM task_runs WHERE id=?1 AND session_id=?2",
            params![run_id, session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(request
        .map(|(request, root)| serde_json::from_str(&request).map(|request| (request, root)))
        .transpose()?)
}

fn saved_root(root: &str) -> Result<PathBuf> {
    let root = PathBuf::from(root);
    if !root.is_absolute() {
        return Err("Recovery cannot establish an absolute original execution root.".into());
    }
    Ok(root)
}

fn check_owner(sessions: &SessionStore, owner: &RecoveryOwner) -> Result<()> {
    if RecoveryOwner::new(&sessions.database_path, &owner.session_id)? != *owner {
        return Err("Recovery state belongs to another session database.".into());
    }
    Ok(())
}

fn managed_checkpoint(
    sessions: &SessionStore,
    owner: &RecoveryOwner,
    checkpoint: &Checkpoint,
) -> Result<ContextCheckpoint> {
    check_owner(sessions, owner)?;
    if checkpoint.owner != *owner {
        return Err("Recovery checkpoint belongs to another owner.".into());
    }
    let context: ContextCheckpoint = serde_json::from_value(checkpoint.context.clone())?;
    let name = context
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Recovery checkpoint lacks its managed name.")?;
    if sessions.load_context_checkpoint(&owner.session_id, name)? != context {
        return Err("Recovery checkpoint differs from its managed source.".into());
    }
    Ok(context)
}

/// Observe only. No binding, operation reconciliation, file replay or compensation occurs here.
pub fn snapshot(
    store: &RecoveryStore,
    sessions: &SessionStore,
    owner: &RecoveryOwner,
) -> Result<Value> {
    check_owner(sessions, owner)?;
    let current = sessions.context_snapshot(&owner.session_id)?;
    let operations = store.operations(owner)?;
    let checkpoints = store.checkpoints(owner)?;
    let journals = store.journals(owner)?;
    let mut modified_files = BTreeSet::new();
    let mut creates = 0;
    let mut modifies = 0;
    let mut pending = 0;
    let public_operations = operations.iter().rev().take(100).map(|operation| {
        let create = operation.before.bytes.is_none();
        json!({"id":operation.id,"operation_type":if create {"file_creation"} else {"file_modification"},
            "timestamp":operation.created_at,"description":if create {"Created tracked file"} else {"Modified tracked file"},
            "file_operation":{"file_path":operation.relative_path,"operation":if create {"create"} else {"modify"}},
            "state":operation.state,"run_id":operation.identity.run_id,"call_id":operation.identity.call_id})
    }).collect::<Vec<_>>();
    for operation in &operations {
        modified_files.insert(operation.relative_path.clone());
        if operation.before.bytes.is_none() {
            creates += 1;
        } else {
            modifies += 1;
        }
        if matches!(operation.state.as_str(), "prepared" | "unknown") {
            pending += 1;
        }
    }
    let public_checkpoints = checkpoints.iter().take(100).map(|checkpoint| {
        let files = operations.iter().filter(|operation| operation.sequence > checkpoint.boundary && operation.state == "applied")
            .map(|operation| operation.id.as_str()).collect::<Vec<_>>();
        json!({"id":checkpoint.id,"session_id":owner.session_id,"description":checkpoint.description,
            "created_at":checkpoint.created_at,"message_count":checkpoint.message_count,"file_checkpoints":files})
    }).collect::<Vec<_>>();
    let public_journals = journals.iter().take(100).map(|journal| {
        json!({"id":journal.id,"checkpoint_id":journal.plan.checkpoint_id,"status":journal.state,
            "paths":journal.plan.items.iter().map(|item| &item.relative_path).collect::<Vec<_>>(),"error_count":journal.errors.len()})
    }).collect::<Vec<_>>();
    let pending_journals = journals
        .iter()
        .filter(|journal| {
            !matches!(
                journal.state.as_str(),
                "committed" | "compensated" | "conflict"
            )
        })
        .count();
    Ok(
        json!({"available":true,"session_id":owner.session_id,"revision":current.source.revision,
        "summary":{"available":true,"total_operations":operations.len(),"operation_counts":{"file_creation":creates,"file_modification":modifies},
            "modified_files":modified_files,"checkpoint_count":checkpoints.len(),"unresolved_operations":pending,"pending_journals":pending_journals,
            "can_undo":false,"can_redo":false,"tracked_tools":["create_file","str_replace_editor"]},
        "checkpoints":public_checkpoints,"operations":public_operations,"journals":public_journals}),
    )
}

pub struct RollbackRequest<'a> {
    pub session_id: &'a str,
    pub checkpoint_id: &'a str,
    pub expected_revision: Option<i64>,
    pub confirmed: bool,
    pub writable: bool,
    pub cancel: &'a CancellationToken,
}

struct Progress {
    stage: &'static str,
    journal: Option<String>,
}

/// Caller also enforces its active prompt/terminal guards before entering this coordinator.
pub fn rollback(
    app_root: &Path,
    sessions: &mut SessionStore,
    request: RollbackRequest<'_>,
) -> Result<Value> {
    if !request.confirmed {
        return Ok(failure(
            "unconfirmed",
            "Checkpoint recovery requires explicit confirmation.",
        ));
    }
    if !request.writable {
        return Ok(failure(
            "denied",
            "Read-only permission does not allow checkpoint recovery.",
        ));
    }
    if request.cancel.is_cancelled() {
        return Ok(failure(
            "cancelled",
            "Checkpoint recovery was cancelled before it started.",
        ));
    }
    let mut progress = Progress {
        stage: "preflight",
        journal: None,
    };
    match rollback_checked(app_root, sessions, &request, &mut progress) {
        Ok(result) => Ok(result),
        Err(_) => {
            let status = if progress.stage == "preflight" {
                "conflict"
            } else {
                "recovery_required"
            };
            let message = if progress.stage == "preflight" {
                "Checkpoint recovery preflight failed; no tracked files were changed."
            } else {
                "Checkpoint recovery requires explicit reconciliation before another tracked write."
            };
            let observed = progress.journal.as_deref().and_then(|id| {
                let store = RecoveryStore::open_read_only(app_root).ok()?;
                let owner = RecoveryOwner::new(&sessions.database_path, request.session_id).ok()?;
                let journal = store
                    .journals(&owner)
                    .ok()?
                    .into_iter()
                    .find(|journal| journal.id == id)?;
                Some(journal_failure(&store, &owner, &journal, message))
            });
            let mut result = observed.unwrap_or_else(|| failure(status, message));
            result["diagnostic"] = json!(progress.stage);
            result["journal_id"] = json!(progress.journal);
            Ok(result)
        }
    }
}

fn rollback_checked(
    app_root: &Path,
    sessions: &mut SessionStore,
    request: &RollbackRequest<'_>,
    progress: &mut Progress,
) -> Result<Value> {
    let owner = RecoveryOwner::new(&sessions.database_path, request.session_id)?;
    let current = sessions.context_snapshot(request.session_id)?;
    let store = RecoveryStore::open(app_root)?;
    let checkpoint = store
        .checkpoints(&owner)?
        .into_iter()
        .find(|checkpoint| checkpoint.id == request.checkpoint_id)
        .ok_or("Recovery checkpoint is not owned by the selected session.")?;
    let target = managed_checkpoint(sessions, &owner, &checkpoint)?;
    let journals = store.journals(&owner)?;
    let relevant = journals
        .iter()
        .filter(|journal| journal.plan.checkpoint_id == checkpoint.id)
        .collect::<Vec<_>>();
    let mut roots = store.rollback_roots(&owner, &checkpoint.id)?;
    let database = read_session(sessions)?;
    let mut statement =
        database.prepare("SELECT DISTINCT execution_root FROM task_runs WHERE session_id=?1")?;
    for root in statement.query_map([request.session_id], |row| row.get::<_, String>(0))? {
        roots.push(saved_root(&root?)?);
    }
    drop(statement);
    drop(database);
    for journal in &relevant {
        if !matches!(journal.state.as_str(), "compensated" | "conflict") {
            roots.extend(
                journal
                    .plan
                    .items
                    .iter()
                    .map(|item| item.execution_root.clone()),
            );
        }
    }
    let leases = store.exclusive_leases(&roots)?;
    // First finish a provable previous session COMMIT, without replaying it.
    for journal in &relevant {
        let Some(event) = sessions.read_disk_recovery_event(request.session_id, &journal.id)?
        else {
            continue;
        };
        verify_event(&owner, &target, journal, &event)?;
        if current.source.revision < event.result_revision {
            return Err("Recovery session revision precedes its committed event.".into());
        }
        if current.source.revision == event.result_revision {
            if request.expected_revision.is_some_and(|expected| {
                expected != current.source.revision && expected != event.source.revision
            }) {
                return Err("Recovery source revision is stale.".into());
            }
            let prepared = event_preparation(&event);
            // This checks idle and the full same-revision result fingerprint.
            sessions.commit_disk_recovery(&prepared, &journal.id)?;
            progress.stage = "finalize";
            progress.journal = Some(journal.id.clone());
            let finalized =
                store.commit_journal(&owner, &journal.id, &event.id, &event.digest, &leases)?;
            if finalized.state != "committed" {
                return Ok(journal_failure(
                    &store,
                    &owner,
                    &finalized,
                    "The session committed, but its tracked files need reconciliation.",
                ));
            }
            let observation = store.observe_journal(&owner, &journal.id)?;
            if observation
                .items
                .iter()
                .any(|position| !matches!(position.as_str(), "target" | "source_and_target"))
            {
                return Ok(failure(
                    "conflict",
                    "Tracked files changed after the completed recovery.",
                ));
            }
            progress.stage = "preflight";
            progress.journal = None;
            let fresh = store.plan_rollback(
                &owner,
                &checkpoint.id,
                current.source.revision,
                &current.source.sha256,
                &leases,
            )?;
            if fresh.boundary == journal.plan.boundary {
                return completed(sessions, &owner, &finalized, &event, true);
            }
        }
        if request
            .expected_revision
            .is_some_and(|expected| expected != current.source.revision)
        {
            return Err("New work exists after the previous recovery result.".into());
        }
        // Recheck session idle/source before any ledger finalization, then keep processing new work.
        sessions.prepare_disk_recovery(&target, &current.source)?;
        if journal.state != "committed" {
            progress.stage = "finalize";
            progress.journal = Some(journal.id.clone());
            let finalized =
                store.commit_journal(&owner, &journal.id, &event.id, &event.digest, &leases)?;
            if finalized.state != "committed" {
                return Ok(journal_failure(
                    &store,
                    &owner,
                    &finalized,
                    "The previous recovery's files could not be reconciled.",
                ));
            }
            progress.stage = "preflight";
            progress.journal = None;
        }
    }
    if request
        .expected_revision
        .is_some_and(|expected| expected != current.source.revision)
    {
        return Err("Recovery source revision is stale.".into());
    }
    let prepared = sessions.prepare_disk_recovery(&target, &current.source)?;
    if request.cancel.is_cancelled() {
        return Ok(failure(
            "cancelled",
            "Checkpoint recovery was cancelled before file restoration.",
        ));
    }
    for operation in store.operations(&owner)?.into_iter().filter(|operation| {
        operation.sequence > checkpoint.boundary
            && matches!(operation.state.as_str(), "prepared" | "unknown")
    }) {
        let lease = leases
            .iter()
            .find(|lease| lease.root() == operation.execution_root)
            .ok_or("Recovery operation lacks its original exclusive root lease.")?;
        if store
            .reconcile_operation(lease, &owner, &operation.id)?
            .state
            == "unknown"
        {
            return Ok(failure(
                "recovery_required",
                "A tracked write has an unrecognized file state; no file was changed.",
            ));
        }
    }
    let refreshed = store.journals(&owner)?;
    let unfinished = refreshed.iter().find(|journal| {
        journal.plan.checkpoint_id == checkpoint.id
            && !matches!(
                journal.state.as_str(),
                "committed" | "compensated" | "conflict"
            )
    });
    let journal = if let Some(journal) = unfinished {
        if journal.plan.source_revision != current.source.revision
            || journal.plan.source_digest != current.source.sha256
        {
            return Err("An unfinished recovery belongs to a different session source.".into());
        }
        journal.clone()
    } else {
        let plan = store.plan_rollback(
            &owner,
            &checkpoint.id,
            current.source.revision,
            &current.source.sha256,
            &leases,
        )?;
        store.prepare_rollback(plan, &leases)?
    };
    progress.stage = "files";
    progress.journal = Some(journal.id.clone());
    let journal = if journal.state == "compensating" {
        store.compensate_files(&owner, &journal.id, &leases)?
    } else {
        store.apply_files(&owner, &journal.id, &leases)?
    };
    if journal.state != "files_applied" {
        return Ok(journal_failure(
            &store,
            &owner,
            &journal,
            "Tracked files were not completely restored.",
        ));
    }
    if store
        .observe_journal(&owner, &journal.id)?
        .items
        .iter()
        .any(|position| !matches!(position.as_str(), "target" | "source_and_target"))
    {
        return Ok(journal_failure(
            &store,
            &owner,
            &journal,
            "Tracked files changed before the session transaction; the session was not restored.",
        ));
    }
    if request.cancel.is_cancelled() {
        let compensated = store.compensate_files(&owner, &journal.id, &leases)?;
        return Ok(journal_failure(
            &store,
            &owner,
            &compensated,
            "Checkpoint recovery was cancelled; file compensation was attempted.",
        ));
    }
    progress.stage = "session";
    let event = match sessions.commit_disk_recovery(&prepared, &journal.id) {
        Ok(event) => event,
        Err(_) => match sessions.read_disk_recovery_event(request.session_id, &journal.id)? {
            Some(event) => {
                verify_event(&owner, &target, &journal, &event)?;
                event
            }
            None => {
                let compensated = store.compensate_files(&owner, &journal.id, &leases)?;
                return Ok(journal_failure(
                    &store,
                    &owner,
                    &compensated,
                    "The session transaction failed; file compensation was attempted.",
                ));
            }
        },
    };
    if sessions.read_disk_recovery_event(request.session_id, &journal.id)? != Some(event.clone()) {
        return Err("The unique recovery session event could not be read back.".into());
    }
    verify_event(&owner, &target, &journal, &event)?;
    progress.stage = "finalize";
    let finalized = store.commit_journal(&owner, &journal.id, &event.id, &event.digest, &leases)?;
    if finalized.state != "committed" {
        return Ok(journal_failure(
            &store,
            &owner,
            &finalized,
            "The session committed, but its tracked files need reconciliation.",
        ));
    }
    completed(sessions, &owner, &finalized, &event, false)
}

fn verify_event(
    owner: &RecoveryOwner,
    target: &ContextCheckpoint,
    journal: &RollbackJournal,
    event: &DiskRecoveryEvent,
) -> Result<()> {
    if event.database != owner.database
        || event.session_id != owner.session_id
        || event.journal_id != journal.id
        || event.source.revision != journal.plan.source_revision
        || event.source.sha256 != journal.plan.source_digest
        || event.checkpoint != *target
    {
        return Err(
            "Recovery session event differs from its journal source, owner or checkpoint.".into(),
        );
    }
    Ok(())
}

fn event_preparation(event: &DiskRecoveryEvent) -> PreparedDiskRecovery {
    PreparedDiskRecovery {
        database: event.database.clone(),
        source: event.source.clone(),
        checkpoint: event.checkpoint.clone(),
        archive: event.archive.clone(),
    }
}

fn completed(
    sessions: &SessionStore,
    owner: &RecoveryOwner,
    journal: &RollbackJournal,
    event: &DiskRecoveryEvent,
    repeated: bool,
) -> Result<Value> {
    let messages = sessions.history(&owner.session_id)?;
    Ok(
        json!({"success":true,"status":"completed","message":if repeated {"Checkpoint recovery was already completed and verified."} else {"Session context and tracked files were restored."},
        "restored_files":journal.plan.items.iter().map(|item| &item.relative_path).collect::<Vec<_>>(),"restored_messages":messages,
        "restored_message_count":messages.len(),"errors":[],"journal_id":journal.id,"revision":event.result_revision}),
    )
}

fn journal_failure(
    store: &RecoveryStore,
    owner: &RecoveryOwner,
    journal: &RollbackJournal,
    message: &str,
) -> Value {
    let (restored_files, pending_paths) = if journal.state != "compensated" {
        store
            .observe_journal(owner, &journal.id)
            .map(|observation| {
                let restored = journal
                    .plan
                    .items
                    .iter()
                    .zip(observation.items.iter())
                    .filter(|(_, position)| {
                        matches!(position.as_str(), "target" | "source_and_target")
                    })
                    .map(|(item, _)| item.relative_path.to_string_lossy().into_owned())
                    .collect::<Vec<_>>();
                let pending = journal
                    .plan
                    .items
                    .iter()
                    .zip(observation.items.iter())
                    .filter(|(_, position)| {
                        !matches!(position.as_str(), "target" | "source_and_target")
                    })
                    .map(|(item, _)| item.relative_path.to_string_lossy().into_owned())
                    .collect::<Vec<_>>();
                (restored, pending)
            })
            .unwrap_or_default()
    } else {
        (Vec::new(), Vec::new())
    };
    let status = journal_failure_status(
        journal.state.as_str(),
        !restored_files.is_empty(),
        !pending_paths.is_empty(),
    );
    let mut result = failure(status, message);
    if journal.state != "compensated" {
        result["restored_files"] = json!(restored_files);
        result["pending_paths"] = json!(pending_paths);
    }
    result["journal_id"] = json!(journal.id);
    result
}

fn journal_failure_status(state: &str, has_restored: bool, has_pending: bool) -> &'static str {
    match state {
        "conflict" => "conflict",
        "compensated" => "compensated",
        _ if has_restored && has_pending => "partial",
        _ => "recovery_required",
    }
}

fn failure(status: &str, message: &str) -> Value {
    json!({"success":false,"status":status,"message":message,"restored_files":[],"restored_messages":[],"errors":[message]})
}

#[cfg(test)]
#[path = "recovery/tests.rs"]
mod tests;
