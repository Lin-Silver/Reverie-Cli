use crate::{ContextEngine, Evidence, Result, catalog, inference::LocalModels, inspect, semantic};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[cfg(test)]
#[test]
fn semantic_activation_does_not_overtake_a_structural_writer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir(&root).unwrap();
    let db = dir.path().join("context.sqlite3");
    let mut engine = ContextEngine::open(&root, &db).unwrap();
    engine.index(true).unwrap();
    let models = crate::inference::test_models();
    let writer = rusqlite::Connection::open(&db).unwrap();
    writer
        .execute_batch("BEGIN IMMEDIATE; UPDATE state SET revision=revision+1")
        .unwrap();
    let start = std::time::Instant::now();
    let result = engine.index_semantic(
        &models,
        &|| start.elapsed() > std::time::Duration::from_millis(300),
        &|_, _| {},
    );
    writer.execute_batch("ROLLBACK").unwrap();
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert!(
        engine
            .semantic_status()
            .unwrap()
            .is_none_or(|s| s.generation == 0)
    );
    engine
        .index_semantic(&models, &|| false, &|_, _| {})
        .unwrap();
    assert_eq!(engine.semantic_status().unwrap().unwrap().generation, 1);
}

impl ContextEngine {
    pub fn semantic_status(&self) -> Result<Option<semantic::IndexState>> {
        semantic::status(&self.semantic_path, &self.root)
    }

    pub fn semantic_status_for(&self, digest: &str) -> Result<Option<semantic::IndexState>> {
        semantic::status_for(&self.semantic_path, &self.root, digest)
    }

    pub fn index_semantic(
        &self,
        models: &LocalModels,
        cancelled: &impl Fn() -> bool,
        progress: &impl Fn(usize, usize),
    ) -> Result<Value> {
        let started = std::time::Instant::now();
        let database = self.catalog.connection().unchecked_transaction()?;
        let state = catalog::state(&database)?;
        state.require_structure()?;
        let mut statement=database.prepare("SELECT path,body,content_hash,rowid FROM files WHERE indexed=1 AND body IS NOT NULL ORDER BY path")?;
        let mut rows = statement.query([])?;
        let mut evidence = Vec::new();
        let mut sources = Vec::new();
        while let Some(row) = rows.next()? {
            if cancelled() {
                return Err("Semantic indexing cancelled.".into());
            }
            let path: String = row.get(0)?;
            let body: String = row.get(1)?;
            let hash: String = row.get(2)?;
            let id: i64 = row.get(3)?;
            inspect::verify_file(&self.root, &path, &hash)?;
            sources.push((path.clone(), hash.clone()));
            let lines = body.lines().collect::<Vec<_>>();
            let mut seen = BTreeSet::new();
            let chunks=database.prepare("SELECT start_line,end_line,symbol FROM chunks WHERE file_rowid=?1 ORDER BY CASE WHEN kind='MODULE' THEN 1 ELSE 0 END,start_line,end_line,symbol")?
                .query_map([id],|row|Ok((row.get::<_,u32>(0)?,row.get::<_,u32>(1)?,row.get::<_,String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for (start, end, symbol) in chunks {
                let end = end.min(start.saturating_add(71)).min(lines.len() as u32);
                if start == 0 || end < start || !seen.insert((start, end)) {
                    continue;
                }
                let content = lines[(start - 1) as usize..end as usize].join("\n");
                if content.trim().is_empty() {
                    continue;
                }
                evidence.push(Evidence {
                    file_path: path.clone(),
                    start_line: start,
                    end_line: end,
                    content,
                    content_hash: hash.clone(),
                    revision: state.revision,
                    symbol: Some(symbol),
                    score: 0.0,
                    sources: vec!["semantic".into()],
                });
            }
        }
        drop(rows);
        drop(statement);
        database.commit()?;
        let mut store =
            semantic::Store::open_with_cancel(&self.semantic_path, &self.root, cancelled)?;
        let index = store.update(
            state.revision,
            &evidence,
            models,
            cancelled,
            progress,
            &|| {
                // Keep structural writers out between the final revision check and
                // the semantic commit. Never hold this lock during inference.
                let guard = catalog::begin_immediate(self.catalog.connection(), cancelled)?;
                let current = catalog::ensure_revision(&guard, state.revision)?;
                current.require_structure()?;
                for (path, hash) in &sources {
                    if cancelled() {
                        return Err("Semantic indexing cancelled before activation.".into());
                    }
                    inspect::verify_file(&self.root, path, hash)?;
                }
                Ok(guard)
            },
        )?;
        Ok(
            json!({"backend":"rust","index":index,"elapsed_ms":started.elapsed().as_secs_f64()*1000.0,"models":models.status()?}),
        )
    }

    pub fn query_hybrid(
        &self,
        models: &LocalModels,
        input: &str,
        limit: usize,
        estimated_tokens: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Evidence>> {
        if cancelled() {
            return Err("Hybrid retrieval cancelled.".into());
        }
        let database = self.catalog.connection().unchecked_transaction()?;
        self.hybrid_snapshot(&database, models, input, limit, estimated_tokens, cancelled)
    }

    pub(super) fn hybrid_snapshot(
        &self,
        database: &rusqlite::Connection,
        models: &LocalModels,
        input: &str,
        limit: usize,
        estimated_tokens: usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Evidence>> {
        if input.trim().is_empty() || estimated_tokens == 0 {
            return Ok(Vec::new());
        }
        let state = catalog::state(database)?;
        state.require_structure()?;
        let revision = state.revision;
        let limit = limit.clamp(1, 200);
        let candidates = limit.max(16);
        let vector = models.embed(&[input.to_owned()], true, cancelled)?;
        let store = semantic::Store::open_readonly(&self.semantic_path, &self.root)?;
        let semantic = store.query_cached(
            &vector[0],
            &models.bundle.digest,
            (candidates * 4).min(200),
            cancelled,
            &self.neighbors,
        )?;
        let lexical = self.query_snapshot_with_cancel(
            database,
            input,
            (candidates * 4).min(200),
            usize::MAX,
            false,
            cancelled,
        )?;
        let mut current = Vec::new();
        for mut hit in semantic {
            if cancelled() {
                return Err("Hybrid retrieval cancelled.".into());
            }
            use rusqlite::OptionalExtension;
            let hash: Option<String> = database
                .query_row(
                    "SELECT content_hash FROM files WHERE path=?1 AND indexed=1",
                    [&hit.file_path],
                    |row| row.get(0),
                )
                .optional()?;
            if hash.as_ref() != Some(&hit.content_hash) {
                continue;
            }
            inspect::verify_file(&self.root, &hit.file_path, &hit.content_hash)?;
            hit.revision = revision;
            current.push(hit);
        }
        let mut fused = semantic::fuse(lexical, current);
        fused.truncate(candidates);
        let documents = fused
            .iter()
            .map(|hit| {
                format!(
                    "{}:{}\n{}\n{}",
                    hit.file_path,
                    hit.start_line,
                    hit.symbol.as_deref().unwrap_or_default(),
                    hit.content
                )
            })
            .collect::<Vec<_>>();
        let reranked = models.rerank(input, &documents, cancelled)?;
        if cancelled() {
            return Err("Hybrid retrieval cancelled.".into());
        }
        let mut remaining = estimated_tokens;
        let mut results = Vec::new();
        for (index, score) in reranked {
            if cancelled() {
                return Err("Hybrid retrieval cancelled.".into());
            }
            let mut hit = fused[index].clone();
            let cost = hit.content.chars().count() / 4;
            if cost > remaining {
                continue;
            }
            remaining -= cost;
            hit.score = score as f64;
            hit.sources.push("neural_rerank".into());
            results.push(hit);
            if results.len() >= limit {
                break;
            }
        }
        for hit in &results {
            if cancelled() {
                return Err("Hybrid retrieval cancelled before delivering evidence.".into());
            }
            inspect::verify_file(&self.root, &hit.file_path, &hit.content_hash)?;
        }
        if cancelled() {
            return Err("Hybrid retrieval cancelled before delivering evidence.".into());
        }
        Ok(results)
    }
}
