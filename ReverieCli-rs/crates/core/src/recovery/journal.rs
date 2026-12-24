use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalItem {
    pub execution_root: PathBuf,
    pub root_identity: String,
    pub relative_path: PathBuf,
    pub parent_identity: String,
    pub source: FileSnapshot,
    pub target: FileSnapshot,
    pub sequences: Vec<i64>,
    pub state: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoveryPlan {
    pub checkpoint_id: String,
    pub owner: RecoveryOwner,
    pub source_revision: i64,
    pub source_digest: String,
    pub boundary: i64,
    pub items: Vec<JournalItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RollbackJournal {
    pub id: String,
    pub plan: RecoveryPlan,
    pub state: String,
    pub errors: Vec<String>,
    pub session_event_id: Option<String>,
    pub session_event_digest: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalObservation {
    pub journal: RollbackJournal,
    pub items: Vec<String>,
}

impl RecoveryStore {
    pub fn rollback_roots(
        &self,
        owner: &RecoveryOwner,
        checkpoint_id: &str,
    ) -> Result<Vec<PathBuf>> {
        let checkpoint = self.recovery_checkpoint(owner, checkpoint_id)?;
        let mut roots: Vec<_> = self
            .operations(owner)?
            .into_iter()
            .filter(|operation| {
                operation.sequence > checkpoint.boundary
                    && !matches!(operation.state.as_str(), "aborted" | "reverted")
            })
            .map(|operation| operation.execution_root)
            .collect();
        roots.sort();
        roots.dedup();
        Ok(roots)
    }

    pub fn plan_rollback(
        &self,
        owner: &RecoveryOwner,
        checkpoint_id: &str,
        source_revision: i64,
        source_digest: &str,
        leases: &[RootLease],
    ) -> Result<RecoveryPlan> {
        if source_revision < 0 || !valid_digest(source_digest) {
            return Err("Recovery source revision or transcript digest is invalid.".into());
        }
        let checkpoint = self.recovery_checkpoint(owner, checkpoint_id)?;
        let db = self.connect()?;
        let boundary: i64 = db.query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM file_operations",
            [],
            |row| row.get(0),
        )?;
        let all = all_operations(&db)?;
        let mut grouped: BTreeMap<(String, String), JournalItem> = BTreeMap::new();
        for operation in all.iter().filter(|operation| {
            operation.identity.owner == *owner
                && operation.sequence > checkpoint.boundary
                && operation.sequence <= boundary
                && operation.state != "reverted"
                && operation.state != "aborted"
        }) {
            if operation.state != "applied" {
                return Err("Recovery checkpoint includes an unresolved file operation.".into());
            }
            let lease =
                self.item_lease(leases, &operation.execution_root, &operation.root_identity)?;
            self.ensure_clear(&db, lease.root())?;
            let key = (
                path_key(&operation.execution_root)?,
                path_key(&operation.relative_path)?,
            );
            let after = operation
                .after
                .clone()
                .ok_or("Recovery applied operation lacks its actual after snapshot.")?;
            if let Some(item) = grouped.get_mut(&key) {
                if item.source != operation.before
                    || item.parent_identity != operation.parent_identity
                    || item.root_identity != operation.root_identity
                {
                    return Err(format!(
                        "Recovery operation chain has an intervening change: {}",
                        operation.relative_path.display()
                    )
                    .into());
                }
                item.source = after;
                item.sequences.push(operation.sequence);
            } else {
                grouped.insert(
                    key,
                    JournalItem {
                        execution_root: operation.execution_root.clone(),
                        root_identity: operation.root_identity.clone(),
                        relative_path: operation.relative_path.clone(),
                        parent_identity: operation.parent_identity.clone(),
                        source: after,
                        target: operation.before.clone(),
                        sequences: vec![operation.sequence],
                        state: "pending".into(),
                    },
                );
            }
        }
        let items: Vec<_> = grouped.into_values().collect();
        for item in &items {
            let first = *item
                .sequences
                .first()
                .ok_or("Recovery plan has no operation boundary.")?;
            for operation in all.iter().filter(|operation| {
                operation.sequence > first
                    && operation.identity.owner != *owner
                    && !matches!(operation.state.as_str(), "aborted")
            }) {
                if path_key(&operation.execution_root)? == path_key(&item.execution_root)?
                    && path_key(&operation.relative_path)? == path_key(&item.relative_path)?
                {
                    return Err(format!(
                        "A different recovery owner wrote this path after the checkpoint: {}",
                        item.relative_path.display()
                    )
                    .into());
                }
            }
            let lease = self.item_lease(leases, &item.execution_root, &item.root_identity)?;
            if files::parent_identity(lease, &item.relative_path)? != item.parent_identity
                || capture(lease, &item.relative_path)? != item.source
            {
                return Err(format!(
                    "Recovery file preflight conflict: {}",
                    item.relative_path.display()
                )
                .into());
            }
        }
        Ok(RecoveryPlan {
            checkpoint_id: checkpoint_id.into(),
            owner: owner.clone(),
            source_revision,
            source_digest: source_digest.into(),
            boundary,
            items,
        })
    }

    pub fn prepare_rollback(
        &self,
        plan: RecoveryPlan,
        leases: &[RootLease],
    ) -> Result<RollbackJournal> {
        self.writer()?;
        for journal in self.journals(&plan.owner)? {
            if same_source(&journal.plan, &plan)
                && !matches!(journal.state.as_str(), "compensated" | "conflict")
            {
                return Ok(journal);
            }
        }
        let fresh = self.plan_rollback(
            &plan.owner,
            &plan.checkpoint_id,
            plan.source_revision,
            &plan.source_digest,
            leases,
        )?;
        if store::encode(&fresh)? != store::encode(&plan)? {
            return Err("Recovery plan changed before it was journaled.".into());
        }
        let journal = RollbackJournal {
            id: uuid::Uuid::new_v4().to_string(),
            plan,
            state: "prepared".into(),
            errors: Vec::new(),
            session_event_id: None,
            session_event_digest: None,
        };
        let (record, checksum) = store::encode(&journal)?;
        self.connect()?.execute("INSERT INTO rollback_journals(id,owner,checkpoint_id,state,record,sha256) VALUES(?1,?2,?3,?4,?5,?6)", params![journal.id, journal.plan.owner.key, journal.plan.checkpoint_id, journal.state, record, checksum])?;
        Ok(journal)
    }

    /// An explicitly requested operation. This is never called by open/getRecovery.
    pub fn apply_files(
        &self,
        owner: &RecoveryOwner,
        id: &str,
        leases: &[RootLease],
    ) -> Result<RollbackJournal> {
        self.writer()?;
        let mut journal = self.read_journal(owner, id)?;
        if matches!(journal.state.as_str(), "committed" | "files_applied") {
            return Ok(journal);
        }
        if journal.session_event_id.is_some()
            || !matches!(
                journal.state.as_str(),
                "prepared" | "applying" | "recovery_required"
            )
        {
            return Err(
                "Recovery journal cannot begin or resume file restoration in its current state."
                    .into(),
            );
        }
        let observations = self.preflight_journal(&journal, leases);
        if let Err(error) = observations {
            let state = if journal.state == "prepared" {
                "conflict"
            } else {
                "recovery_required"
            };
            journal.state = state.into();
            journal.errors.push(error.to_string());
            self.save_journal(&journal)?;
            return Ok(journal);
        }
        journal.state = "applying".into();
        self.save_journal(&journal)?;
        for index in 0..journal.plan.items.len() {
            let item = &journal.plan.items[index];
            let lease = self.item_lease(leases, &item.execution_root, &item.root_identity)?;
            let current = match Self::check_item(item, lease) {
                Ok(current) => current,
                Err(error) => return self.require_reconciliation(journal, error.to_string()),
            };
            if current != item.target {
                journal.plan.items[index].state = "restoring".into();
                self.save_journal(&journal)?;
                let item = &journal.plan.items[index];
                if let Err(error) = files::restore(
                    lease,
                    &item.relative_path,
                    &item.source,
                    &item.target,
                    &item.parent_identity,
                ) {
                    journal
                        .errors
                        .push(format!("{}: {error}", item.relative_path.display()));
                    journal.state = "compensating".into();
                    self.save_journal(&journal)?;
                    return self.compensate_files(owner, id, leases);
                }
            }
            journal.plan.items[index].state = "restored".into();
            self.save_journal(&journal)?;
        }
        journal.state = "files_applied".into();
        self.save_journal(&journal)?;
        Ok(journal)
    }

    /// Use after the session transaction fails, or after explicit restart reconciliation.
    pub fn compensate_files(
        &self,
        owner: &RecoveryOwner,
        id: &str,
        leases: &[RootLease],
    ) -> Result<RollbackJournal> {
        self.writer()?;
        let mut journal = self.read_journal(owner, id)?;
        if journal.state == "compensated" {
            return Ok(journal);
        }
        if journal.session_event_id.is_some() || journal.state == "committed" {
            return Err(
                "Recovery files cannot be compensated after a confirmed session commit.".into(),
            );
        }
        if let Err(error) = self.preflight_journal(&journal, leases) {
            journal.state = "recovery_required".into();
            journal.errors.push(error.to_string());
            self.save_journal(&journal)?;
            return Ok(journal);
        }
        journal.state = "compensating".into();
        self.save_journal(&journal)?;
        for index in (0..journal.plan.items.len()).rev() {
            let item = &journal.plan.items[index];
            let lease = self.item_lease(leases, &item.execution_root, &item.root_identity)?;
            let current = match Self::check_item(item, lease) {
                Ok(current) => current,
                Err(error) => return self.require_reconciliation(journal, error.to_string()),
            };
            if current != item.source {
                journal.plan.items[index].state = "compensating".into();
                self.save_journal(&journal)?;
                let item = &journal.plan.items[index];
                if let Err(error) = files::restore(
                    lease,
                    &item.relative_path,
                    &item.target,
                    &item.source,
                    &item.parent_identity,
                ) {
                    journal.state = "recovery_required".into();
                    journal
                        .errors
                        .push(format!("{}: {error}", item.relative_path.display()));
                    self.save_journal(&journal)?;
                    return Ok(journal);
                }
            }
            journal.plan.items[index].state = "compensated".into();
            self.save_journal(&journal)?;
        }
        journal.state = "compensated".into();
        self.save_journal(&journal)?;
        Ok(journal)
    }

    /// Caller must prove this unique event committed in the session database.
    pub fn commit_journal(
        &self,
        owner: &RecoveryOwner,
        id: &str,
        event_id: &str,
        event_digest: &str,
        leases: &[RootLease],
    ) -> Result<RollbackJournal> {
        self.writer()?;
        if event_id.is_empty() || !valid_digest(event_digest) {
            return Err("Recovery session commit evidence is incomplete.".into());
        }
        let mut journal = self.read_journal(owner, id)?;
        if journal
            .session_event_id
            .as_deref()
            .is_some_and(|expected| expected != event_id)
            || journal
                .session_event_digest
                .as_deref()
                .is_some_and(|expected| expected != event_digest)
        {
            return Err(
                "Recovery session commit evidence conflicts with the recorded event.".into(),
            );
        }
        if journal.state == "committed" {
            return Ok(journal);
        }
        if !matches!(
            journal.state.as_str(),
            "files_applied" | "session_committed" | "recovery_required"
        ) || (journal.state == "recovery_required" && journal.session_event_id.is_none())
        {
            return Err("Recovery journal has not completed its file phase.".into());
        }
        journal.session_event_id = Some(event_id.into());
        journal.session_event_digest = Some(event_digest.into());
        journal.state = "session_committed".into();
        self.save_journal(&journal)?;
        for item in &journal.plan.items {
            let lease = self.item_lease(leases, &item.execution_root, &item.root_identity)?;
            if capture(lease, &item.relative_path)? != item.target
                || files::parent_identity(lease, &item.relative_path)? != item.parent_identity
            {
                journal.state = "recovery_required".into();
                journal.errors.push(format!(
                    "{} changed after the session committed.",
                    item.relative_path.display()
                ));
                self.save_journal(&journal)?;
                return Ok(journal);
            }
        }
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let operations = all_operations(&tx)?;
        for sequence in journal.plan.items.iter().flat_map(|item| &item.sequences) {
            let mut operation = operations
                .iter()
                .find(|operation| {
                    operation.sequence == *sequence && operation.identity.owner == *owner
                })
                .cloned()
                .ok_or("Recovery operation is missing during commit.")?;
            if !matches!(operation.state.as_str(), "applied" | "reverted") {
                return Err("Recovery operation changed before commit.".into());
            }
            operation.state = "reverted".into();
            store::save_operation(&tx, &operation)?;
        }
        journal.state = "committed".into();
        save_journal(&tx, &journal)?;
        tx.commit()?;
        Ok(journal)
    }

    pub fn journals(&self, owner: &RecoveryOwner) -> Result<Vec<RollbackJournal>> {
        owner.validate()?;
        let db = self.connect()?;
        let mut statement = db.prepare("SELECT record,sha256,id,state FROM rollback_journals WHERE owner=?1 ORDER BY rowid DESC")?;
        let mut journals = Vec::new();
        for row in statement.query_map([&owner.key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })? {
            let (record, checksum, id, state) = row?;
            let journal: RollbackJournal = store::decode(&record, &checksum)?;
            journal.validate()?;
            if journal.plan.owner != *owner || journal.id != id || journal.state != state {
                return Err("Recovery journal owner or state is corrupt.".into());
            }
            journals.push(journal);
        }
        Ok(journals)
    }

    pub fn observe_journal(&self, owner: &RecoveryOwner, id: &str) -> Result<JournalObservation> {
        let journal = self.read_journal(owner, id)?;
        let items = journal
            .plan
            .items
            .iter()
            .map(|item| {
                let snapshot = files::observe(
                    &item.execution_root,
                    &item.root_identity,
                    &item.relative_path,
                    &item.parent_identity,
                );
                match snapshot {
                    Ok(snapshot) if !item.accepts(&snapshot) => "conflict".into(),
                    Ok(snapshot) if snapshot == item.source && snapshot == item.target => {
                        "source_and_target".into()
                    }
                    Ok(snapshot) if snapshot == item.source => "source".into(),
                    Ok(snapshot) if snapshot == item.target => "target".into(),
                    Ok(_) => "conflict".into(),
                    Err(error) => format!("conflict: {error}"),
                }
            })
            .collect();
        Ok(JournalObservation { journal, items })
    }

    fn recovery_checkpoint(&self, owner: &RecoveryOwner, id: &str) -> Result<Checkpoint> {
        self.checkpoints(owner)?
            .into_iter()
            .find(|checkpoint| checkpoint.id == id)
            .ok_or_else(|| "Recovery checkpoint is not bound to the selected session owner.".into())
    }

    fn read_journal(&self, owner: &RecoveryOwner, id: &str) -> Result<RollbackJournal> {
        self.journals(owner)?
            .into_iter()
            .find(|journal| journal.id == id)
            .ok_or_else(|| "Recovery journal is not owned by the selected session.".into())
    }

    fn save_journal(&self, journal: &RollbackJournal) -> Result<()> {
        self.writer()?;
        save_journal(&self.connect()?, journal)
    }

    fn item_lease<'a>(
        &self,
        leases: &'a [RootLease],
        root: &Path,
        identity: &str,
    ) -> Result<&'a RootLease> {
        let lease = leases
            .iter()
            .find(|lease| lease.root == root && lease.identity == identity)
            .ok_or("Recovery requires exclusive leases for every original execution root.")?;
        self.check_lease(lease, true)?;
        Ok(lease)
    }

    fn preflight_journal(&self, journal: &RollbackJournal, leases: &[RootLease]) -> Result<()> {
        for item in &journal.plan.items {
            let lease = self.item_lease(leases, &item.execution_root, &item.root_identity)?;
            Self::check_item(item, lease)?;
        }
        Ok(())
    }

    fn check_item(item: &JournalItem, lease: &RootLease) -> Result<FileSnapshot> {
        let current = capture(lease, &item.relative_path)?;
        if files::parent_identity(lease, &item.relative_path)? != item.parent_identity
            || !item.accepts(&current)
        {
            return Err(format!(
                "Recovery file state conflicts with its recorded phase: {}",
                item.relative_path.display()
            )
            .into());
        }
        Ok(current)
    }

    fn require_reconciliation(
        &self,
        mut journal: RollbackJournal,
        error: String,
    ) -> Result<RollbackJournal> {
        journal.state = "recovery_required".into();
        journal.errors.push(error);
        self.save_journal(&journal)?;
        Ok(journal)
    }
}

impl JournalItem {
    fn accepts(&self, current: &FileSnapshot) -> bool {
        match self.state.as_str() {
            // A journal must durably enter a write phase before it can
            // attribute a changed snapshot to its own atomic operation.
            "pending" | "compensated" => *current == self.source,
            "restored" => *current == self.target,
            "restoring" | "compensating" => *current == self.source || *current == self.target,
            _ => false,
        }
    }
}

impl RollbackJournal {
    fn validate(&self) -> Result<()> {
        self.plan.owner.validate()?;
        if self.plan.source_revision < 0
            || !valid_digest(&self.plan.source_digest)
            || self.plan.boundary < 0
            || !matches!(
                self.state.as_str(),
                "prepared"
                    | "applying"
                    | "files_applied"
                    | "compensating"
                    | "compensated"
                    | "conflict"
                    | "session_committed"
                    | "committed"
                    | "recovery_required"
            )
        {
            return Err("Recovery journal state or source identity is invalid.".into());
        }
        for item in &self.plan.items {
            item.source.validate()?;
            item.target.validate()?;
            if item.sequences.is_empty()
                || item
                    .sequences
                    .iter()
                    .any(|sequence| *sequence <= 0 || *sequence > self.plan.boundary)
            {
                return Err("Recovery journal operation boundary is invalid.".into());
            }
        }
        Ok(())
    }
}

fn all_operations(db: &Connection) -> Result<Vec<FileOperation>> {
    let mut statement = db.prepare("SELECT record,sha256,sequence,owner,state,root,path FROM file_operations ORDER BY sequence")?;
    let mut operations = Vec::new();
    for row in statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
        ))
    })? {
        let (record, checksum, sequence, owner, state, root, path) = row?;
        let operation: FileOperation = store::decode(&record, &checksum)?;
        operation.validate()?;
        if operation.sequence != sequence
            || operation.identity.owner.key != owner
            || operation.state != state
            || path_key(&operation.execution_root)? != root
            || path_key(&operation.relative_path)? != path
        {
            return Err("Recovery operation index disagrees with its durable record.".into());
        }
        operations.push(operation);
    }
    Ok(operations)
}

fn same_source(left: &RecoveryPlan, right: &RecoveryPlan) -> bool {
    left.owner == right.owner
        && left.checkpoint_id == right.checkpoint_id
        && left.source_revision == right.source_revision
        && left.source_digest == right.source_digest
        && left.boundary == right.boundary
}

fn save_journal(db: &Connection, journal: &RollbackJournal) -> Result<()> {
    let (record, checksum) = store::encode(journal)?;
    if db.execute(
        "UPDATE rollback_journals SET state=?1,record=?2,sha256=?3 WHERE id=?4 AND owner=?5",
        params![
            journal.state,
            record,
            checksum,
            journal.id,
            journal.plan.owner.key
        ],
    )? != 1
    {
        return Err("Recovery journal disappeared during its update.".into());
    }
    Ok(())
}
