use super::*;
use context::ContextCheckpoint;
use serde::{Deserialize, Serialize};

pub(crate) const FIELD: &str = "_native_recovery_deferred";
pub(crate) const STARTED_ROOT: &str = "_native_started_root_identity";
const EVENT: &str = "native-queued-recovery:";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QueuedRecovery {
    schema_version: u32,
    database: PathBuf,
    pub context: ContextCheckpoint,
    pub root_identity: Option<String>,
    pub ready: bool,
}

fn row(db: &Connection, id: &str, run: &str) -> Result<Value> {
    Ok(db.query_row(
        "SELECT t.* FROM task_runs t JOIN conversations c ON c.id=t.session_id WHERE t.id=? AND t.session_id=? AND c.deleted=0",
        params![run,id], runs::task,
    ).optional()?.ok_or("Task or conversation not found.")?)
}

fn binding(row: &Value) -> Result<String> {
    // Public append events hash an array of messages. This native object also binds the
    // complete request and saved configuration; claiming an event name is insufficient.
    Ok(digest(&serde_json::to_string(&json!({
        "session":row["session_id"],"run":row["id"],
        "configuration_revision":row["configuration_revision"],
        "configuration":row["configuration"],"execution_root":row["execution_root"],
        "request":row["request"],
    }))?))
}

pub(super) fn verify(
    db: &Connection,
    database: &Path,
    row: &Value,
) -> Result<Option<QueuedRecovery>> {
    let Some(encoded) = row["request"].get(FIELD) else {
        return Ok(None);
    };
    let queued: QueuedRecovery = serde_json::from_value(encoded.clone())?;
    let event: Option<(String, String)> = db
        .query_row(
            "SELECT session_id,digest FROM conversation_events WHERE id=?",
            [format!(
                "{EVENT}{}",
                row["id"].as_str().ok_or("Task identity is missing.")?
            )],
            |record| Ok((record.get(0)?, record.get(1)?)),
        )
        .optional()?;
    if queued.schema_version != 1
        || queued.database != database.canonicalize()?
        || row["session_id"] != queued.context.source.session_id
        || event != Some((queued.context.source.session_id.clone(), binding(row)?))
    {
        return Err("The queued recovery request has no matching native source event.".into());
    }
    Ok(Some(queued))
}

pub(super) fn save_proof(db: &Connection, id: &str, run: &str) -> Result<()> {
    let row = row(db, id, run)?;
    if db.execute(
        "INSERT INTO conversation_events VALUES (?,?,?) ON CONFLICT(id) DO UPDATE SET digest=excluded.digest WHERE session_id=excluded.session_id",
        params![format!("{EVENT}{run}"), id, binding(&row)?],
    )? != 1 {
        return Err("The native queued recovery event belongs to another conversation.".into());
    }
    Ok(())
}

fn original_source(db: &Connection, row: &Value, queued: &QueuedRecovery) -> Result<()> {
    if row["request"].get("_native_recovery_invalidated").is_some()
        || context::load_snapshot(db, &queued.context.source.session_id)?.source
            != queued.context.source
    {
        return Err(
            "The original queued context changed or was invalidated; no task was started.".into(),
        );
    }
    Ok(())
}

fn preparing(
    db: &Connection,
    database: &Path,
    id: &str,
    run: &str,
    revision: i64,
) -> Result<(Value, QueuedRecovery)> {
    let row = row(db, id, run)?;
    let queued = verify(db, database, &row)?.ok_or("Task is not a native deferred queue.")?;
    if row["state"] != "queued"
        || row["revision"] != revision
        || row["request"]["_native_started"] == true
    {
        return Err(
            "Queued recovery state or revision conflict; read the actual task before retrying."
                .into(),
        );
    }
    original_source(db, &row, &queued)?;
    Ok((row, queued))
}

fn persist(db: &Connection, row: &Value, queued: &QueuedRecovery) -> Result<i64> {
    let mut request = row["request"].clone();
    request[FIELD] = serde_json::to_value(queued)?;
    db.execute(
        "UPDATE task_runs SET request=?,execution_root=?,revision=revision+1,updated_at=? WHERE id=? AND session_id=?",
        params![serde_json::to_string(&request)?, row["execution_root"].as_str().ok_or("Execution root is missing.")?,
            now(), row["id"].as_str(), row["session_id"].as_str()],
    )?;
    save_proof(
        db,
        row["session_id"].as_str().unwrap(),
        row["id"].as_str().unwrap(),
    )?;
    Ok(row["revision"]
        .as_i64()
        .ok_or("Task revision is missing.")?
        + 1)
}

pub(super) fn validate_start(
    db: &Connection,
    database: &Path,
    row: &Value,
    request: &Value,
) -> Result<bool> {
    let Some(queued) = verify(db, database, row)? else {
        if request.get(FIELD).is_some() {
            return Err("Caller metadata cannot establish deferred recovery authority.".into());
        }
        return Ok(false);
    };
    original_source(db, row, &queued)?;
    if !queued.ready
        || queued.root_identity.is_none()
        || row["request"]["_native_recovery_checkpoint"]
            .as_str()
            .is_none()
        || request[FIELD] != row["request"][FIELD]
        || request["_native_recovery_checkpoint"] != row["request"]["_native_recovery_checkpoint"]
        || Path::new(
            request["executionRoot"]
                .as_str()
                .ok_or("Final execution root is required.")?,
        )
        .canonicalize()?
            != Path::new(
                row["execution_root"]
                    .as_str()
                    .ok_or("Execution root is missing.")?,
            )
            .canonicalize()?
    {
        return Err("Deferred recovery must be ready at its exact original execution root before Host start.".into());
    }
    Ok(true)
}

impl SessionStore {
    pub(crate) fn started_root_proof(&self, id: &str, run: &str) -> Result<Option<Value>> {
        let Some(row) = self.db.query_row(
            "SELECT t.* FROM task_runs t JOIN conversations c ON c.id=t.session_id WHERE t.id=? AND t.session_id=? AND c.deleted=0",
            params![run,id], runs::task,
        ).optional()? else {
            return Ok(None);
        };
        let request = &row["request"];
        if request["_native_started"] != true
            || request.get("_native_recovery_invalidated").is_some()
            || request.get(FIELD).is_some()
            || request[STARTED_ROOT].as_str().is_none_or(str::is_empty)
        {
            return Ok(None);
        }
        let event: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT session_id,digest FROM conversation_events WHERE id=?",
                [format!("{EVENT}{run}")],
                |record| Ok((record.get(0)?, record.get(1)?)),
            )
            .optional()?;
        if event != Some((id.to_owned(), binding(&row)?)) {
            return Err("The started root has no matching native source event.".into());
        }
        Ok(Some(row))
    }

    pub(crate) fn register_deferred_run(
        &mut self,
        id: &str,
        run: &str,
        configuration: &Value,
        configuration_revision: i64,
        execution_root: &str,
        request: &Value,
    ) -> Result<i64> {
        validate_id(id)?;
        validate_id(run)?;
        self.check_saved_prompt(id, run, request)?;
        let source = self.context_snapshot(id)?;
        let queued = QueuedRecovery {
            schema_version: 1,
            database: self.database_path.canonicalize()?,
            context: self.checkpoint_context(&source)?,
            root_identity: None,
            ready: false,
        };
        let mut request = request.clone();
        request[FIELD] = serde_json::to_value(&queued)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if context::load_snapshot(&tx, id)?.source != source.source {
            return Err("Conversation changed before deferred queue registration.".into());
        }
        if let Some(existing) = tx
            .query_row("SELECT * FROM task_runs WHERE id=?", [run], runs::task)
            .optional()?
        {
            verify(&tx, &self.database_path, &existing)?
                .ok_or("The existing task is not a deferred native queue.")?;
            if existing["session_id"] != id
                || existing["configuration"] != *configuration
                || existing["request"] != request
                || existing["execution_root"] != execution_root
            {
                return Err(
                    "Task identity was reused with different content or preparation.".into(),
                );
            }
            return Ok(existing["revision"]
                .as_i64()
                .ok_or("Task revision is missing.")?);
        }
        saved_aio_prompt(&tx, &self.scope, id, run, &request)?;
        let saved =
            runs::saved_configuration_revision(&tx, id, configuration, configuration_revision)?;
        let time = now();
        tx.execute(
            "INSERT INTO task_runs VALUES (?,?,?,?,?,'queued',1,'{}',?,?,?)",
            params![
                run,
                id,
                saved,
                serde_json::to_string(configuration)?,
                execution_root,
                time,
                time,
                serde_json::to_string(&request)?
            ],
        )?;
        save_proof(&tx, id, run)?;
        tx.commit()?;
        Ok(1)
    }

    pub(crate) fn deferred_recovery(
        &self,
        id: &str,
        run: &str,
    ) -> Result<Option<(Value, QueuedRecovery)>> {
        let row = self.db.query_row(
            "SELECT t.* FROM task_runs t JOIN conversations c ON c.id=t.session_id WHERE t.id=? AND t.session_id=? AND c.deleted=0",
            params![run,id], runs::task,
        ).optional()?;
        row.map(|row| {
            verify(&self.db, &self.database_path, &row)
                .map(|queued| queued.map(|queued| (row, queued)))
        })
        .transpose()
        .map(Option::flatten)
    }

    pub(crate) fn prepare_queued_root(
        &mut self,
        id: &str,
        run: &str,
        revision: i64,
        lease: &crate::recovery::RootLease,
    ) -> Result<i64> {
        let identity = lease.identity()?.to_owned();
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (mut row, mut queued) = preparing(&tx, &self.database_path, id, run, revision)?;
        if let Some(original) = &queued.root_identity {
            if original != &identity
                || Path::new(
                    row["execution_root"]
                        .as_str()
                        .ok_or("Execution root is missing.")?,
                )
                .canonicalize()?
                    != lease.root()
            {
                return Err(
                    "A deferred recovery intent cannot change its original directory identity."
                        .into(),
                );
            }
            return Ok(revision);
        }
        row["execution_root"] = json!(lease.root());
        queued.root_identity = Some(identity);
        let revision = persist(&tx, &row, &queued)?;
        tx.commit()?;
        Ok(revision)
    }

    pub(crate) fn reference_queued_checkpoint(
        &mut self,
        id: &str,
        run: &str,
        revision: i64,
        checkpoint: &str,
        ready: bool,
    ) -> Result<i64> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (mut row, mut queued) = preparing(&tx, &self.database_path, id, run, revision)?;
        if queued.root_identity.is_none()
            || row["request"]
                .get("_native_recovery_checkpoint")
                .is_some_and(|value| value.as_str() != Some(checkpoint))
            || (queued.ready && !ready)
        {
            return Err(
                "Queued recovery checkpoint does not match its fixed preparation intent.".into(),
            );
        }
        if row["request"]["_native_recovery_checkpoint"] == checkpoint && queued.ready == ready {
            return Ok(revision);
        }
        row["request"]["_native_recovery_checkpoint"] = json!(checkpoint);
        queued.ready = ready;
        let revision = persist(&tx, &row, &queued)?;
        tx.commit()?;
        Ok(revision)
    }
}
