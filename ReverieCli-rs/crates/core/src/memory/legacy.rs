use super::*;
use rusqlite::backup::{Backup, StepResult};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{collections::BTreeSet, io::Write};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LegacyDiagnostic {
    pub present: bool,
    pub database_path: PathBuf,
    pub json_path: PathBuf,
    pub schema_version: Option<u64>,
    pub revision: Option<u64>,
    pub record_count: usize,
    pub ownership: String,
    pub owner_evidence: Vec<Value>,
    pub issues: Vec<String>,
    pub source_digest: String,
    #[serde(skip)]
    pub records: Vec<MemoryItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LegacyImportPlan {
    pub diagnostic: LegacyDiagnostic,
    pub can_import: bool,
    pub would_import: usize,
    pub would_preserve_history: usize,
    pub destination_conflicts: Vec<String>,
    pub automatic_import: bool,
}

fn legacy_preview_store(data_dir: &Path, project_root: &Path) -> Result<MemoryStore> {
    let project_root = canonical_project(project_root)?;
    Ok(MemoryStore {
        database_path: data_dir.join("memory/rust-3.0.sqlite3"),
        workspace_id: identity(&project_root),
        project_root,
        data_dir: data_dir.to_path_buf(),
        event_projector: None,
    })
}

fn build_legacy_import_plan(
    diagnostic: LegacyDiagnostic,
    destination_conflicts: Vec<String>,
) -> Result<LegacyImportPlan> {
    let legacy_database_exists = diagnostic.database_path.try_exists()?;
    Ok(LegacyImportPlan {
        can_import: diagnostic.present
            && (diagnostic.schema_version == Some(2)
                || diagnostic.schema_version.is_none()
                    && !legacy_database_exists
                    && diagnostic.json_path.is_file())
            && diagnostic.ownership == "verified"
            && diagnostic.issues.is_empty()
            && destination_conflicts.is_empty(),
        would_import: diagnostic.records.len(),
        would_preserve_history: diagnostic
            .records
            .iter()
            .filter(|item| item.status != "active")
            .count(),
        diagnostic,
        destination_conflicts,
        automatic_import: false,
    })
}

impl MemoryStore {
    /// Reads the fixed legacy paths without opening or initializing the native Rust store.
    /// The project identity is derived from the canonical project root; the supplied data
    /// directory is only read, so a missing directory remains missing.
    pub fn legacy_management_preview(
        data_dir: &Path,
        project_root: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryLegacyManagementSnapshot> {
        check(cancelled)?;
        let store = legacy_preview_store(data_dir, project_root)?;
        let mut diagnostic = store.inspect_legacy(cancelled)?;
        let records = std::mem::take(&mut diagnostic.records);
        Ok(MemoryLegacyManagementSnapshot {
            diagnostic,
            records,
        })
    }

    /// Plans an explicit import from the fixed legacy paths when no native store exists.
    /// It reads only the supplied data directory and canonical project identity; it never
    /// initializes the Rust database, creates a lock, or writes a backup.
    pub fn legacy_import_dry_run_without_native_store(
        data_dir: &Path,
        project_root: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<LegacyImportPlan> {
        check(cancelled)?;
        let store = legacy_preview_store(data_dir, project_root)?;
        if store.database_path.try_exists()? {
            return Err(
                "Native MemoryOS store exists; use its store instance to check destination conflicts."
                    .into(),
            );
        }
        let diagnostic = store.inspect_legacy(cancelled)?;
        if store.database_path.try_exists()? {
            return Err(
                "Native MemoryOS store appeared during preview; use its store instance to check destination conflicts."
                    .into(),
            );
        }
        let plan = build_legacy_import_plan(diagnostic, Vec::new())?;
        check(cancelled)?;
        Ok(plan)
    }

    /// Reads only the known frozen Python store, never AiO or conversation history.
    /// Failures are diagnostic evidence; they never synthesize empty replacement data.
    pub fn inspect_legacy(&self, cancelled: &impl Fn() -> bool) -> Result<LegacyDiagnostic> {
        check(cancelled)?;
        let mut diagnostic = LegacyDiagnostic {
            database_path: self.data_dir.join("memory/memory.sqlite3"),
            json_path: self.data_dir.join("memory/memory_items.json"),
            ownership: "absent".into(),
            ..LegacyDiagnostic::default()
        };
        let database = diagnostic.database_path.try_exists()?;
        let legacy_json = diagnostic.json_path.try_exists()?;
        diagnostic.present = database || legacy_json;
        if !diagnostic.present {
            return Ok(diagnostic);
        }
        diagnostic.ownership = "unknown".into();
        let mut json_sha256 = None;
        let result = if database {
            read_database(
                &diagnostic.database_path,
                &mut diagnostic.records,
                &mut diagnostic.schema_version,
                &mut diagnostic.revision,
                cancelled,
            )
        } else {
            read_json(&diagnostic.json_path, &mut diagnostic.records, cancelled)
                .map(|sha256| json_sha256 = Some(sha256))
        };
        if let Err(error) = result {
            if cancelled() {
                check(cancelled)?;
            }
            diagnostic.issues.push(error.to_string());
            diagnostic.ownership = "unreadable".into();
        }
        if database && legacy_json {
            diagnostic.issues.push("Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.".into());
        }
        diagnostic.record_count = diagnostic.records.len();
        let mut owners = BTreeSet::new();
        let mut missing = 0;
        for item in &diagnostic.records {
            if let Some(owner) = item
                .metadata
                .get("workspace_id")
                .and_then(Value::as_str)
                .filter(|owner| !owner.is_empty())
            {
                owners.insert(owner.to_string());
            } else if item.metadata.contains_key("workspace_id") {
                diagnostic.issues.push(
                    "Legacy record has an invalid explicit workspace_id; import is blocked.".into(),
                );
            } else {
                missing += 1;
            }
        }
        for owner in &owners {
            diagnostic.owner_evidence.push(
                json!({"source":"memory.payload.metadata.workspace_id","workspace_id":owner}),
            );
        }
        let mut sidecar_verified = false;
        let sidecar = self.data_dir.join("project_metadata.json");
        if sidecar.try_exists()? {
            let evidence = (|| -> Result<Value> {
                let metadata: Value = serde_json::from_slice(&fs::read(&sidecar)?)?;
                let path = metadata["project_path"]
                    .as_str()
                    .ok_or("Project owner sidecar lacks project_path.")?;
                let root = canonical_project(Path::new(path))?;
                let owner = identity(&root);
                if owner != self.workspace_id {
                    owners.insert(owner.clone());
                }
                sidecar_verified = owner == self.workspace_id;
                Ok(
                    json!({"source":"project_metadata.json","workspace_id":owner,"project_path":root}),
                )
            })();
            match evidence {
                Ok(value) => diagnostic.owner_evidence.push(value),
                Err(error) => diagnostic
                    .issues
                    .push(format!("Owner sidecar cannot establish ownership: {error}")),
            }
        }
        if owners.iter().any(|owner| owner != &self.workspace_id) {
            diagnostic.ownership = "conflict".into();
            diagnostic.issues.push(
                "Legacy records or owner metadata refer to another project; import is blocked."
                    .into(),
            );
        } else if diagnostic.issues.is_empty()
            && (sidecar_verified || (!diagnostic.records.is_empty() && missing == 0))
        {
            diagnostic.ownership = "verified".into();
        } else if diagnostic.ownership == "unknown" {
            diagnostic.issues.push(format!("Legacy schema has no database-level owner; {missing} record(s) lack workspace_id and ownership has not been proven."));
        }
        diagnostic.source_digest = source_digest(&diagnostic, json_sha256.as_deref())?;
        // A prefix count and digest are diagnostic only, never proof of readable records.
        if diagnostic.ownership != "verified" || !diagnostic.issues.is_empty() {
            diagnostic.records.clear();
        }
        check(cancelled)?;
        Ok(diagnostic)
    }

    /// A reviewable plan only. This API never inserts records or changes either format.
    pub fn legacy_import_dry_run(&self, cancelled: &impl Fn() -> bool) -> Result<LegacyImportPlan> {
        let diagnostic = self.inspect_legacy(cancelled)?;
        let connection = self.connect_readonly()?;
        self.verify(&connection)?;
        let mut conflicts = Vec::new();
        for item in &diagnostic.records {
            check(cancelled)?;
            if get_record(&connection, &item.id)?.is_some() || tombstoned(&connection, &item.id)? {
                conflicts.push(item.id.clone());
            }
        }
        build_legacy_import_plan(diagnostic, conflicts)
    }

    /// Applies only a caller-reviewed, still-current dry-run, after a consistent backup.
    /// The original Python database is never modified or renamed.
    pub fn import_legacy(
        &self,
        expected_source_digest: &str,
        backup_path: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        let plan = self.legacy_import_dry_run(cancelled)?;
        if !plan.can_import || plan.diagnostic.source_digest != expected_source_digest {
            return Err("Legacy import plan is blocked or changed; review a fresh ownership diagnostic and dry-run.".into());
        }
        let json_source = !plan.diagnostic.database_path.try_exists()?;
        let mut snapshot_records = Vec::new();
        let (mut snapshot_schema, mut snapshot_revision) = (None, None);
        let backup = if json_source {
            let backup = self.backup_legacy_json(backup_path, cancelled)?;
            let sha256 = read_json(backup_path, &mut snapshot_records, cancelled)?;
            let mut snapshot = plan.diagnostic.clone();
            snapshot.records.clone_from(&snapshot_records);
            if source_digest(&snapshot, Some(&sha256))? != expected_source_digest {
                return Err("Legacy JSON changed during backup; snapshot retained, import cancelled for fresh review.".into());
            }
            backup
        } else {
            let backup = self.backup_legacy_sqlite(backup_path, cancelled)?;
            read_database(
                backup_path,
                &mut snapshot_records,
                &mut snapshot_schema,
                &mut snapshot_revision,
                cancelled,
            )?;
            backup
        };
        if snapshot_records != plan.diagnostic.records
            || snapshot_schema != plan.diagnostic.schema_version
            || snapshot_revision != plan.diagnostic.revision
        {
            return Err("Legacy source changed during backup; snapshot retained, import cancelled for fresh review.".into());
        }
        let records = snapshot_records
            .into_iter()
            .map(|record| self.prepare(record))
            .collect::<Result<Vec<_>>>()?;
        self.write(cancelled,|transaction,next| {
            for record in &records {
                check(cancelled)?;
                if get_record(transaction,&record.id)?.is_some() || tombstoned(transaction,&record.id)? { return Err("Legacy import conflicts with a concurrently written or deleted Rust record; transaction rolled back.".into()); }
                put(transaction,record,next,"legacy_import")?;
            }
            let current = self.inspect_legacy(cancelled)?;
            if current.ownership != "verified"
                || !current.issues.is_empty()
                || current.source_digest != expected_source_digest
            {
                let source = if json_source { "JSON" } else { "SQLite" };
                return Err(format!(
                    "Legacy {source} source or owner changed during import; transaction rolled back and backup retained."
                ).into());
            }
            let receipt = json!({"source_digest":expected_source_digest,"legacy_revision":snapshot_revision,"backup":backup,"imported":records.len(),"revision":next,
                "source_format":if json_source {"legacy_json_items"}else{"sqlite_schema2"}});
            transaction.execute("INSERT INTO memory_meta(key,value) VALUES(?1,?2)",params![format!("legacy_import:{expected_source_digest}"),serde_json::to_string(&receipt)?])?;
            Ok((receipt,true))
        })
    }

    fn backup_legacy_json(
        &self,
        destination: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        let source = self.data_dir.join("memory/memory_items.json");
        let bytes = fs::read(&source)?;
        let mut saved = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(destination)?;
        saved.write_all(&bytes)?;
        saved.sync_all()?;
        check(cancelled)?;
        if fs::read(destination)? != bytes {
            return Err("Legacy JSON backup readback failed; source and attempt retained.".into());
        }
        Ok(
            json!({"source":source,"backup_path":destination,"complete":true,"sha256":hex(&Sha256::digest(&bytes))}),
        )
    }

    /// Creates a new consistent SQLite snapshot (including committed WAL pages).
    /// A cancelled/failed backup is retained at the requested path as incomplete evidence.
    pub fn backup_legacy_sqlite(
        &self,
        destination: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        let source_path = self.data_dir.join("memory/memory.sqlite3");
        let source = Connection::open_with_flags(&source_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        source.busy_timeout(Duration::from_millis(100))?;
        let mut destination_file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(destination)?;
        destination_file.flush()?;
        drop(destination_file);
        let mut destination_db = Connection::open(destination)?;
        let start = Instant::now();
        {
            let backup = Backup::new(&source, &mut destination_db)?;
            loop {
                check(cancelled)?;
                match backup.step(64)? {
                    StepResult::Done => break,
                    StepResult::More => {}
                    StepResult::Busy | StepResult::Locked
                        if start.elapsed() < Duration::from_secs(10) =>
                    {
                        thread::sleep(Duration::from_millis(10))
                    }
                    _ => {
                        return Err(
                            "Legacy SQLite backup did not complete; partial destination retained."
                                .into(),
                        );
                    }
                }
            }
        }
        let integrity: String =
            destination_db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        if integrity != "ok" {
            return Err(
                "Legacy backup integrity check failed; source and destination retained.".into(),
            );
        }
        drop(destination_db);
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(destination)?
            .sync_all()?;
        Ok(
            json!({"source":source_path,"backup_path":destination,"complete":true,"sha256":hex(&Sha256::digest(fs::read(destination)?))}),
        )
    }
}

fn source_digest(diagnostic: &LegacyDiagnostic, json_sha256: Option<&str>) -> Result<String> {
    let mut identity = json!({"schema":diagnostic.schema_version,"revision":diagnostic.revision,"records":diagnostic.records,"owners":diagnostic.owner_evidence});
    if let Some(sha256) = json_sha256 {
        identity["json_source_sha256"] = json!(sha256);
    }
    Ok(hex(&Sha256::digest(serde_json::to_vec(&identity)?)))
}

fn read_database(
    path: &Path,
    records: &mut Vec<MemoryItem>,
    schema: &mut Option<u64>,
    store_revision: &mut Option<u64>,
    cancelled: &impl Fn() -> bool,
) -> Result<()> {
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_millis(100))?;
    let transaction = connection.transaction()?;
    let integrity: String = transaction.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err("Legacy SQLite integrity check failed; original preserved.".into());
    }
    let version: String = transaction.query_row(
        "SELECT value FROM memory_meta WHERE key='schema_version'",
        [],
        |row| row.get(0),
    )?;
    *schema = Some(version.parse()?);
    if *schema != Some(2) {
        return Err("Only the verified frozen Python schema 2 can be inspected for import; original preserved.".into());
    }
    *store_revision = Some(revision(&transaction)?);
    let mut statement = transaction
        .prepare("SELECT id,scope,memory_type,status,content,payload FROM memories ORDER BY id")?;
    let mut rows = statement.query([])?;
    let mut ids = BTreeSet::new();
    while let Some(row) = rows.next()? {
        check(cancelled)?;
        let payload: String = row.get(5)?;
        let value: Value = serde_json::from_str(&payload)
            .map_err(|_| "Legacy memory payload is malformed; import is blocked.")?;
        for required in [
            "id",
            "scope",
            "type",
            "content",
            "status",
            "version",
            "provenance",
            "source",
        ] {
            if value.get(required).is_none() {
                return Err(
                    "Legacy memory payload is incomplete; import is blocked rather than guessed."
                        .into(),
                );
            }
        }
        let item = decode(&payload)?;
        if !ids.insert(item.id.clone()) {
            return Err("Legacy SQLite contains duplicate ids; import is blocked.".into());
        }
        if item.id != row.get::<_, String>(0)?
            || item.scope != row.get::<_, String>(1)?
            || item.memory_type != row.get::<_, String>(2)?
            || item.status != row.get::<_, String>(3)?
            || item.content != row.get::<_, String>(4)?
        {
            return Err(
                "Legacy memory payload conflicts with its indexed columns; import is blocked."
                    .into(),
            );
        }
        records.push(item);
    }
    Ok(())
}

fn read_json(
    path: &Path,
    records: &mut Vec<MemoryItem>,
    cancelled: &impl Fn() -> bool,
) -> Result<String> {
    let bytes = fs::read(path)?;
    let value: Value = serde_json::from_slice(&bytes)?;
    if !value["schema_version"].is_null() {
        return Err("Unsupported legacy JSON schema declaration; original preserved.".into());
    }
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or("Legacy memory JSON lacks the verified items array; original preserved.")?;
    let mut ids = BTreeSet::new();
    for value in items {
        check(cancelled)?;
        for required in [
            "id",
            "scope",
            "content",
            "status",
            "version",
            "source",
            "provenance",
        ] {
            if value.get(required).is_none() {
                return Err(
                    "Legacy JSON record is incomplete; no migration defaults were guessed.".into(),
                );
            }
        }
        if value.get("type").is_none() && value.get("memory_type").is_none() {
            return Err("Legacy JSON record has no explicit memory type.".into());
        }
        let item = decode(&serde_json::to_string(value)?)?;
        if !ids.insert(item.id.clone()) {
            return Err("Legacy JSON contains duplicate ids; import is blocked.".into());
        }
        records.push(item);
    }
    Ok(hex(&Sha256::digest(&bytes)))
}
