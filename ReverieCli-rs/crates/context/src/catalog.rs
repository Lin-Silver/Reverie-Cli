use crate::scan::{FileEntry, Result, relative_path};
use crate::text::subwords;
use rusqlite::{
    Connection, DropBehavior, ErrorCode, OpenFlags, OptionalExtension, Transaction,
    TransactionBehavior, params,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{Duration, Instant};

const SCHEMA_VERSION: i64 = 3;
const APPLICATION_ID: i64 = 0x52564345; // RVCE

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Chunk {
    pub name: String,
    pub symbol: String,
    pub kind: String,
    pub start_line: u32,
    pub end_line: u32,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub documentation: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub parent: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Reference {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub line: u32,
}

#[derive(Debug, Deserialize)]
pub struct Document {
    #[serde(flatten)]
    pub file: FileEntry,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub chunks: Vec<Chunk>,
    #[serde(default)]
    pub references: Vec<Reference>,
}

pub(crate) struct PreparedDocument {
    pub document: Document,
    pub body_subwords: Option<String>,
    pub chunk_search_fields: Vec<(String, String)>,
}

impl PreparedDocument {
    pub(crate) fn from_document(document: Document) -> Self {
        let body_subwords = document.body.as_deref().map(|body| subwords(&[body], 768));
        let chunk_search_fields = document
            .chunks
            .iter()
            .take(512)
            .map(|chunk| {
                let name = [
                    chunk.symbol.as_str(),
                    &chunk.name,
                    &subwords(&[&chunk.name], 512),
                    &chunk.kind.to_ascii_lowercase(),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
                let chunk_subwords = subwords(&[&chunk.symbol, &chunk.signature, &chunk.body], 192);
                (name, chunk_subwords)
            })
            .collect();
        Self {
            document,
            body_subwords,
            chunk_search_fields,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct State {
    pub root: String,
    pub revision: i64,
    pub analysis_version: i64,
}

impl State {
    pub(crate) fn structure_ready(&self) -> bool {
        self.revision > 0 && self.analysis_version == crate::ANALYSIS_VERSION
    }

    pub(crate) fn require_structure(&self) -> Result<()> {
        if self.revision == 0 {
            return Err("Context Engine must be indexed before lookup.".into());
        }
        if !self.structure_ready() {
            return Err("Incompatible Context analysis version; refresh the index with a compatible engine.".into());
        }
        Ok(())
    }
}

pub struct Catalog {
    db: Connection,
    rebuilding: bool,
}

fn pragma(db: &Connection, key: &str) -> rusqlite::Result<i64> {
    db.pragma_query_value(None, key, |row| row.get(0))
}

fn check_schema(db: &Connection) -> Result<()> {
    if pragma(db, "application_id")? != APPLICATION_ID
        || pragma(db, "user_version")? != SCHEMA_VERSION
    {
        return Err("Incompatible Reverie Context Engine database".into());
    }
    Ok(())
}

pub fn open_readonly(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path.canonicalize()?, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_secs(10))?;
    check_schema(&db)?;
    Ok(db)
}

pub fn state(db: &Connection) -> rusqlite::Result<State> {
    db.query_row(
        "SELECT root, revision, analysis_version FROM state WHERE id=1",
        [],
        |row| {
            Ok(State {
                root: row.get(0)?,
                revision: row.get(1)?,
                analysis_version: row.get(2)?,
            })
        },
    )
}

pub(crate) fn ensure_revision(db: &Connection, expected_revision: i64) -> Result<State> {
    let current = state(db)?;
    if current.analysis_version > crate::ANALYSIS_VERSION {
        return Err(
            "Context index requires a newer analysis version; refusing to downgrade.".into(),
        );
    }
    if current.revision != expected_revision {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "Context index changed while preparing an update; retry the index.",
        )
        .into());
    }
    Ok(current)
}

pub fn files(db: &Connection) -> rusqlite::Result<Vec<FileEntry>> {
    db.prepare("SELECT path, size, modified_ns, content_hash FROM files ORDER BY path")?
        .query_map([], |row| {
            Ok(FileEntry {
                path: row.get(0)?,
                size: row.get(1)?,
                modified_ns: row.get(2)?,
                content_hash: row.get(3)?,
            })
        })?
        .collect()
}

// SQLite's busy handler cannot borrow the caller's cancellation predicate.
// Only retry BEGIN IMMEDIATE, never a statement in a partially applied update.
// Restore the connection's original timeout before running any caller code.
pub(crate) fn begin_immediate<'db>(
    db: &'db Connection,
    cancelled: &impl Fn() -> bool,
) -> Result<Transaction<'db>> {
    let timeout = Duration::from_millis(pragma(db, "busy_timeout")?.try_into()?);
    let started = Instant::now();
    const CANCELLED: &str = "Context indexing cancelled while waiting for a writer.";
    let mut contended = false;
    loop {
        db.busy_timeout(Duration::ZERO)?;
        let attempt = Transaction::new_unchecked(db, TransactionBehavior::Immediate);
        db.busy_timeout(timeout)?;
        // A stop may arrive during the last sleep just as the other writer
        // releases its lock. Dropping a newly acquired transaction rolls it back.
        match attempt {
            Ok(transaction) if !contended || !cancelled() => return Ok(transaction),
            Ok(_) => return Err(CANCELLED.into()),
            Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => {
                contended = true;
                if cancelled() {
                    return Err(CANCELLED.into());
                }
                let remaining = timeout.saturating_sub(started.elapsed());
                if remaining.is_zero() {
                    return Err(error.into());
                }
                std::thread::sleep(remaining.min(Duration::from_millis(10)));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

impl Catalog {
    pub fn open(path: &Path, expected_root: &str) -> Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        // Canonical parents retain Windows' extended path prefix for nested
        // execution indexes instead of passing a MAX_PATH-limited SQLite name.
        let database_path = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()?
            .join(
                path.file_name()
                    .ok_or("Context database needs a filename.")?,
            );
        let path = database_path.as_path();
        let mut db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        if pragma(&db, "application_id")? == 0 {
            let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if pragma(&transaction, "application_id")? == 0 {
                let tables: i64 = transaction.query_row(
                    "SELECT count(*) FROM sqlite_schema WHERE type='table'",
                    [],
                    |row| row.get(0),
                )?;
                if tables != 0 || pragma(&transaction, "user_version")? != 0 {
                    return Err("Refusing to overwrite an unrelated SQLite database".into());
                }
                transaction.execute_batch(include_str!("schema.sql"))?;
                transaction.execute_batch(include_str!("references.sql"))?;
                transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
                transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            transaction.commit()?;
        }
        if pragma(&db, "application_id")? == APPLICATION_ID && pragma(&db, "user_version")? == 2 {
            let transaction = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if pragma(&transaction, "user_version")? == 2 {
                let owner: String =
                    transaction
                        .query_row("SELECT root FROM state WHERE id=1", [], |row| row.get(0))?;
                if !owner.is_empty() && owner != expected_root {
                    return Err("Context database belongs to another workspace.".into());
                }
                // A second read connection copies the latest committed snapshot while
                // BEGIN IMMEDIATE prevents another writer from changing that snapshot.
                let backup = tempfile::Builder::new()
                    .prefix("rust-context-v2-before-")
                    .suffix(".sqlite3")
                    .tempfile_in(
                        path.parent()
                            .filter(|parent| !parent.as_os_str().is_empty())
                            .unwrap_or(Path::new(".")),
                    )?;
                let (file, backup_path) = backup.keep()?;
                drop(file);
                let snapshot = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                snapshot.backup("main", &backup_path, None::<fn(rusqlite::backup::Progress)>)?;
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&backup_path)?
                    .sync_all()?;
                transaction.execute_batch(include_str!("migrate-v2.sql"))?;
                transaction.execute_batch(include_str!("references.sql"))?;
                transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            transaction.commit()?;
        }
        check_schema(&db)?;
        let journal: String = db.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        if journal != "wal" {
            db.pragma_update(None, "journal_mode", "WAL")?;
        }
        db.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-65536;",
        )?;
        Ok(Self {
            db,
            rebuilding: false,
        })
    }

    /// Fast path for `ContextEngine::fork()` on an already-validated database path.
    pub(crate) fn open_existing(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        check_schema(&db)?;
        db.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-65536;",
        )?;
        Ok(Self {
            db,
            rebuilding: false,
        })
    }

    pub fn connection(&self) -> &Connection {
        &self.db
    }

    pub fn begin(
        &mut self,
        root: &str,
        replace: bool,
        expected_revision: i64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        let mut transaction = begin_immediate(&self.db, cancelled)?;
        self.begin_update(root, replace, expected_revision)?;
        // Catalog owns the open transaction through apply / commit / rollback.
        transaction.set_drop_behavior(DropBehavior::Ignore);
        self.rebuilding = replace;
        Ok(())
    }

    fn begin_update(&self, root: &str, replace: bool, expected_revision: i64) -> Result<()> {
        let current = ensure_revision(&self.db, expected_revision)?;
        if !current.root.is_empty() && current.root != root {
            return Err("Context index is bound to a different workspace".into());
        }
        if replace {
            // Use FTS5's O(1) delete-all command instead of row-by-row contentless
            // tombstone deletion, and defer secondary reference index builds until
            // after bulk insert + graph::resolve().
            self.db.execute_batch(
                "DELETE FROM symbol_references; \
                 DROP INDEX IF EXISTS references_from; \
                 DROP INDEX IF EXISTS references_to; \
                 DROP INDEX IF EXISTS references_by_file; \
                 INSERT INTO chunk_search(chunk_search) VALUES('delete-all'); \
                 INSERT INTO content_search(content_search) VALUES('delete-all'); \
                 DELETE FROM chunks; \
                 DELETE FROM files;",
            )?;
        }
        if current.root.is_empty() {
            self.db
                .execute("UPDATE state SET root=?1 WHERE id=1", [root])?;
        }
        Ok(())
    }

    pub fn apply(&self, removed: &[String], documents: &[Document]) -> Result<()> {
        if self.db.is_autocommit() {
            return Err("Context index update has not started".into());
        }
        for path in removed {
            self.remove(path)?;
        }
        for document in documents {
            self.insert(document, None, None)?;
        }
        Ok(())
    }

    pub(crate) fn apply_prepared(&self, prepared: &PreparedDocument) -> Result<()> {
        if self.db.is_autocommit() {
            return Err("Context index update has not started".into());
        }
        self.insert(
            &prepared.document,
            prepared.body_subwords.as_deref(),
            Some(&prepared.chunk_search_fields),
        )
    }

    fn remove(&self, path: &str) -> rusqlite::Result<()> {
        let Some(rowid) = self
            .db
            .prepare_cached("SELECT rowid FROM files WHERE path=?1")?
            .query_row([path], |row| row.get::<_, i64>(0))
            .optional()?
        else {
            return Ok(());
        };
        self.db.prepare_cached("DELETE FROM chunk_search WHERE rowid IN (SELECT rowid FROM chunks WHERE file_rowid=?1)")?.execute([rowid])?;
        self.db
            .prepare_cached("DELETE FROM content_search WHERE rowid=?1")?
            .execute([rowid])?;
        self.db
            .prepare_cached("DELETE FROM symbol_references WHERE file_rowid=?1")?
            .execute([rowid])?;
        self.db
            .prepare_cached("DELETE FROM chunks WHERE file_rowid=?1")?
            .execute([rowid])?;
        self.db
            .prepare_cached("DELETE FROM files WHERE rowid=?1")?
            .execute([rowid])?;
        Ok(())
    }

    fn insert(
        &self,
        document: &Document,
        precomputed_body_subwords: Option<&str>,
        precomputed_chunks: Option<&[(String, String)]>,
    ) -> Result<()> {
        let file = &document.file;
        if relative_path(Path::new(&file.path))? != file.path {
            return Err(format!("Non-canonical index path: {}", file.path).into());
        }
        if !self.rebuilding {
            self.remove(&file.path)?;
        }
        let rowid = self
            .db
            .prepare_cached(
                "INSERT INTO files(path,size,modified_ns,indexed,content_hash,body) VALUES (?1,?2,?3,?4,?5,?6)",
            )?
            .insert(params![
                file.path,
                file.size,
                file.modified_ns,
                document.body.is_some()
                ,file.content_hash,document.body
            ])?;
        let Some(body) = &document.body else {
            return Ok(());
        };
        let body_subwords = match precomputed_body_subwords {
            Some(precomputed) => std::borrow::Cow::Borrowed(precomputed),
            None => std::borrow::Cow::Owned(subwords(&[body], 768)),
        };
        self.db
            .prepare_cached("INSERT INTO content_search(rowid,body,subwords) VALUES (?1,?2,?3)")?
            .execute(params![rowid, body, body_subwords.as_ref()])?;
        for (index, chunk) in document.chunks.iter().take(512).enumerate() {
            let precomputed = precomputed_chunks.and_then(|items| items.get(index));
            self.insert_chunk(rowid, chunk, precomputed)?;
            if let Some(parent) = &chunk.parent {
                self.insert_reference(
                    rowid,
                    &Reference {
                        source: parent.clone(),
                        target: chunk.symbol.clone(),
                        kind: "CONTAINS".into(),
                        line: chunk.start_line,
                    },
                )?;
            }
        }
        for reference in &document.references {
            self.insert_reference(rowid, reference)?;
        }
        Ok(())
    }

    fn insert_reference(&self, file_rowid: i64, reference: &Reference) -> Result<()> {
        self.db.prepare_cached("INSERT OR IGNORE INTO symbol_references(file_rowid,source_symbol,target_text,kind,line) VALUES (?1,?2,?3,?4,?5)")?.execute(params![file_rowid,reference.source,reference.target,reference.kind,reference.line])?;
        Ok(())
    }

    fn insert_chunk(
        &self,
        file_rowid: i64,
        chunk: &Chunk,
        precomputed: Option<&(String, String)>,
    ) -> Result<()> {
        if !matches!(
            chunk.kind.as_str(),
            "CLASS"
                | "ENUM"
                | "FUNCTION"
                | "INTERFACE"
                | "MACRO"
                | "METHOD"
                | "MODULE"
                | "NAMESPACE"
                | "PROPERTY"
                | "STRUCT"
                | "TRAIT"
                | "TYPE_ALIAS"
                | "VARIABLE"
                | "CONSTANT"
        ) {
            return Ok(());
        }
        let rowid = self.db.prepare_cached("INSERT INTO chunks(file_rowid,symbol,kind,start_line,end_line,body,name,signature,documentation,language,parent_symbol) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)")?
            .insert(params![file_rowid, chunk.symbol, chunk.kind, chunk.start_line.max(1), chunk.end_line.max(1),chunk.body,chunk.name,chunk.signature,chunk.documentation,chunk.language,chunk.parent])?;
        let name = match precomputed {
            Some((name, _)) => std::borrow::Cow::Borrowed(name.as_str()),
            None => std::borrow::Cow::Owned(
                [
                    chunk.symbol.as_str(),
                    &chunk.name,
                    &subwords(&[&chunk.name], 512),
                    &chunk.kind.to_ascii_lowercase(),
                ]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            ),
        };
        let chunk_subwords = match precomputed {
            Some((_, chunk_subwords)) => std::borrow::Cow::Borrowed(chunk_subwords.as_str()),
            None => std::borrow::Cow::Owned(subwords(
                &[&chunk.symbol, &chunk.signature, &chunk.body],
                192,
            )),
        };
        self.db.prepare_cached("INSERT INTO chunk_search(rowid,name,signature,documentation,body,subwords) VALUES (?1,?2,?3,?4,?5,?6)")?
            .execute(params![rowid, name.as_ref(), chunk.signature, chunk.documentation, chunk.body, chunk_subwords.as_ref()])?;
        Ok(())
    }

    pub fn commit(&mut self, cancelled: &impl Fn() -> bool) -> Result<State> {
        if self.db.is_autocommit() {
            return Err("Context index update has not started".into());
        }
        self.db.execute(
            "UPDATE state SET revision=revision+1,analysis_version=?1 WHERE id=1",
            [crate::ANALYSIS_VERSION],
        )?;
        crate::graph::resolve(&self.db, cancelled)?;
        if self.rebuilding {
            self.db.execute_batch(
                "CREATE INDEX IF NOT EXISTS references_from ON symbol_references(source_symbol); \
                 CREATE INDEX IF NOT EXISTS references_to ON symbol_references(target_symbol); \
                 CREATE INDEX IF NOT EXISTS references_by_file ON symbol_references(file_rowid);",
            )?;
        }
        let current = state(&self.db)?;
        // Stop before publishing, never reinterpret a successful COMMIT as cancelled.
        if cancelled() {
            return Err("Context indexing cancelled before commit.".into());
        }
        self.db.execute_batch("COMMIT")?;
        self.rebuilding = false;
        Ok(current)
    }

    pub fn rollback(&mut self) -> rusqlite::Result<()> {
        if !self.db.is_autocommit() {
            self.db.execute_batch("ROLLBACK")?;
        }
        self.rebuilding = false;
        Ok(())
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        let _ = self.rollback();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_wait_preserves_timeout_and_rejects_stale_revision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite3");
        let mut catalog = Catalog::open(&path, "project").unwrap();
        catalog.db.busy_timeout(Duration::from_millis(40)).unwrap();
        let owner = Connection::open(&path).unwrap();
        owner.execute_batch("BEGIN IMMEDIATE").unwrap();
        let started = Instant::now();
        let error = catalog.begin("project", true, 0, &|| false).unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<rusqlite::Error>()
                .unwrap()
                .sqlite_error_code(),
            Some(ErrorCode::DatabaseBusy)
        );
        assert!(started.elapsed() >= Duration::from_millis(40));
        assert_eq!(pragma(&catalog.db, "busy_timeout").unwrap(), 40);
        assert!(catalog.db.is_autocommit());

        // Simulate a competing writer publishing immediately before retry.
        catalog.db.busy_timeout(Duration::from_secs(1)).unwrap();
        let error = catalog
            .begin("project", true, 0, &|| {
                if !owner.is_autocommit() {
                    owner
                        .execute_batch("UPDATE state SET revision=1, root='project'; COMMIT")
                        .unwrap();
                }
                false
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("changed while preparing"),
            "{error}"
        );
        assert!(catalog.db.is_autocommit());
        assert_eq!(pragma(&catalog.db, "busy_timeout").unwrap(), 1000);
        assert_eq!(state(&owner).unwrap().revision, 1);
        assert!(catalog.begin("other", true, 1, &|| false).is_err());
        assert!(catalog.db.is_autocommit());
        assert_eq!(state(&owner).unwrap().root, "project");
        catalog.begin("project", true, 1, &|| false).unwrap();
        catalog.rollback().unwrap();
    }

    #[test]
    fn writer_wait_stop_during_handoff_releases_lock_before_update() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.sqlite3");
        let mut catalog = Catalog::open(&path, "project").unwrap();
        let owner = Connection::open(&path).unwrap();
        owner.execute_batch("BEGIN IMMEDIATE").unwrap();
        let error = catalog
            .begin("project", true, 0, &|| {
                if owner.is_autocommit() {
                    return true;
                }
                owner.execute_batch("ROLLBACK").unwrap();
                false
            })
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
        assert!(catalog.db.is_autocommit());
        assert_eq!(pragma(&catalog.db, "busy_timeout").unwrap(), 30_000);
        owner.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(state(&owner).unwrap().root.is_empty());
        owner.execute_batch("ROLLBACK").unwrap();
    }
}
