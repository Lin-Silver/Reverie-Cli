use crate::{
    Kernel, Result,
    host::recovery,
    recovery::{RecoveryOwner, RecoveryStore},
    session::SessionStore,
};
use serde_json::{Value, json};
use std::path::Path;

impl Kernel {
    pub(super) fn queue_recovery_run(&mut self, payload: &Value) -> Result<(&'static str, Value)> {
        let configuration = crate::models::without_secrets(
            payload
                .get("configuration")
                .ok_or("Task configuration is required.")?,
        );
        crate::models::resolve(&self.scoped_effective()?, &configuration)?;
        let session = crate::string(payload, "sessionId")?.to_owned();
        let run = crate::string(payload, "runId")?.to_owned();
        let revision = payload["configurationRevision"]
            .as_i64()
            .ok_or("Configuration revision is required.")?;
        let execution = payload["executionRoot"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| self.project_root.to_string_lossy().into_owned());
        let root = std::path::Path::new(&execution);
        if !root.is_absolute() {
            return Err("Queued recovery requires an absolute original execution root.".into());
        }
        let request = crate::models::without_secrets(payload.get("request").unwrap_or(&json!({})));
        if !request.is_object()
            || [
                recovery::DEFERRED_KEY,
                recovery::CHECKPOINT_KEY,
                "_native_started",
                crate::session::NATIVE_STARTED_ROOT,
                "_native_recovery_invalidated",
            ]
            .iter()
            .any(|key| request.get(*key).is_some())
        {
            return Err("Queued requests cannot supply native recovery or start fields.".into());
        }
        let deferred = match payload.get("deferRecoveryBinding") {
            None => false,
            Some(value) => value
                .as_bool()
                .ok_or("deferRecoveryBinding must be a boolean.")?,
        };
        if deferred {
            let execution = root.canonicalize()?;
            if execution != self.project_root.canonicalize()? {
                return Err(
                    "An unprepared deferred queue belongs to its original project root.".into(),
                );
            }
            let revision = self.session_store()?.register_deferred_run(
                &session,
                &run,
                &configuration,
                revision,
                execution
                    .to_str()
                    .ok_or("Execution root is not valid UTF-8.")?,
                &request,
            )?;
            return Ok(("conversation.run", json!({"revision":revision})));
        }
        let app = self.app_root.clone();
        let recovery = recovery::RecoveryRun::prepare_host(
            &app,
            self.session_store()?,
            &session,
            &run,
            root,
            &request,
        )?;
        let saved = recovery.request_with_checkpoint(&request)?;
        let revision = self.session_store()?.register_run(
            &session,
            &run,
            &configuration,
            revision,
            &execution,
            &saved,
        )?;
        if recovery.bind(self.session_store()?).is_err() {
            let terminal = self.session_store()?.finish_run(
                &session,
                &run,
                "failed",
                &json!({"error":"Recovery checkpoint binding failed after queue registration."}),
            );
            return Err(if terminal.is_ok(){"Recovery checkpoint binding failed after queue registration; task marked failed."}else{"Recovery checkpoint binding failed after queue registration; inspect the saved task before retrying."}.into());
        }
        self.queued_recovery
            .entry((recovery.owner.database.clone(), run))
            .or_insert(recovery);
        Ok(("conversation.run", json!({"revision":revision})))
    }

    pub(super) fn update_recovery_run(&mut self, payload: &Value) -> Result<(&'static str, Value)> {
        let session = crate::string(payload, "sessionId")?.to_owned();
        let run = crate::string(payload, "runId")?.to_owned();
        let state = crate::string(payload, "state")?;
        let revision = payload["revision"]
            .as_i64()
            .ok_or("Task revision is required.")?;
        if state == "queued"
            && payload.get("executionRoot").is_some()
            && self
                .session_store()?
                .deferred_recovery(&session, &run)?
                .is_some()
        {
            if payload.get("result").is_some() {
                return Err("Final-root preparation cannot replace a queued result.".into());
            }
            let root = Path::new(crate::string(payload, "executionRoot")?);
            if !root.is_absolute() {
                return Err("Queued recovery requires an absolute final execution root.".into());
            }
            let app = self.app_root.clone();
            let (recovery, revision) = recovery::RecoveryRun::prepare_queued(
                &app,
                self.session_store()?,
                &session,
                &run,
                root,
                revision,
            )?;
            self.queued_recovery
                .entry((recovery.owner.database.clone(), run))
                .or_insert(recovery);
            return Ok(("conversation.run", json!({"revision":revision})));
        }
        let result = payload.get("result").map(crate::models::without_secrets);
        let revision = self.session_store()?.update_run(
            &session,
            &run,
            state,
            revision,
            payload["executionRoot"].as_str(),
            result.as_ref(),
        )?;
        if matches!(state, "completed" | "cancelled" | "failed" | "interrupted") {
            let database = self.session_store()?.database_path.canonicalize()?;
            self.queued_recovery.remove(&(database, run));
        }
        Ok(("conversation.run", json!({"revision":revision})))
    }

    pub(super) fn handle_recovery_read(
        &mut self,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        let selected = payload["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .or_else(|| self.view_session.clone());
        let selected = match selected {
            Some(id) => Some(id),
            None => self.session_store()?.selected()?,
        };
        let app = self.app_root.clone();
        let sessions = self.session_store()?;
        if let Some(id) = &selected {
            sessions.page(id, None, 1)?;
        }
        let mut snapshot = observe(&app, sessions, selected.as_deref());
        // Legacy records are diagnostic only. Keep the scan off startup and
        // prompt paths, and never include them in native recovery eligibility.
        if let Some(id) = &selected
            && let Some(legacy) =
                crate::recovery::legacy::inspect(&app, &sessions.database_path, id)
        {
            snapshot["legacy"] = legacy;
        }
        Ok(("recovery", json!({"recovery":snapshot})))
    }
}

pub(crate) fn observe(app: &Path, sessions: &SessionStore, selected: Option<&str>) -> Value {
    let directory = app.join(".reverie/recovery");
    let empty = |code: &str| {
        json!({"available":false,"summary":{"available":false,"total_operations":0,"checkpoint_count":0,
            "can_undo":false,"can_redo":false,"tracked_tools":["create_file","str_replace_editor"]},
            "checkpoints":[],"operations":[],"journals":[],"diagnostic":{"code":code}})
    };
    match directory.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            empty("missing_native_ledger")
        }
        Err(_) => empty("native_ledger_unavailable"),
        Ok(_) => match RecoveryStore::open_read_only(app) {
            Err(_) => empty("invalid_native_ledger"),
            Ok(store) => {
                if let Some(id) = selected {
                    let observed = (|| -> Result<Value> {
                        let owner = RecoveryOwner::new(&sessions.database_path, id)?;
                        recovery::snapshot(&store, sessions, &owner)
                    })();
                    observed.unwrap_or_else(|_| empty("invalid_native_ledger"))
                } else {
                    empty("no_selected_conversation")
                }
            }
        },
    }
}
