#![forbid(unsafe_code)]

mod ann;
mod catalog;
mod configurations;
mod documents;
mod evidence_window;
mod git_history;
mod graph;
pub mod inference;
mod ini;
mod inspect;
mod output;
mod parsing;
pub mod resources;
pub mod scan;
pub mod search;
pub mod semantic;
mod semantic_context;
mod text;

use catalog::{Catalog, PreparedDocument};
pub use output::{
    BoundedOutput, ModelContext, ModelFragment, bounded_output, render_model_context,
};
pub use scan::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, btree_map::Entry},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Instant,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub content: String,
    pub content_hash: String,
    pub revision: i64,
    pub symbol: Option<String>,
    pub score: f64,
    pub sources: Vec<String>,
}

pub struct ContextEngine {
    root: PathBuf,
    catalog: Catalog,
    parsers: parsing::Parsers,
    database_path: PathBuf,
    semantic_path: PathBuf,
    neighbors: Arc<ann::Cache>,
}

// Reparse v8 declarations, document boundaries and scoped references.
const ANALYSIS_VERSION: i64 = 9;

impl ContextEngine {
    pub fn fork(&self) -> Result<Self> {
        let catalog = Catalog::open_existing(&self.database_path)?;
        Ok(Self {
            root: self.root.clone(),
            catalog,
            parsers: parsing::Parsers::default(),
            database_path: self.database_path.clone(),
            semantic_path: self.semantic_path.clone(),
            neighbors: self.neighbors.clone(),
        })
    }
    pub fn from_database(database: &Path) -> Result<Self> {
        let db = catalog::open_readonly(database)?;
        let state = catalog::state(&db)?;
        if state.root.is_empty() {
            return Err("Context database has no indexed workspace.".into());
        }
        Self::open(Path::new(&state.root), database)
    }

    pub fn open(root: &Path, database: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err("Workspace must be a directory.".into());
        }
        let catalog = Catalog::open(database, &root.to_string_lossy())?;
        let state = catalog::state(catalog.connection())?;
        if !state.root.is_empty() && state.root != root.to_string_lossy() {
            return Err("Context database belongs to another workspace.".into());
        }
        Ok(Self {
            root,
            catalog,
            parsers: parsing::Parsers::default(),
            database_path: database.canonicalize()?,
            semantic_path: database.canonicalize()?.with_extension("semantic.sqlite3"),
            neighbors: Arc::new(ann::Cache::default()),
        })
    }

    pub fn status(&self) -> Result<Value> {
        // Structural status is one snapshot; semantic status is read separately.
        let (state, files, symbols, references) = {
            let db = self.catalog.connection().unchecked_transaction()?;
            let state = catalog::state(&db)?;
            let files: i64 = db.query_row("SELECT count(*) FROM files", [], |row| row.get(0))?;
            let symbols: i64 = db.query_row(
                "SELECT count(*) FROM chunks WHERE kind!='MODULE' OR signature!=''",
                [],
                |row| row.get(0),
            )?;
            let references: i64 =
                db.query_row("SELECT count(*) FROM symbol_references", [], |row| {
                    row.get(0)
                })?;
            (state, files, symbols, references)
        };
        let (semantic_index, semantic_error) = match self.semantic_status() {
            Ok(state) => (json!(state), String::new()),
            Err(error) => (Value::Null, error.to_string()),
        };
        Ok(
            json!({"ready":state.revision>0,"indexing":false,"files":files,"symbols":symbols,"references":references,"analysis_version":state.analysis_version,"structure_ready":state.structure_ready(),"backend":"rust","revision":state.revision,"progress":if state.revision>0{100}else{0},"label":if state.revision>0{"Ready"}else{"Not indexed"},"automatic_retrieval":true,"available":true,"semantic_index":semantic_index,"semantic_index_error":semantic_error,"semantic":{"available":false,"status":"resource_not_installed"}}),
        )
    }

    pub fn index(&mut self, rebuild: bool) -> Result<Value> {
        self.index_with_cancel(rebuild, &|| false)
    }

    pub fn index_with_cancel(
        &mut self,
        rebuild: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        let started = Instant::now();
        // Pair the baseline paths with their revision before walking the disk.
        // Do not keep a SQLite read transaction open during the file scan.
        let (state, previous) = {
            let db = self.catalog.connection().unchecked_transaction()?;
            let state = catalog::state(&db)?;
            if state.analysis_version > ANALYSIS_VERSION {
                return Err(
                    "Context index requires a newer analysis version; refusing to downgrade."
                        .into(),
                );
            }
            let previous = if rebuild || state.analysis_version < ANALYSIS_VERSION {
                None
            } else {
                Some(catalog::files(&db)?)
            };
            (state, previous)
        };
        let previous_map = previous.as_ref().map(|entries| {
            entries
                .iter()
                .map(|entry| (entry.path.as_str(), entry))
                .collect::<HashMap<_, _>>()
        });
        // On a full rebuild, defer file read + SHA-256 to the parallel parse
        // stage so every file is read and hashed only once.
        let candidates = scan::files_with_previous(
            &self.root,
            &scan::default_options(&self.root)?,
            previous_map.as_ref(),
            previous_map.is_some(),
            cancelled,
        )?;
        drop(previous_map);
        if cancelled() {
            return Err("Context indexing cancelled.".into());
        }
        let scanned = candidates.len();
        let rebuild = previous.is_none();
        let (changed, removed) = match previous {
            Some(previous) => scan::changes(previous, candidates),
            None => (candidates, Vec::new()),
        };
        let mut indexed = 0;
        let mut skipped = 0;
        let mut revision = state.revision;
        if !changed.is_empty() || !removed.is_empty() || revision == 0 || rebuild {
            self.catalog.begin(
                self.root
                    .to_str()
                    .ok_or("Workspace path must be Unicode.")?,
                rebuild,
                revision,
                cancelled,
            )?;
            let update = (|| {
                for path in &removed {
                    if cancelled() {
                        return Err("Context indexing cancelled during file removal.".into());
                    }
                    self.catalog.apply(std::slice::from_ref(path), &[])?;
                }
                let workers = std::thread::available_parallelism()
                    .map(|count| count.get())
                    .unwrap_or(1)
                    .min(8);
                if changed.len() >= 16 && workers > 1 {
                    let root = &self.root;
                    let next = AtomicUsize::new(0);
                    let stop = AtomicBool::new(false);
                    let apply_result: Result<()> = std::thread::scope(|scope| {
                        let (tx, rx) =
                            std::sync::mpsc::sync_channel::<Result<PreparedDocument>>(workers * 8);
                        let mut handles = Vec::with_capacity(workers);
                        for _ in 0..workers {
                            let tx = tx.clone();
                            let next_ref = &next;
                            let stop_ref = &stop;
                            let files_ref = &changed;
                            handles.push(scope.spawn(move || {
                                let mut parsers = parsing::Parsers::default();
                                loop {
                                    if stop_ref.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    let index = next_ref.fetch_add(1, Ordering::Relaxed);
                                    let Some(file) = files_ref.get(index) else {
                                        break;
                                    };
                                    let item = parsers
                                        .document(root, file.clone())
                                        .map(PreparedDocument::from_document);
                                    let is_err = item.is_err();
                                    if is_err {
                                        stop_ref.store(true, Ordering::Relaxed);
                                    }
                                    if tx.send(item).is_err() || is_err {
                                        break;
                                    }
                                }
                            }));
                        }
                        drop(tx);
                        let mut outcome: Result<()> = Ok(());
                        for item in &rx {
                            if cancelled() {
                                stop.store(true, Ordering::Relaxed);
                                outcome = Err("Context indexing cancelled.".into());
                                break;
                            }
                            match item {
                                Ok(prepared) => {
                                    if prepared.document.body.is_some() {
                                        indexed += 1;
                                    } else {
                                        skipped += 1;
                                    }
                                    if let Err(error) = self.catalog.apply_prepared(&prepared) {
                                        stop.store(true, Ordering::Relaxed);
                                        outcome = Err(error);
                                        break;
                                    }
                                }
                                Err(error) => {
                                    stop.store(true, Ordering::Relaxed);
                                    outcome = Err(error);
                                    break;
                                }
                            }
                        }
                        // Drop receiver before joining workers so no sender can block on a full channel.
                        drop(rx);
                        for handle in handles {
                            if handle.join().is_err() && outcome.is_ok() {
                                outcome = Err("Context parser worker panicked.".into());
                            }
                        }
                        outcome
                    });
                    apply_result?;
                } else {
                    for file in changed {
                        if cancelled() {
                            return Err("Context indexing cancelled.".into());
                        }
                        let document = self.parsers.document(&self.root, file)?;
                        if document.body.is_some() {
                            indexed += 1;
                        } else {
                            skipped += 1;
                        }
                        self.catalog.apply(&[], &[document])?;
                    }
                }
                if cancelled() {
                    return Err("Context indexing cancelled.".into());
                }
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
                    self.catalog.commit(cancelled)?.revision,
                )
            })();
            match update {
                Ok(value) => revision = value,
                Err(error) => {
                    self.catalog.rollback()?;
                    return Err(error);
                }
            }
        } else {
            // An unchanged scan cannot report an older revision after another
            // writer published something outside its inventory.
            catalog::ensure_revision(self.catalog.connection(), revision)?;
        }
        Ok(
            json!({"backend":"rust","revision":revision,"scanned":scanned,"indexed":indexed,"skipped":skipped,"removed":removed.len(),"elapsed_ms":started.elapsed().as_secs_f64()*1000.0}),
        )
    }

    pub fn paths(&self, prefix: &str, limit: u32) -> Result<Vec<String>> {
        Ok(search::paths(
            self.catalog.connection(),
            prefix,
            limit.clamp(1, 200),
        )?)
    }

    pub fn query(
        &self,
        input: &str,
        limit: usize,
        estimated_tokens: usize,
    ) -> Result<Vec<Evidence>> {
        self.query_with_cancel(input, limit, estimated_tokens, &|| false)
    }

    pub fn query_with_cancel(
        &self,
        input: &str,
        limit: usize,
        estimated_tokens: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Evidence>> {
        let db = self.catalog.connection().unchecked_transaction()?;
        self.query_snapshot_with_cancel(&db, input, limit, estimated_tokens, true, cancelled)
    }

    fn query_snapshot_with_cancel(
        &self,
        db: &rusqlite::Connection,
        input: &str,
        limit: usize,
        estimated_tokens: usize,
        verify: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Evidence>> {
        let check_cancelled = || {
            if cancelled() {
                Err::<(), _>("Context query cancelled.")
            } else {
                Ok(())
            }
        };
        check_cancelled()?;
        let input = input.trim();
        if input.is_empty() || estimated_tokens == 0 {
            return Ok(Vec::new());
        }
        let state = catalog::state(db)?;
        if state.revision == 0 {
            return Err("Context Engine is not indexed. Run index first.".into());
        }
        let weights: Vec<(String, f64)> = input
            .split_whitespace()
            .map(|word| (word.to_owned(), 1.0))
            .collect();
        let mut hits = search::ranked(db, &weights, limit.clamp(1, 200) * 3, true)?;
        check_cancelled()?;
        hits.extend(search::literal_indexed(db, input, limit.clamp(1, 200) * 3)?);
        check_cancelled()?;
        hits.extend(search::han_keyword_matches(
            db,
            input,
            limit.clamp(1, 200) * 3,
        )?);
        check_cancelled()?;
        if hits.is_empty() {
            hits = search::han_phrase_fallback(db, input, limit.clamp(1, 200) * 3)?;
            check_cancelled()?;
        }
        hits.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.file_path.cmp(&right.file_path))
                .then_with(|| left.start_line.cmp(&right.start_line))
        });
        let mut evidence = Vec::new();
        let mut remaining = estimated_tokens;
        let mut narrow = evidence_window::LastResort::default();
        let mut source =
            db.prepare_cached("SELECT body,content_hash FROM files WHERE path=? AND indexed=1")?;
        // Only retain one owned SQL body, and only for this read snapshot.
        let mut loaded = None::<(String, String, String)>;
        let mut verified = BTreeMap::<String, (String, bool)>::new();
        for hit in hits {
            check_cancelled()?;
            if loaded
                .as_ref()
                .is_none_or(|(path, _, _)| path != &hit.file_path)
            {
                drop(loaded.take());
                let (body, hash) =
                    source.query_row([&hit.file_path], |row| Ok((row.get(0)?, row.get(1)?)))?;
                loaded = Some((hit.file_path.clone(), body, hash));
            }
            let (_, body, hash) = loaded
                .as_ref()
                .expect("Evidence file loaded from its snapshot.");
            if verify {
                match verified.entry(hit.file_path.clone()) {
                    Entry::Vacant(entry) => {
                        inspect::verify_file(&self.root, &hit.file_path, hash)?;
                        entry.insert((hash.clone(), false));
                    }
                    Entry::Occupied(mut entry) => {
                        let (verified_hash, reused) = entry.get_mut();
                        if verified_hash != hash {
                            return Err(
                                "Context file identity changed in its read snapshot.".into()
                            );
                        }
                        *reused = true;
                    }
                }
            }
            let Some((start, end, content)) = evidence_window::select(body, &hit, input) else {
                continue;
            };
            if evidence.iter().any(|previous: &Evidence| {
                previous.file_path == hit.file_path
                    && previous.start_line == start
                    && previous.end_line == end
            }) {
                continue;
            }
            let cost = content.chars().count() / 4;
            let candidate = || Evidence {
                file_path: hit.file_path,
                start_line: start,
                end_line: end,
                content,
                content_hash: hash.clone(),
                revision: state.revision,
                symbol: hit.symbol,
                score: hit.score,
                sources: vec!["lexical".into()],
            };
            if cost > remaining {
                if remaining > 0 && evidence.is_empty() && narrow.selected.is_none() {
                    narrow.consider(candidate(), body, input, remaining);
                }
                continue;
            }
            remaining -= cost;
            evidence.push(candidate());
            if evidence.len() >= limit.clamp(1, 200) {
                break;
            }
        }
        if evidence.is_empty() {
            evidence.extend(narrow.selected);
        }
        // Verify reused files again just before publishing evidence so an
        // intervening edit cannot be hidden by reusing earlier validation.
        // A file encountered only once already received its normal raw check.
        if verify {
            for (path, (hash, reused)) in verified {
                check_cancelled()?;
                if reused {
                    inspect::verify_file(&self.root, &path, &hash)?;
                }
            }
        }
        check_cancelled()?;
        Ok(evidence)
    }
}

pub fn database_status(database: &Path) -> Result<Value> {
    let connection = catalog::open_readonly(database)?;
    let db = connection.unchecked_transaction()?;
    let state = catalog::state(&db)?;
    Ok(
        json!({"backend":"rust","root":state.root,"revision":state.revision,"ready":state.revision>0,"analysis_version":state.analysis_version,"structure_ready":state.structure_ready(),"files":db.query_row("SELECT count(*) FROM files",[],|row|row.get::<_,i64>(0))?,"symbols":db.query_row("SELECT count(*) FROM chunks WHERE kind!='MODULE' OR signature!=''",[],|row|row.get::<_,i64>(0))?}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn directory() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn catalog_cancels_while_waiting_for_writer_and_retries() {
        let dir = directory();
        let project = dir.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("source.md"), "original").unwrap();
        let database = dir.path().join("context.sqlite3");
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        let before = engine.index(false).unwrap()["revision"].clone();
        fs::remove_file(project.join("source.md")).unwrap();
        let owner = rusqlite::Connection::open(&database).unwrap();
        owner.execute_batch("BEGIN IMMEDIATE").unwrap();
        engine
            .catalog
            .connection()
            .busy_timeout(std::time::Duration::from_millis(500))
            .unwrap();

        // The empty workspace scan sees only the root. Do not cancel until
        // the writer is contended; the owner never releases it during this call.
        let checks = std::cell::Cell::new(0);
        let error = engine
            .index_with_cancel(false, &|| {
                checks.set(checks.get() + 1);
                checks.get() >= 3
            })
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
        assert!(engine.catalog.connection().is_autocommit());
        assert!(!owner.is_autocommit());
        let status = database_status(&database).unwrap();
        assert_eq!(status["revision"], before);
        assert_eq!(status["files"], 1);
        owner.execute_batch("ROLLBACK").unwrap();
        assert_eq!(engine.index(false).unwrap()["removed"], 1);
        assert_eq!(database_status(&database).unwrap()["files"], 0);
    }

    fn other_writer_is_active(probe: &rusqlite::Connection) -> bool {
        match probe.execute_batch("BEGIN IMMEDIATE") {
            Ok(()) => {
                probe.execute_batch("ROLLBACK").unwrap();
                false
            }
            Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
                true
            }
            Err(error) => panic!("unexpected writer probe: {error}"),
        }
    }

    #[test]
    fn stop_during_batch_removal_never_reaches_the_last_delete() {
        let dir = directory();
        let project = dir.path().join("project");
        let grouped = project.join("group");
        fs::create_dir_all(&grouped).unwrap();
        for i in 0..4 {
            fs::write(grouped.join(format!("{i}.md")), format!("original {i}")).unwrap();
        }
        let database = dir.path().join("context.sqlite3");
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        engine.index(false).unwrap();
        let before = database_status(&database).unwrap();
        let probe = rusqlite::Connection::open(&database).unwrap();
        probe.busy_timeout(std::time::Duration::ZERO).unwrap();
        fs::rename(&grouped, dir.path().join("outside")).unwrap();
        // A guard makes accidental execution of the last delete observable,
        // even if the transaction is rolled back later.
        probe
            .execute_batch(
                "CREATE TRIGGER reached_last_delete BEFORE DELETE ON files
             WHEN (SELECT count(*) FROM files) = 1
             BEGIN SELECT RAISE(ABORT, 'unexpected last delete'); END;",
            )
            .unwrap();
        let locked = std::cell::Cell::new(0);
        let error = engine
            .index_with_cancel(false, &|| {
                if other_writer_is_active(&probe) {
                    locked.set(locked.get() + 1);
                }
                // Let the first removal go ahead, stop before the next.
                locked.get() >= 2
            })
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
        assert_eq!(database_status(&database).unwrap(), before);
        assert_eq!(
            probe
                .query_row("SELECT count(*) FROM files", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            4
        );
        probe
            .execute_batch("DROP TRIGGER reached_last_delete")
            .unwrap();
        drop(engine);
        let mut reopened = ContextEngine::open(&project, &database).unwrap();
        let retry = reopened.index(false).unwrap();
        assert_eq!(retry["removed"], 4);
        assert_eq!(retry["revision"], before["revision"].as_i64().unwrap() + 1);
        assert_eq!(database_status(&database).unwrap()["files"], 0);
    }

    #[test]
    fn structural_stop_during_graph_resolution_rolls_back() {
        check_structural_stop(true, "resolution");
    }

    #[test]
    fn structural_stop_before_final_publication_rolls_back() {
        check_structural_stop(false, "commit");
    }

    fn check_structural_stop(replace: bool, phase: &str) {
        let dir = directory();
        let project = dir.path().join("project");
        fs::create_dir_all(&project).unwrap();
        let source = project.join("source.rs");
        fs::write(&source, "fn original() {}").unwrap();
        let database = dir.path().join("context.sqlite3");
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        engine.index(false).unwrap();
        let before = database_status(&database).unwrap();
        let probe = rusqlite::Connection::open(&database).unwrap();
        probe.busy_timeout(std::time::Duration::ZERO).unwrap();

        // Poll the real write lock, not the number of directory scan steps.
        // Both operations now have a pre-file and a post-apply check.
        // Deleting the last file leaves no graph, so it exercises the commit guard.
        if replace {
            fs::write(
                &source,
                "fn replacement() {} fn caller() { replacement(); }",
            )
            .unwrap();
        } else {
            fs::remove_file(&source).unwrap();
        }
        let locked = std::cell::Cell::new(0);
        let stop = std::cell::Cell::new(false);
        let result = engine.index_with_cancel(false, &|| {
            if stop.get() {
                return true;
            }
            if other_writer_is_active(&probe) {
                locked.set(locked.get() + 1);
            }
            // Arm the stop just after the final pre-commit poll.
            if locked.get() == 2 {
                stop.set(true);
            }
            false
        });
        assert!(stop.get(), "failed to inject a stop before {phase}");
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("cancelled") && error.contains(phase),
            "{error}"
        );
        assert_eq!(database_status(&database).unwrap(), before);
        let body: String = probe
            .query_row("SELECT body FROM files WHERE path='source.rs'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(body, "fn original() {}");
        assert!(engine.catalog.connection().is_autocommit());

        drop(engine);
        let mut reopened = ContextEngine::open(&project, &database).unwrap();
        let retry = reopened.index(false).unwrap();
        assert_eq!(retry["removed"], i64::from(!replace));
        assert_eq!(retry["revision"], before["revision"].as_i64().unwrap() + 1);
        assert_eq!(
            database_status(&database).unwrap()["files"],
            i64::from(replace)
        );
    }

    #[test]
    fn cancelled_incremental_update_rolls_back_partial_catalog_changes() {
        let dir = directory();
        let project = dir.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("a.txt"), "original a").unwrap();
        fs::write(project.join("b.txt"), "original b").unwrap();
        let database = dir.path().join("context.sqlite3");
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        let revision = engine.index(false).unwrap()["revision"].clone();
        fs::write(project.join("a.txt"), "changed a").unwrap();
        fs::write(project.join("b.txt"), "changed b").unwrap();
        let checks = std::cell::Cell::new(0);
        assert!(
            engine
                .index_with_cancel(false, &|| {
                    checks.set(checks.get() + 1);
                    checks.get() >= 5
                })
                .is_err()
        );
        assert_eq!(engine.status().unwrap()["revision"], revision);
        fs::write(project.join("a.txt"), "original a").unwrap();
        fs::write(project.join("b.txt"), "original b").unwrap();
        assert_eq!(
            engine.query("original a", 10, 12000).unwrap()[0].content,
            "original a"
        );
        drop(engine);
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        fs::write(project.join("b.txt"), "successful retry").unwrap();
        assert!(
            engine.index(false).unwrap()["revision"].as_i64().unwrap() > revision.as_i64().unwrap()
        );
        assert_eq!(
            engine.query("successful retry", 10, 12000).unwrap()[0].content,
            "successful retry"
        );
    }

    #[test]
    fn persists_evidence_and_updates_changed_renamed_deleted_and_stale_files() {
        let dir = directory();
        let project = dir.path().join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("logic.rs"),
            "pub fn save_game() {\n    println!(\"quest_marker\");\n}\n",
        )
        .unwrap();
        let narrative = (0..130)
            .map(|line| {
                if line == 92 {
                    "飞船失去动力，必须修复燃料阀门。".into()
                } else {
                    format!("narrative line {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(project.join("chapter.txt"), narrative).unwrap();
        let database = dir.path().join("index.sqlite3");
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        assert_eq!(engine.index(false).unwrap()["scanned"], 2);
        let query = engine.query("save_game", 10, 12000).unwrap();
        assert!(!query.is_empty());
        assert!(query[0].content.contains("save_game"));
        let query = engine.query("飞船失去动力", 10, 12000).unwrap();
        assert!(!query.is_empty());
        assert!(query.iter().any(|hit| hit.content.contains("飞船失去动力")));
        assert!(query.iter().all(|hit| hit.end_line - hit.start_line < 72));
        let revision = engine.status().unwrap()["revision"].clone();
        drop(engine);
        let mut engine = ContextEngine::open(&project, &database).unwrap();
        assert_eq!(engine.index(false).unwrap()["indexed"], 0);
        assert_eq!(engine.status().unwrap()["revision"], revision);
        fs::write(
            project.join("logic.rs"),
            "pub fn save_game() { println!(\"changed_game\"); }",
        )
        .unwrap();
        assert!(engine.query("save_game", 10, 12000).is_err());
        assert_eq!(engine.index(false).unwrap()["indexed"], 1);
        assert!(
            engine.query("changed_game", 10, 12000).unwrap()[0]
                .content
                .contains("changed_game")
        );
        fs::rename(project.join("logic.rs"), project.join("renamed.rs")).unwrap();
        assert_eq!(engine.index(false).unwrap()["removed"], 1);
        assert_eq!(engine.paths("logic", 10).unwrap().len(), 0);
        assert_eq!(engine.paths("renamed", 10).unwrap().len(), 1);
        fs::remove_file(project.join("renamed.rs")).unwrap();
        assert_eq!(engine.index(false).unwrap()["removed"], 1);
        assert!(engine.query("save_game", 10, 12000).unwrap().is_empty());
        assert!(engine.query("飞船失去动力", 10, 0).unwrap().is_empty());
    }

    #[test]
    fn git_parent_exclusion_and_nested_negation_follow_git_directory_semantics() {
        let dir = directory();
        for path in ["ignored", "nested"] {
            fs::create_dir_all(dir.path().join(path)).unwrap();
        }
        fs::write(dir.path().join("ignored/keep.rs"), "pub fn inside() {}\n").unwrap();
        fs::write(dir.path().join("nested/keep.rs"), "pub fn kept() {}\n").unwrap();
        fs::write(
            dir.path().join("nested/remove.rs"),
            "pub fn excluded() {}\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(".gitignore"),
            "ignored/\n!ignored/keep.rs\n*.rs\n",
        )
        .unwrap();
        fs::write(dir.path().join("nested/.gitignore"), "!keep.rs\n").unwrap();
        let paths = scan::files(dir.path(), &scan::default_options(dir.path()).unwrap())
            .unwrap()
            .into_iter()
            .map(|file| file.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["nested/keep.rs"]);
        fs::write(
            dir.path().join(".gitignore"),
            "ignored/*\n!ignored/\n!ignored/keep.rs\n*.rs\n!ignored/keep.rs\n",
        )
        .unwrap();
        let paths = scan::files(dir.path(), &scan::default_options(dir.path()).unwrap())
            .unwrap()
            .into_iter()
            .map(|file| file.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["ignored/keep.rs", "nested/keep.rs"]);
    }
}
