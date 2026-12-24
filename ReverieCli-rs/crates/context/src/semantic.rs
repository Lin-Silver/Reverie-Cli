use crate::{Evidence, Result, ann, catalog::begin_immediate, inference::LocalModels};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const APPLICATION_ID: i64 = 0x52565345;
const CONTRACT_VERSION: i64 = 1;
const SCHEMA:&str="
CREATE TABLE semantic_state(id INTEGER PRIMARY KEY CHECK(id=1),root TEXT NOT NULL,active INTEGER NOT NULL DEFAULT 0);
CREATE TABLE generations(id INTEGER PRIMARY KEY AUTOINCREMENT,revision INTEGER NOT NULL,resource_digest TEXT NOT NULL,contract INTEGER NOT NULL);
CREATE TABLE vectors(id INTEGER PRIMARY KEY AUTOINCREMENT,generation INTEGER NOT NULL REFERENCES generations(id) ON DELETE CASCADE,identity TEXT NOT NULL,evidence TEXT NOT NULL,vector BLOB NOT NULL,UNIQUE(generation,identity));
CREATE INDEX vectors_identity ON vectors(identity,generation);
";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexState {
    pub generation: i64,
    pub revision: i64,
    pub resource_digest: String,
    pub vectors: i64,
    pub contract_version: i64,
    pub ann: Option<ann::State>,
}

pub struct Store {
    db: Connection,
    // A second connection may publish a different workspace while this
    // handle is open or waiting to acquire a writer. Never trust a prior check.
    root: PathBuf,
}

fn state(db: &Connection) -> Result<IndexState> {
    let generation: i64 =
        db.query_row("SELECT active FROM semantic_state WHERE id=1", [], |row| {
            row.get(0)
        })?;
    if generation == 0 {
        return Ok(IndexState {
            generation: 0,
            revision: 0,
            resource_digest: String::new(),
            vectors: 0,
            contract_version: CONTRACT_VERSION,
            ann: None,
        });
    }
    let mut state = db.query_row("SELECT revision,resource_digest,contract,(SELECT count(*) FROM vectors WHERE generation=?1) FROM generations WHERE id=?1",[generation],|row|Ok(IndexState{generation,revision:row.get(0)?,resource_digest:row.get(1)?,contract_version:row.get(2)?,vectors:row.get(3)?,ann:None}))?;
    state.ann = ann::state(db, generation)?;
    Ok(state)
}

fn check(db: &Connection, root: &Path) -> Result<()> {
    let application: i64 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let stored_root: String =
        db.query_row("SELECT root FROM semantic_state WHERE id=1", [], |row| {
            row.get(0)
        })?;
    if application != APPLICATION_ID
        || ![1, 2].contains(&version)
        || stored_root != root.to_string_lossy()
    {
        return Err("Incompatible semantic index or workspace identity.".into());
    }
    Ok(())
}

pub fn status(path: &Path, root: &Path) -> Result<Option<IndexState>> {
    if !path.exists() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(
        path.canonicalize()?,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.busy_timeout(std::time::Duration::from_secs(10))?;
    let snapshot = db.unchecked_transaction()?;
    check(&snapshot, root)?;
    Ok(Some(state(&snapshot)?))
}

pub fn status_for(path: &Path, root: &Path, digest: &str) -> Result<Option<IndexState>> {
    if !path.exists() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(
        path.canonicalize()?,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.busy_timeout(std::time::Duration::from_secs(10))?;
    let snapshot = db.unchecked_transaction()?;
    check(&snapshot, root)?;
    let mut state = snapshot.query_row("SELECT id,revision,resource_digest,contract,(SELECT count(*) FROM vectors WHERE generation=g.id) FROM generations g WHERE resource_digest=?1 AND contract=?2 ORDER BY id DESC LIMIT 1",params![digest,CONTRACT_VERSION],|row|Ok(IndexState{generation:row.get(0)?,revision:row.get(1)?,resource_digest:row.get(2)?,contract_version:row.get(3)?,vectors:row.get(4)?,ann:None})).optional()?;
    if let Some(state) = &mut state {
        state.ann = ann::state(&snapshot, state.generation)?;
    }
    Ok(state)
}

impl Store {
    pub fn open(path: &Path, root: &Path) -> Result<Self> {
        Self::open_with_cancel(path, root, &|| false)
    }

    pub fn open_with_cancel(
        path: &Path,
        root: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self> {
        let parent = path.parent().ok_or("Semantic index has no parent.")?;
        fs::create_dir_all(parent)?;
        let db = Connection::open(
            parent
                .canonicalize()?
                .join(path.file_name().ok_or("Semantic index needs a filename.")?),
        )?;
        db.busy_timeout(std::time::Duration::from_secs(30))?;
        db.pragma_update(None, "foreign_keys", true)?;
        let application: i64 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
        if application == 0 {
            let transaction = begin_immediate(&db, cancelled)?;
            let application: i64 =
                transaction.pragma_query_value(None, "application_id", |row| row.get(0))?;
            if application == 0 {
                let tables: i64 = transaction.query_row(
                    "SELECT count(*) FROM sqlite_schema WHERE type='table'",
                    [],
                    |row| row.get(0),
                )?;
                let version: i64 =
                    transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
                if tables != 0 || version != 0 {
                    return Err("Refusing to overwrite an unrelated semantic database.".into());
                }
                transaction.execute_batch(SCHEMA)?;
                transaction.execute_batch(ann::SCHEMA)?;
                transaction.execute(
                    "INSERT INTO semantic_state(id,root) VALUES(1,?1)",
                    [root.to_string_lossy().as_ref()],
                )?;
                transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
                transaction.pragma_update(None, "user_version", 2)?;
            }
            transaction.commit()?;
        }
        check(&db, root)?;
        if db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? == 1 {
            let transaction = begin_immediate(&db, cancelled)?;
            check(&transaction, root)?;
            if transaction.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?
                == 1
            {
                let backup = tempfile::Builder::new()
                    .prefix("semantic-v1-before-")
                    .suffix(".sqlite3")
                    .tempfile_in(parent)?;
                let (file, backup_path) = backup.keep()?;
                drop(file);
                let snapshot =
                    Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                snapshot.backup("main", &backup_path, None::<fn(rusqlite::backup::Progress)>)?;
                fs::OpenOptions::new()
                    .write(true)
                    .open(&backup_path)?
                    .sync_all()?;
                transaction.execute_batch(ann::SCHEMA)?;
                let generations = transaction
                    .prepare("SELECT id FROM generations ORDER BY id")?
                    .query_map([], |row| row.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for generation in generations {
                    ann::build(&transaction, generation, cancelled)?;
                }
                if cancelled() {
                    return Err(
                        "Semantic index migration cancelled; the original schema is preserved."
                            .into(),
                    );
                }
                transaction.pragma_update(None, "user_version", 2)?;
            }
            transaction.commit()?;
        }
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self {
            db,
            root: root.to_path_buf(),
        })
    }

    pub fn open_readonly(path: &Path, root: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(
            path.canonicalize()?,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        check(&db, root)?;
        Ok(Self {
            db,
            root: root.to_path_buf(),
        })
    }

    pub fn update<G>(
        &mut self,
        revision: i64,
        evidence: &[Evidence],
        models: &LocalModels,
        cancelled: &impl Fn() -> bool,
        progress: &impl Fn(usize, usize),
        before_activate: &impl Fn() -> Result<G>,
    ) -> Result<IndexState> {
        if cancelled() {
            return Err("Semantic indexing cancelled.".into());
        }
        let transaction = begin_immediate(&self.db, cancelled)?;
        check(&transaction, &self.root)?;
        let previous = state(&transaction)?;
        if previous.generation > 0
            && previous.revision == revision
            && previous.resource_digest == models.bundle.digest
            && previous.contract_version == CONTRACT_VERSION
            && ann::healthy(&transaction, previous.generation)?
        {
            let _source_guard = before_activate()?;
            if cancelled() {
                return Err(
                    "Semantic indexing cancelled while validating the cached generation.".into(),
                );
            }
            progress(evidence.len(), evidence.len());
            return Ok(previous);
        }
        transaction.execute(
            "INSERT INTO generations(revision,resource_digest,contract) VALUES(?1,?2,?3)",
            params![revision, models.bundle.digest, CONTRACT_VERSION],
        )?;
        let generation = transaction.last_insert_rowid();
        let mut done = 0;
        for batch in evidence.chunks(8) {
            if cancelled() {
                return Err(
                    "Semantic indexing cancelled; the previous generation remains active.".into(),
                );
            }
            let mut missing = Vec::new();
            let mut reused = Vec::new();
            for hit in batch {
                let identity = identity(hit, &models.bundle.digest)?;
                let cached: Option<Vec<u8>> = transaction
                    .query_row(
                        "SELECT vector FROM vectors WHERE generation=?1 AND identity=?2",
                        params![previous.generation, identity],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(vector) = cached {
                    decode(&vector)?;
                    reused.push((hit, identity, vector));
                } else {
                    missing.push((hit, identity));
                }
            }
            let inputs = missing
                .iter()
                .map(|(hit, _)| {
                    format!(
                        "{}:{}\n{}\n{}",
                        hit.file_path,
                        hit.start_line,
                        hit.symbol.as_deref().unwrap_or_default(),
                        hit.content
                    )
                })
                .collect::<Vec<_>>();
            let vectors = models.embed(&inputs, false, cancelled)?;
            for ((hit, identity), vector) in missing.into_iter().zip(vectors) {
                insert(&transaction, generation, &identity, hit, &encode(&vector)?)?;
            }
            for (hit, identity, vector) in reused {
                insert(&transaction, generation, &identity, hit, &vector)?;
            }
            done += batch.len();
            progress(done, evidence.len());
        }
        if cancelled() {
            return Err(
                "Semantic indexing cancelled; the previous generation remains active.".into(),
            );
        }
        ann::build(&transaction, generation, cancelled)?;
        let _source_guard = before_activate()?;
        transaction.execute(
            "UPDATE semantic_state SET active=?1 WHERE id=1",
            [generation],
        )?;
        transaction.execute(
            "DELETE FROM generations WHERE id!=?1 AND id!=?2 AND id NOT IN (SELECT max(id) FROM generations GROUP BY resource_digest)",
            params![generation, previous.generation],
        )?;
        // Return our own generation, not a later writer's post-commit state.
        let published = state(&transaction)?;
        // Validation and pruning can race a stop request. Keep the cancellation
        // check inside the transaction: once committed, the new graph is active.
        if cancelled() {
            return Err(
                "Semantic indexing cancelled; the previous generation remains active.".into(),
            );
        }
        transaction.commit()?;
        Ok(published)
    }

    pub fn query(
        &self,
        query: &[f32],
        resource_digest: &str,
        limit: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Evidence>> {
        self.query_cached(
            query,
            resource_digest,
            limit,
            cancelled,
            &ann::Cache::default(),
        )
    }

    pub(crate) fn query_cached(
        &self,
        query: &[f32],
        resource_digest: &str,
        limit: usize,
        cancelled: &impl Fn() -> bool,
        cache: &ann::Cache,
    ) -> Result<Vec<Evidence>> {
        if cancelled() {
            return Err("Semantic nearest-neighbor retrieval cancelled.".into());
        }
        encode(query)?;
        let transaction = self.db.unchecked_transaction()?;
        check(&transaction, &self.root)?;
        // Old runs retain their model resource. Keep one complete generation per
        // resource digest and read it in the same SQLite snapshot as its vectors.
        let (generation, revision): (i64, i64) = transaction.query_row(
            "SELECT id,revision FROM generations WHERE resource_digest=?1 AND contract=?2 ORDER BY id DESC LIMIT 1",
            params![resource_digest, CONTRACT_VERSION],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?.ok_or("Semantic index is missing or belongs to another model resource revision.")?;
        let limit = limit.clamp(1, 200);
        let graph = cache.load(&transaction, generation, resource_digest)?;
        let nearest = graph.search(query, (limit * 4).clamp(16, 200))?;
        if cancelled() {
            return Err("Semantic nearest-neighbor retrieval cancelled.".into());
        }
        let mut read_evidence =
            transaction.prepare("SELECT evidence FROM vectors WHERE id=?1 AND generation=?2")?;
        let mut results = nearest
            .keys
            .into_iter()
            .zip(nearest.distances)
            .map(|(id, distance)| {
                if cancelled() {
                    return Err("Semantic nearest-neighbor retrieval cancelled.".into());
                }
                if !distance.is_finite() {
                    return Err("Invalid semantic neighbor distance.".into());
                }
                let text: String = read_evidence
                    .query_row(params![i64::try_from(id)?, generation], |row| row.get(0))?;
                let mut evidence: Evidence = serde_json::from_str(&text)?;
                evidence.revision = revision;
                evidence.score = 1.0 - distance as f64;
                evidence.sources = vec!["semantic".into()];
                Ok(evidence)
            })
            .collect::<Result<Vec<_>>>()?;
        results.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.file_path.cmp(&right.file_path))
                .then_with(|| left.start_line.cmp(&right.start_line))
                .then_with(|| left.end_line.cmp(&right.end_line))
        });
        results.truncate(limit);
        if cancelled() {
            return Err("Semantic nearest-neighbor retrieval cancelled.".into());
        }
        Ok(results)
    }
}

fn insert(
    db: &Connection,
    generation: i64,
    identity: &str,
    evidence: &Evidence,
    vector: &[u8],
) -> Result<()> {
    db.execute(
        "INSERT INTO vectors(generation,identity,evidence,vector) VALUES(?1,?2,?3,?4)",
        params![
            generation,
            identity,
            serde_json::to_string(evidence)?,
            vector
        ],
    )?;
    Ok(())
}
fn identity(evidence: &Evidence, resource_digest: &str) -> Result<String> {
    let input = serde_json::to_vec(&(
        CONTRACT_VERSION,
        resource_digest,
        &evidence.file_path,
        evidence.start_line,
        evidence.end_line,
        &evidence.content_hash,
        &evidence.content,
        &evidence.symbol,
    ))?;
    Ok(Sha256::digest(input)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
fn encode(vector: &[f32]) -> Result<Vec<u8>> {
    if vector.len() != 384 || vector.iter().any(|value| !value.is_finite()) {
        return Err("Invalid persisted semantic vector.".into());
    }
    let norm = vector.iter().map(|value| value * value).sum::<f32>();
    if (norm - 1.0).abs() > 0.01 {
        return Err("Semantic vectors must be normalized.".into());
    }
    Ok(vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect())
}
pub(crate) fn decode(bytes: &[u8]) -> Result<Vec<f32>> {
    if bytes.len() != 384 * 4 {
        return Err("Invalid semantic vector size.".into());
    }
    let vector = bytes
        .chunks_exact(4)
        .map(|value| f32::from_le_bytes(value.try_into().unwrap()))
        .collect::<Vec<_>>();
    encode(&vector)?;
    Ok(vector)
}

pub fn fuse(lexical: Vec<Evidence>, semantic: Vec<Evidence>) -> Vec<Evidence> {
    let mut merged = BTreeMap::<(String, u32, u32, String), Evidence>::new();
    for list in [lexical, semantic] {
        let mut seen = std::collections::BTreeSet::new();
        for (rank, mut hit) in list.into_iter().enumerate() {
            let key = (
                hit.file_path.clone(),
                hit.start_line,
                hit.end_line,
                hit.content_hash.clone(),
            );
            if !seen.insert(key.clone()) {
                continue;
            }
            hit.score = 1.0 / (60.0 + rank as f64 + 1.0);
            if let Some(previous) = merged.get_mut(&key) {
                previous.score += hit.score;
                for source in hit.sources {
                    if !previous.sources.contains(&source) {
                        previous.sources.push(source);
                    }
                }
            } else {
                merged.insert(key, hit);
            }
        }
    }
    let mut results = merged.into_values().collect::<Vec<_>>();
    results.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.file_path.cmp(&right.file_path))
            .then_with(|| left.start_line.cmp(&right.start_line))
            .then_with(|| left.end_line.cmp(&right.end_line))
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_vectors_migrate_after_backup_and_cancelled_migration_preserves_schema() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("legacy.sqlite3");
        let db = Connection::open(&database).unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        db.execute(
            "INSERT INTO semantic_state(id,root,active) VALUES(1,?1,1)",
            [root.path().to_string_lossy().as_ref()],
        )
        .unwrap();
        db.execute("INSERT INTO generations(id,revision,resource_digest,contract) VALUES(1,7,'legacy-model',1)", []).unwrap();
        let evidence = Evidence {
            file_path: "saved.md".into(),
            start_line: 1,
            end_line: 1,
            content: "Preserved evidence".into(),
            content_hash: "fixed".into(),
            revision: 7,
            symbol: None,
            score: 0.0,
            sources: vec!["semantic".into()],
        };
        let mut vector = vec![0.0; 384];
        vector[0] = 1.0;
        let vector_bytes = encode(&vector).unwrap();
        insert(&db, 1, "original-identity", &evidence, &vector_bytes).unwrap();
        drop(db);
        assert!(Store::open_with_cancel(&database, root.path(), &|| true).is_err());
        let old = Connection::open(&database).unwrap();
        assert_eq!(
            old.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            old.query_row("SELECT vector FROM vectors WHERE id=1", [], |row| row
                .get::<_, Vec<u8>>(0))
                .unwrap(),
            vector_bytes
        );
        drop(old);
        let store = Store::open(&database, root.path()).unwrap();
        assert_eq!(
            store
                .db
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            2
        );
        let result = store.query(&vector, "legacy-model", 1, &|| false).unwrap();
        assert_eq!(result[0].content, evidence.content);
        assert_eq!(result[0].revision, 7);
        assert_eq!(
            store
                .db
                .query_row("SELECT identity FROM vectors WHERE id=1", [], |row| row
                    .get::<_, String>(
                    0
                ))
                .unwrap(),
            "original-identity"
        );
        let backups = fs::read_dir(root.path())
            .unwrap()
            .filter_map(|item| {
                let path = item.unwrap().path();
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("semantic-v1-before-")
                    .then_some(path)
            })
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 2);
        for backup in backups {
            let restored = Connection::open(backup).unwrap();
            assert_eq!(
                restored
                    .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                    .unwrap(),
                1
            );
            assert_eq!(
                restored
                    .query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))
                    .unwrap(),
                "ok"
            );
            assert_eq!(
                restored
                    .query_row("SELECT evidence FROM vectors WHERE id=1", [], |row| row
                        .get::<_, String>(
                        0
                    ))
                    .unwrap(),
                serde_json::to_string(&evidence).unwrap()
            );
        }
        let cache = ann::Cache::default();
        let first = cache.load(&store.db, 1, "legacy-model").unwrap();
        let second = cache.load(&store.db, 1, "legacy-model").unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        store
            .db
            .execute(
                "UPDATE neighbor_graphs SET data=zeroblob(1) WHERE generation=1",
                [],
            )
            .unwrap();
        assert!(!ann::healthy(&store.db, 1).unwrap());
        let readonly = Store::open_readonly(&database, root.path()).unwrap();
        assert!(
            readonly
                .query(&vector, "legacy-model", 1, &|| false)
                .unwrap_err()
                .to_string()
                .contains("SHA-256")
        );
        assert_eq!(
            store
                .db
                .query_row("SELECT active FROM semantic_state WHERE id=1", [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap(),
            1
        );
        ann::build(&store.db, 1, &|| false).unwrap();
        assert_eq!(
            readonly
                .query(&vector, "legacy-model", 1, &|| false)
                .unwrap()[0]
                .content,
            evidence.content
        );
    }

    #[test]
    fn semantic_writer_rechecks_workspace_after_lock_handoff() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("semantic.sqlite3");
        let mut store = Store::open(&path, root.path()).unwrap();
        let models = crate::inference::test_models();
        let checks = std::cell::Cell::new(0);
        let owner = Connection::open(&path).unwrap();
        owner
            .execute_batch("BEGIN IMMEDIATE; UPDATE semantic_state SET root='other';")
            .unwrap();
        let result = store.update(
            1,
            &[],
            &models,
            &|| {
                checks.set(checks.get() + 1);
                if checks.get() == 2 {
                    owner.execute_batch("COMMIT").unwrap();
                }
                false
            },
            &|_, _| {},
            &|| Ok(()),
        );
        assert!(owner.is_autocommit());
        assert_eq!(
            owner
                .query_row("SELECT active FROM semantic_state", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("workspace identity")
        );
        owner
            .execute(
                "UPDATE semantic_state SET root=?1",
                [root.path().to_string_lossy().as_ref()],
            )
            .unwrap();
        assert_eq!(
            store
                .update(1, &[], &models, &|| false, &|_, _| {}, &|| Ok(()))
                .unwrap()
                .generation,
            1
        );
    }

    #[test]
    fn semantic_reader_binds_owner_to_the_vector_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("semantic.sqlite3");
        let mut writer = Store::open(&path, root.path()).unwrap();
        let models = crate::inference::test_models();
        writer
            .update(1, &[], &models, &|| false, &|_, _| {}, &|| Ok(()))
            .unwrap();
        let reader = Store::open_readonly(&path, root.path()).unwrap();
        let owner = Connection::open(&path).unwrap();
        owner
            .execute_batch("UPDATE semantic_state SET root='other';")
            .unwrap();
        let mut query = [0.0; 384];
        query[0] = 1.0;
        let err = reader
            .query(&query, &models.bundle.digest, 10, &|| false)
            .unwrap_err();
        assert!(err.to_string().contains("workspace identity"), "{err}");
    }

    #[test]
    fn migration_does_not_upgrade_a_reassigned_workspace() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("semantic.sqlite3");
        let owner = Connection::open(&path).unwrap();
        owner.execute_batch(SCHEMA).unwrap();
        owner
            .pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        owner.pragma_update(None, "user_version", 1).unwrap();
        owner
            .execute(
                "INSERT INTO semantic_state(id,root) VALUES(1,?1)",
                [root.path().to_string_lossy().as_ref()],
            )
            .unwrap();
        owner
            .execute_batch("BEGIN IMMEDIATE; UPDATE semantic_state SET root='other';")
            .unwrap();
        let result = Store::open_with_cancel(&path, root.path(), &|| {
            if !owner.is_autocommit() {
                owner.execute_batch("COMMIT").unwrap();
            }
            false
        });
        assert!(owner.is_autocommit());
        assert_eq!(
            owner
                .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        let err = result.err().expect("should reject changed workspace");
        assert!(err.to_string().contains("workspace identity"), "{err}");
        assert!(!std::fs::read_dir(root.path()).unwrap().any(|item| {
            item.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("semantic-v1-before-")
        }));
    }

    #[test]
    fn semantic_cancels_while_waiting_for_writer_and_retries() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("semantic.sqlite3");
        let mut store = Store::open(&database, root.path()).unwrap();
        let models = crate::inference::test_models();
        let owner = Connection::open(&database).unwrap();
        owner.execute_batch("BEGIN IMMEDIATE").unwrap();
        store
            .db
            .busy_timeout(std::time::Duration::from_millis(500))
            .unwrap();
        let checks = std::cell::Cell::new(0);
        let error = store
            .update(
                1,
                &[],
                &models,
                &|| {
                    checks.set(checks.get() + 1);
                    checks.get() >= 3
                },
                &|_, _| panic!("no progress before a write lock"),
                &|| -> Result<()> { panic!("no activation") },
            )
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
        assert!(store.db.is_autocommit());
        assert!(!owner.is_autocommit());
        assert_eq!(
            status(&database, root.path()).unwrap().unwrap().generation,
            0
        );
        owner.execute_batch("ROLLBACK").unwrap();
        let first = store
            .update(1, &[], &models, &|| false, &|_, _| {}, &|| Ok(()))
            .unwrap();
        assert_eq!((first.generation, first.revision), (1, 1));
    }

    #[test]
    fn cancellation_during_final_validation_keeps_the_previous_generation() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("semantic.sqlite3");
        let mut store = Store::open(&database, root.path()).unwrap();
        let models = crate::inference::test_models();
        let digest = &models.bundle.digest;
        // Seed one unchanged chunk: the next revision can use the existing vector
        // without loading an external model, but must still build and activate its graph.
        let mut evidence = Evidence {
            file_path: "sample.md".into(),
            start_line: 1,
            end_line: 1,
            content: "sample".into(),
            content_hash: "fixed".into(),
            revision: 1,
            symbol: None,
            score: 0.0,
            sources: vec!["semantic".into()],
        };
        let mut vector = vec![0.0; 384];
        vector[0] = 1.0;
        store
            .db
            .execute(
                "INSERT INTO generations(revision,resource_digest,contract) VALUES(1,?1,?2)",
                params![digest, CONTRACT_VERSION],
            )
            .unwrap();
        insert(
            &store.db,
            1,
            &identity(&evidence, digest).unwrap(),
            &evidence,
            &encode(&vector).unwrap(),
        )
        .unwrap();
        ann::build(&store.db, 1, &|| false).unwrap();
        store
            .db
            .execute("UPDATE semantic_state SET active=1", [])
            .unwrap();
        let original = state(&store.db).unwrap().ann.unwrap().sha256;
        evidence.revision = 2;
        let next = [evidence];
        let cancel = std::cell::Cell::new(false);
        let result = store.update(2, &next, &models, &|| cancel.get(), &|_, _| {}, &|| {
            cancel.set(true);
            Ok(())
        });
        assert!(cancel.get(), "last validation was not reached");
        assert!(result.unwrap_err().to_string().contains("cancelled"));

        // Reopen independently: neither the new generation nor a half-built graph
        // may leak into queries or replace the previous active generation.
        let reopened = Store::open_readonly(&database, root.path()).unwrap();
        let persisted = state(&reopened.db).unwrap();
        assert_eq!(
            (persisted.generation, persisted.revision, persisted.vectors),
            (1, 1, 1)
        );
        assert_eq!(persisted.ann.unwrap().sha256, original);
        assert_eq!(
            reopened.query(&vector, digest, 1, &|| false).unwrap()[0].revision,
            1
        );
        drop(reopened);

        // A complete cached generation must respect the same cancellation boundary.
        cancel.set(false);
        let cached = store.update(1, &next, &models, &|| cancel.get(), &|_, _| {}, &|| {
            cancel.set(true);
            Ok(())
        });
        assert!(cancel.get());
        assert!(cached.unwrap_err().to_string().contains("cancelled"));

        let updated = store
            .update(2, &next, &models, &|| false, &|_, _| {}, &|| Ok(()))
            .unwrap();
        assert_eq!(
            (updated.generation, updated.revision, updated.vectors),
            (2, 2, 1)
        );
        assert_eq!(
            store.query(&vector, digest, 1, &|| false).unwrap()[0].revision,
            2
        );
    }

    #[test]
    fn stored_vectors_and_top_k_keep_positive_negative_and_tied_neighbors() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("semantic.sqlite3");
        let store = Store::open(&database, root.path()).unwrap();
        store
            .db
            .execute(
                "INSERT INTO generations(revision,resource_digest,contract) VALUES(3,'model-v1',1)",
                [],
            )
            .unwrap();
        store
            .db
            .execute("UPDATE semantic_state SET active=1", [])
            .unwrap();
        for (name, sign) in [("tied", 1.0), ("negative", -1.0), ("positive", 1.0)] {
            let evidence = Evidence {
                file_path: name.into(),
                start_line: 1,
                end_line: 1,
                content: name.into(),
                content_hash: "fixed".into(),
                revision: 3,
                symbol: None,
                score: 0.0,
                sources: vec!["semantic".into()],
            };
            let mut vector = vec![0.0; 384];
            vector[0] = sign;
            insert(&store.db, 1, name, &evidence, &encode(&vector).unwrap()).unwrap();
        }
        ann::build(&store.db, 1, &|| false).unwrap();
        let mut vector = vec![0.0; 384];
        vector[0] = 1.0;
        // The initial checks pass. Cancellation during hydration must not return a
        // partial set, and the same snapshot must remain usable on the next call.
        let polls = std::cell::Cell::new(0);
        let error = store
            .query(&vector, "model-v1", 2, &|| {
                polls.set(polls.get() + 1);
                polls.get() >= 4
            })
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"));
        let results = store.query(&vector, "model-v1", 2, &|| false).unwrap();
        assert_eq!(
            results
                .iter()
                .map(|hit| hit.file_path.as_str())
                .collect::<Vec<_>>(),
            vec!["positive", "tied"]
        );
        assert!(store.query(&vector, "changed-model", 2, &|| false).is_err());
        assert!(store.query(&vector, "model-v1", 2, &|| true).is_err());
        store
            .db
            .execute(
                "INSERT INTO generations(revision,resource_digest,contract) VALUES(4,'model-v2',1)",
                [],
            )
            .unwrap();
        store
            .db
            .execute("UPDATE semantic_state SET active=2", [])
            .unwrap();
        assert_eq!(
            store.query(&vector, "model-v1", 1, &|| false).unwrap()[0].file_path,
            "positive"
        );
        assert!(decode(&[0; 383 * 4]).is_err());
        vector[0] = f32::NAN;
        assert!(encode(&vector).is_err());
        drop(store);
        assert_eq!(
            status(&database, root.path()).unwrap().unwrap().generation,
            2
        );
        let other = root.path().join("unrelated.sqlite3");
        Connection::open(&other)
            .unwrap()
            .pragma_update(None, "user_version", 9)
            .unwrap();
        assert!(Store::open(&other, root.path()).is_err());
        assert_eq!(
            Connection::open(&other)
                .unwrap()
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            9
        );
    }
    #[test]
    fn reciprocal_rank_fusion_merges_sources_without_double_counting_duplicates() {
        let hit = Evidence {
            file_path: "a".into(),
            start_line: 1,
            end_line: 1,
            content: "same".into(),
            content_hash: "fixed".into(),
            revision: 1,
            symbol: None,
            score: 99.0,
            sources: vec!["lexical".into()],
        };
        let mut semantic = hit.clone();
        semantic.sources = vec!["semantic".into()];
        let merged = fuse(vec![hit.clone(), hit], vec![semantic]);
        assert_eq!(merged.len(), 1);
        assert!((merged[0].score - 2.0 / 61.0).abs() < 1e-12);
        assert_eq!(merged[0].sources, vec!["lexical", "semantic"]);
    }
}
