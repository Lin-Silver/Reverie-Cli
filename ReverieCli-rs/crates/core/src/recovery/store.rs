use super::*;

#[derive(Clone, Debug)]
pub struct RecoveryStore {
    pub(super) directory: PathBuf,
    pub(super) database: PathBuf,
    pub(super) writable: bool,
    directory_identity: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub owner: RecoveryOwner,
    pub run_id: String,
    pub context: serde_json::Value,
    pub context_digest: String,
    pub description: String,
    pub message_count: usize,
    pub created_at: String,
    pub boundary: i64,
    pub state: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileOperation {
    pub sequence: i64,
    pub id: String,
    pub identity: OperationIdentity,
    pub execution_root: PathBuf,
    pub root_identity: String,
    pub relative_path: PathBuf,
    pub parent_identity: String,
    pub before: FileSnapshot,
    pub intended_after: FileSnapshot,
    pub after: Option<FileSnapshot>,
    pub state: String,
    pub error: Option<String>,
    pub created_at: String,
}

pub enum MutationPreparation {
    Prepared(Box<MutationGuard>),
    Existing(Box<FileOperation>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OperationObservation {
    pub operation: FileOperation,
    pub position: String,
}

pub struct MutationGuard {
    pub(super) store: RecoveryStore,
    pub(super) lease: RootLease,
    pub(super) operation: FileOperation,
    pub(super) _lock: fs::File,
}

impl RecoveryStore {
    pub fn open(app: &Path) -> Result<Self> {
        fs::create_dir_all(app)?;
        let mut directory = app.canonicalize()?;
        for component in [".reverie", "recovery"] {
            directory.push(component);
            if directory.try_exists()? {
                if fs::symlink_metadata(&directory)?.file_type().is_symlink()
                    || directory.canonicalize()? != directory
                    || !directory.is_dir()
                {
                    return Err("Recovery ledger directory is not a private real directory.".into());
                }
            } else {
                fs::create_dir(&directory)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
                }
            }
        }
        let database = directory.join("recovery.sqlite3");
        if database.exists()
            && (fs::symlink_metadata(&database)?.file_type().is_symlink()
                || database.canonicalize()? != database)
        {
            return Err("Recovery ledger database cannot be a link.".into());
        }
        let directory_identity = files::file_identity(&directory)?;
        let store = Self {
            directory,
            database,
            writable: true,
            directory_identity,
        };
        let db = store.connect()?;
        db.execute_batch("BEGIN IMMEDIATE")?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version == 0 {
            db.execute_batch("
                CREATE TABLE checkpoints(id TEXT PRIMARY KEY,owner TEXT NOT NULL,run_id TEXT NOT NULL,state TEXT NOT NULL,record TEXT NOT NULL,sha256 TEXT NOT NULL,UNIQUE(owner,run_id));
                CREATE TABLE file_operations(sequence INTEGER PRIMARY KEY AUTOINCREMENT,id TEXT NOT NULL UNIQUE,owner TEXT NOT NULL,run_id TEXT NOT NULL,call_id TEXT NOT NULL,root TEXT NOT NULL,path TEXT NOT NULL,state TEXT NOT NULL,record TEXT NOT NULL,sha256 TEXT NOT NULL,UNIQUE(owner,run_id,call_id));
                CREATE INDEX file_operations_path ON file_operations(root,path,sequence);
                CREATE TABLE rollback_journals(id TEXT PRIMARY KEY,owner TEXT NOT NULL,checkpoint_id TEXT NOT NULL,state TEXT NOT NULL,record TEXT NOT NULL,sha256 TEXT NOT NULL);
                PRAGMA user_version=1;")?;
        } else if version != 1 {
            return Err(
                "Unsupported private recovery ledger version; original database preserved.".into(),
            );
        }
        db.execute_batch("COMMIT")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&store.database, fs::Permissions::from_mode(0o600))?;
        }
        fs::create_dir_all(store.directory.join("locks"))?;
        Ok(store)
    }

    pub fn open_read_only(app: &Path) -> Result<Self> {
        let expected = app.canonicalize()?.join(".reverie/recovery");
        let directory = files::checked_root(&expected)?;
        if directory != expected {
            return Err("Recovery ledger directory cannot contain links or reparse points.".into());
        }
        let database = directory.join("recovery.sqlite3");
        if fs::symlink_metadata(&database)?.file_type().is_symlink() {
            return Err("Recovery ledger database cannot be a link.".into());
        }
        let directory_identity = files::file_identity(&directory)?;
        let store = Self {
            directory,
            database,
            writable: false,
            directory_identity,
        };
        let db = store.connect()?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != 1 {
            return Err("Unsupported private recovery ledger version.".into());
        }
        Ok(store)
    }

    pub(super) fn connect(&self) -> Result<Connection> {
        if files::checked_root(&self.directory)? != self.directory
            || files::file_identity(&self.directory)? != self.directory_identity
            || (self.database.exists() && files::link(&fs::symlink_metadata(&self.database)?))
        {
            return Err("Recovery ledger directory or database identity changed.".into());
        }
        let flags = if self.writable {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let db = Connection::open_with_flags(&self.database, flags)?;
        db.busy_timeout(Duration::from_secs(10))?;
        if self.writable {
            db.pragma_update(None, "synchronous", "FULL")?;
        }
        Ok(db)
    }

    pub(super) fn writer(&self) -> Result<()> {
        if !self.writable {
            return Err("Read-only recovery observation cannot mutate files or the ledger.".into());
        }
        Ok(())
    }

    fn lease(&self, root: &Path, exclusive: bool) -> Result<RootLease> {
        self.writer()?;
        if fs::symlink_metadata(root)?.file_type().is_symlink() {
            return Err("Recovery execution root cannot be a link.".into());
        }
        let root = files::checked_root(root)?;
        let identity = files::file_identity(&root)?;
        let lock = self.lock(&root, "lease", exclusive)?;
        let lease = RootLease {
            root,
            identity,
            ledger: self.database.clone(),
            exclusive,
            _lock: Some(Arc::new(lock)),
        };
        lease.validate()?;
        Ok(lease)
    }

    pub fn shared_lease(&self, root: &Path) -> Result<RootLease> {
        self.lease(root, false)
    }

    pub fn exclusive_leases(&self, roots: &[PathBuf]) -> Result<Vec<RootLease>> {
        let mut roots = roots
            .iter()
            .map(|root| files::checked_root(root))
            .collect::<Result<Vec<_>>>()?;
        roots.sort();
        roots.dedup();
        roots.iter().map(|root| self.lease(root, true)).collect()
    }

    pub(super) fn lock(&self, root: &Path, kind: &str, exclusive: bool) -> Result<fs::File> {
        self.writer()?;
        let path = self.directory.join("locks").join(format!(
            "{}-{kind}.lock",
            digest(path_key(root)?.as_bytes())
        ));
        if self.directory.join("locks").canonicalize()? != self.directory.join("locks")
            || (path.exists() && files::link(&fs::symlink_metadata(&path)?))
        {
            return Err("Recovery lock path contains a link or reparse point.".into());
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        let result = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };
        match result {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => {
                Err(format!("Recovery execution root is busy ({kind}).").into())
            }
            Err(fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub fn operations(&self, owner: &RecoveryOwner) -> Result<Vec<FileOperation>> {
        owner.validate()?;
        let db = self.connect()?;
        let mut statement = db.prepare("SELECT record,sha256,sequence,state FROM file_operations WHERE owner=?1 ORDER BY sequence")?;
        let mut records = Vec::new();
        for record in statement.query_map([&owner.key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })? {
            let (record, sha256, sequence, state) = record?;
            let operation: FileOperation = decode(&record, &sha256)?;
            operation.validate()?;
            if operation.identity.owner != *owner
                || operation.sequence != sequence
                || operation.state != state
            {
                return Err("Recovery operation identity is corrupt.".into());
            }
            records.push(operation);
        }
        Ok(records)
    }

    pub(crate) fn visit_applied_file_changes(
        &self,
        owner: &RecoveryOwner,
        mut visit: impl FnMut(&FileOperation, &FileOperation),
    ) -> Result<bool> {
        const CANDIDATE_LIMIT: i64 = 100;
        owner.validate()?;
        let db = self.connect()?;
        // Look ahead by one owner-scoped root/path pair in the same statement.
        // This bounds snapshot decoding, not the existing grouping over ledger history.
        let mut statement = db.prepare(
            "WITH paths AS MATERIALIZED (
                SELECT min(sequence) AS first, max(sequence) AS last
                FROM file_operations WHERE owner=?1 AND state='applied'
                GROUP BY root,path ORDER BY last DESC LIMIT (?2 + 1)
             )
             SELECT a.record,a.sha256,b.record,b.sha256,visible.first,visible.last,
                    EXISTS(SELECT 1 FROM paths LIMIT 1 OFFSET ?2)
             FROM (SELECT first,last FROM paths ORDER BY last DESC LIMIT ?2) visible
             JOIN file_operations a ON a.sequence=visible.first
             JOIN file_operations b ON b.sequence=visible.last
             ORDER BY visible.last DESC",
        )?;
        let mut rows = statement.query(params![&owner.key, CANDIDATE_LIMIT])?;
        let mut partial = false;
        while let Some(row) = rows.next()? {
            partial = row.get(6)?;
            let first: FileOperation =
                decode(&row.get::<_, String>(0)?, &row.get::<_, String>(1)?)?;
            let last: FileOperation = decode(&row.get::<_, String>(2)?, &row.get::<_, String>(3)?)?;
            first.validate()?;
            last.validate()?;
            if first.identity.owner != *owner
                || last.identity.owner != *owner
                || first.state != "applied"
                || last.state != "applied"
                || first.sequence != row.get::<_, i64>(4)?
                || last.sequence != row.get::<_, i64>(5)?
                || first.execution_root != last.execution_root
                || first.relative_path != last.relative_path
            {
                return Err("Recovery operation identity is corrupt.".into());
            }
            visit(&first, &last);
        }
        Ok(partial)
    }

    pub fn begin_mutation(
        &self,
        lease: &RootLease,
        identity: OperationIdentity,
        relative: &Path,
        before: FileSnapshot,
        intended_after: FileSnapshot,
    ) -> Result<MutationPreparation> {
        self.writer()?;
        self.check_lease(lease, false)?;
        identity.validate()?;
        before.validate()?;
        intended_after.validate()?;
        if intended_after.bytes.is_none() {
            return Err("Tracked platform file writes must have an intended after file.".into());
        }
        let _lock = self.lock(&lease.root, "mutation", true)?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let existing = tx.query_row("SELECT record,sha256 FROM file_operations WHERE owner=?1 AND run_id=?2 AND call_id=?3", params![identity.owner.key, identity.run_id, identity.call_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).optional()?;
        if let Some((record, checksum)) = existing {
            let operation: FileOperation = decode(&record, &checksum)?;
            operation.validate()?;
            if operation.identity != identity
                || operation.execution_root != lease.root
                || operation.root_identity != lease.identity
                || operation.relative_path != relative
            {
                return Err("Recovery call identity was already bound to different arguments or a different path.".into());
            }
            return Ok(MutationPreparation::Existing(Box::new(operation)));
        }
        self.ensure_clear(&tx, &lease.root)?;
        if capture(lease, relative)? != before {
            return Err("Recovery before snapshot no longer matches the file.".into());
        }
        let mut operation = FileOperation {
            sequence: 0,
            id: uuid::Uuid::new_v4().to_string(),
            identity,
            execution_root: lease.root.clone(),
            root_identity: lease.identity.clone(),
            relative_path: relative.into(),
            parent_identity: files::parent_identity(lease, relative)?,
            before,
            intended_after,
            after: None,
            state: "prepared".into(),
            error: None,
            created_at: timestamp(),
        };
        tx.execute("INSERT INTO file_operations(id,owner,run_id,call_id,root,path,state,record,sha256) VALUES(?1,?2,?3,?4,?5,?6,'prepared','','')", params![operation.id, operation.identity.owner.key, operation.identity.run_id, operation.identity.call_id, path_key(&lease.root)?, path_key(relative)?])?;
        operation.sequence = tx.last_insert_rowid();
        save_operation(&tx, &operation)?;
        tx.commit()?;
        Ok(MutationPreparation::Prepared(Box::new(MutationGuard {
            store: self.clone(),
            lease: lease.clone(),
            operation,
            _lock,
        })))
    }

    pub(super) fn check_lease(&self, lease: &RootLease, exclusive: bool) -> Result<()> {
        lease.validate()?;
        if lease.ledger != self.database || lease._lock.is_none() || (exclusive && !lease.exclusive)
        {
            return Err("Recovery operation requires the matching execution root lease.".into());
        }
        Ok(())
    }

    pub(super) fn ensure_clear(&self, db: &Connection, root: &Path) -> Result<()> {
        let pending: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM file_operations WHERE root=?1 AND state IN ('prepared','unknown'))", [path_key(root)?], |row| row.get(0))?;
        if pending {
            return Err("Recovery execution root has an unresolved tracked write; explicit reconciliation is required.".into());
        }
        let mut statement = db.prepare("SELECT record,sha256 FROM rollback_journals WHERE state NOT IN ('committed','compensated','conflict')")?;
        for row in statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (record, checksum) = row?;
            let journal: RollbackJournal = decode(&record, &checksum)?;
            if journal
                .plan
                .items
                .iter()
                .any(|item| item.execution_root == root)
            {
                return Err("Recovery execution root has an unfinished rollback; explicit recovery is required.".into());
            }
        }
        Ok(())
    }

    pub fn prepare_checkpoint(
        &self,
        owner: &RecoveryOwner,
        run_id: &str,
        context: serde_json::Value,
        description: &str,
        message_count: usize,
    ) -> Result<Checkpoint> {
        self.writer()?;
        owner.validate()?;
        if run_id.is_empty() {
            return Err("Recovery checkpoint requires a run ID.".into());
        }
        validate_context(&context)?;
        let context_digest = digest(&serde_json::to_vec(&context)?);
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if let Some(checkpoint) = read_checkpoint_run(&tx, owner, run_id)? {
            if checkpoint.context_digest != context_digest
                || checkpoint.message_count != message_count
            {
                return Err("Recovery run already owns a different checkpoint.".into());
            }
            return Ok(checkpoint);
        }
        let boundary = tx.query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM file_operations",
            [],
            |row| row.get(0),
        )?;
        let checkpoint = Checkpoint {
            id: uuid::Uuid::new_v4().to_string(),
            owner: owner.clone(),
            run_id: run_id.into(),
            context,
            context_digest,
            description: description.into(),
            message_count,
            created_at: timestamp(),
            boundary,
            state: "prepared".into(),
        };
        let (record, checksum) = encode(&checkpoint)?;
        tx.execute("INSERT INTO checkpoints(id,owner,run_id,state,record,sha256) VALUES(?1,?2,?3,'prepared',?4,?5)", params![checkpoint.id, owner.key, run_id, record, checksum])?;
        tx.commit()?;
        Ok(checkpoint)
    }

    /// Call only after the session transaction contains this exact checkpoint/run reference.
    pub fn bind_checkpoint(
        &self,
        owner: &RecoveryOwner,
        id: &str,
        run_id: &str,
    ) -> Result<Checkpoint> {
        self.writer()?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut checkpoint = read_checkpoint_run(&tx, owner, run_id)?
            .ok_or("Recovery checkpoint does not belong to this session run.")?;
        if checkpoint.id != id {
            return Err("Recovery checkpoint does not match the session run reference.".into());
        }
        checkpoint.state = "bound".into();
        let (record, checksum) = encode(&checkpoint)?;
        tx.execute(
            "UPDATE checkpoints SET state='bound',record=?1,sha256=?2 WHERE id=?3 AND owner=?4",
            params![record, checksum, id, owner.key],
        )?;
        tx.commit()?;
        Ok(checkpoint)
    }

    pub fn checkpoint_for_run(
        &self,
        owner: &RecoveryOwner,
        run_id: &str,
    ) -> Result<Option<Checkpoint>> {
        owner.validate()?;
        read_checkpoint_run(&self.connect()?, owner, run_id)
    }

    pub fn observe_operation(
        &self,
        owner: &RecoveryOwner,
        operation_id: &str,
    ) -> Result<OperationObservation> {
        let operation = self
            .operations(owner)?
            .into_iter()
            .find(|operation| operation.id == operation_id)
            .ok_or("Recovery operation does not belong to the selected owner.")?;
        let snapshot = files::observe(
            &operation.execution_root,
            &operation.root_identity,
            &operation.relative_path,
            &operation.parent_identity,
        );
        let expected = if matches!(operation.state.as_str(), "applied" | "reverted") {
            operation
                .after
                .as_ref()
                .unwrap_or(&operation.intended_after)
        } else {
            &operation.intended_after
        };
        let position = match snapshot {
            Ok(snapshot) if snapshot == operation.before && snapshot == *expected => {
                "before_and_after".into()
            }
            Ok(snapshot) if snapshot == operation.before => "before".into(),
            Ok(snapshot) if snapshot == *expected => "after".into(),
            Ok(_) => "conflict".into(),
            Err(error) => format!("conflict: {error}"),
        };
        Ok(OperationObservation {
            operation,
            position,
        })
    }

    /// Explicitly reconcile a stopped/crashed write under the caller's confirmed exclusive lease.
    /// This updates only the ledger and never retries a tool or changes a file.
    pub fn reconcile_operation(
        &self,
        lease: &RootLease,
        owner: &RecoveryOwner,
        operation_id: &str,
    ) -> Result<FileOperation> {
        self.writer()?;
        self.check_lease(lease, true)?;
        let _lock = self.lock(lease.root(), "mutation", true)?;
        let mut operation = self
            .operations(owner)?
            .into_iter()
            .find(|operation| operation.id == operation_id)
            .ok_or("Recovery operation does not belong to the selected owner.")?;
        if operation.execution_root != lease.root || operation.root_identity != lease.identity {
            return Err(
                "Recovery reconciliation requires the operation's original execution root.".into(),
            );
        }
        if !matches!(operation.state.as_str(), "prepared" | "unknown") {
            return Ok(operation);
        }
        let actual = files::observe(
            &operation.execution_root,
            &operation.root_identity,
            &operation.relative_path,
            &operation.parent_identity,
        );
        match actual {
            Ok(actual) if actual == operation.before => {
                operation.state = "aborted".into();
                operation.after = Some(actual);
                operation.error = Some("Explicit reconciliation verified the original before state; the write was not replayed.".into());
            }
            Ok(actual) if actual == operation.intended_after => {
                operation.state = "applied".into();
                operation.after = Some(actual);
                operation.error = None;
            }
            actual => {
                operation.state = "unknown".into();
                operation.after = actual.ok();
                operation.error = Some("Explicit reconciliation encountered a third state or changed path identity; no file was changed.".into());
            }
        }
        save_operation(&self.connect()?, &operation)?;
        Ok(operation)
    }

    pub fn checkpoints(&self, owner: &RecoveryOwner) -> Result<Vec<Checkpoint>> {
        owner.validate()?;
        let db = self.connect()?;
        let mut statement = db.prepare("SELECT record,sha256 FROM checkpoints WHERE owner=?1 AND state='bound' ORDER BY rowid DESC")?;
        let mut checkpoints = Vec::new();
        for row in statement.query_map([&owner.key], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (record, checksum) = row?;
            let checkpoint: Checkpoint = decode(&record, &checksum)?;
            checkpoint.validate()?;
            if checkpoint.owner != *owner || checkpoint.state != "bound" {
                return Err("Recovery checkpoint owner or state is corrupt.".into());
            }
            checkpoints.push(checkpoint);
        }
        Ok(checkpoints)
    }
}

impl FileOperation {
    pub(super) fn validate(&self) -> Result<()> {
        self.identity.validate()?;
        self.before.validate()?;
        self.intended_after.validate()?;
        if let Some(after) = &self.after {
            after.validate()?;
        }
        if self.sequence <= 0
            || !matches!(
                self.state.as_str(),
                "prepared" | "applied" | "aborted" | "unknown" | "reverted"
            )
            || (matches!(self.state.as_str(), "applied" | "reverted") && self.after.is_none())
        {
            return Err("Recovery operation state is invalid.".into());
        }
        Ok(())
    }
}

impl Checkpoint {
    pub(super) fn validate(&self) -> Result<()> {
        self.owner.validate()?;
        if digest(&serde_json::to_vec(&self.context)?) != self.context_digest
            || !matches!(self.state.as_str(), "prepared" | "bound")
            || self.boundary < 0
        {
            return Err("Recovery checkpoint integrity or binding is invalid.".into());
        }
        validate_context(&self.context)
    }
}

impl MutationGuard {
    pub fn verify_before(&self) -> Result<()> {
        self.store.check_lease(&self.lease, false)?;
        if files::parent_identity(&self.lease, &self.operation.relative_path)?
            != self.operation.parent_identity
            || capture(&self.lease, &self.operation.relative_path)? != self.operation.before
        {
            return Err("Recovery target changed after its write-ahead record.".into());
        }
        Ok(())
    }

    pub fn complete(mut self, supplied: FileSnapshot) -> Result<FileOperation> {
        let actual = capture(&self.lease, &self.operation.relative_path);
        let same_parent = files::parent_identity(&self.lease, &self.operation.relative_path)
            .is_ok_and(|parent| parent == self.operation.parent_identity);
        match actual {
            Ok(actual)
                if actual == supplied && actual == self.operation.intended_after && same_parent =>
            {
                self.operation.after = Some(actual);
                self.operation.state = "applied".into();
                save_operation(&self.store.connect()?, &self.operation)?;
                Ok(self.operation)
            }
            actual => {
                self.operation.after = actual.ok();
                self.operation.state = "unknown".into();
                self.operation.error = Some("The saved file could not be verified against its intended bytes, permissions and parent identity.".into());
                save_operation(&self.store.connect()?, &self.operation)?;
                Err(self.operation.error.unwrap().into())
            }
        }
    }

    pub fn failed(mut self, error: &str) -> Result<FileOperation> {
        let actual = capture(&self.lease, &self.operation.relative_path).ok();
        let same_parent = files::parent_identity(&self.lease, &self.operation.relative_path)
            .is_ok_and(|parent| parent == self.operation.parent_identity);
        self.operation.state = if actual.as_ref() == Some(&self.operation.before) && same_parent {
            "aborted"
        } else if actual.as_ref() == Some(&self.operation.intended_after) && same_parent {
            "applied"
        } else {
            "unknown"
        }
        .into();
        self.operation.after = actual;
        self.operation.error = Some(error.into());
        save_operation(&self.store.connect()?, &self.operation)?;
        Ok(self.operation)
    }
}

pub(super) fn encode(value: &impl Serialize) -> Result<(String, String)> {
    let record = serde_json::to_string(value)?;
    let checksum = digest(record.as_bytes());
    Ok((record, checksum))
}

pub(super) fn decode<T: serde::de::DeserializeOwned>(record: &str, checksum: &str) -> Result<T> {
    if digest(record.as_bytes()) != checksum {
        return Err("Recovery ledger record failed its digest check.".into());
    }
    Ok(serde_json::from_str(record)?)
}

pub(super) fn save_operation(db: &Connection, operation: &FileOperation) -> Result<()> {
    let (record, checksum) = encode(operation)?;
    if db.execute("UPDATE file_operations SET state=?1,record=?2,sha256=?3 WHERE sequence=?4 AND id=?5 AND owner=?6", params![operation.state, record, checksum, operation.sequence, operation.id, operation.identity.owner.key])? != 1 {
        return Err("Recovery operation disappeared before its journal update.".into());
    }
    Ok(())
}

fn read_checkpoint_run(
    db: &Connection,
    owner: &RecoveryOwner,
    run_id: &str,
) -> Result<Option<Checkpoint>> {
    owner.validate()?;
    let row = db
        .query_row(
            "SELECT record,sha256 FROM checkpoints WHERE owner=?1 AND run_id=?2",
            params![owner.key, run_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    row.map(|(record, checksum)| {
        let checkpoint: Checkpoint = decode(&record, &checksum)?;
        checkpoint.validate()?;
        if checkpoint.owner != *owner || checkpoint.run_id != run_id {
            return Err("Recovery checkpoint run identity is corrupt.".into());
        }
        Ok(checkpoint)
    })
    .transpose()
}

fn validate_context(context: &serde_json::Value) -> Result<()> {
    let path = Path::new(
        context["path"]
            .as_str()
            .ok_or("Recovery context checkpoint lacks its managed path.")?,
    );
    let expected = context["sha256"]
        .as_str()
        .filter(|value| valid_digest(value))
        .ok_or("Recovery context checkpoint lacks its byte digest.")?;
    let metadata = fs::symlink_metadata(path)?;
    if !path.is_absolute()
        || metadata.file_type().is_symlink()
        || !metadata.is_file()
        || digest(&fs::read(path)?) != expected
    {
        return Err("Recovery context checkpoint is missing, linked or corrupt.".into());
    }
    Ok(())
}

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339()
}
