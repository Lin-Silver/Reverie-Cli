use crate::{ContextEngine, Evidence, Result, catalog};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, Serialize)]
pub struct Symbol {
    pub qualified_name: String,
    pub name: String,
    pub kind: String,
    pub file_path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub language: String,
    pub signature: String,
    pub documentation: String,
    pub parent: Option<String>,
    pub content_hash: String,
}

impl Symbol {
    fn row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            qualified_name: row.get(0)?,
            name: row.get(1)?,
            kind: row.get(2)?,
            file_path: row.get(3)?,
            start_line: row.get(4)?,
            end_line: row.get(5)?,
            language: row.get(6)?,
            signature: row.get(7)?,
            documentation: row.get(8)?,
            parent: row.get(9)?,
            content_hash: row.get(10)?,
        })
    }
}

const SYMBOL_FIELDS: &str = "c.symbol,c.name,c.kind,f.path,c.start_line,c.end_line,c.language,c.signature,c.documentation,c.parent_symbol,f.content_hash";

#[derive(Debug, Serialize)]
pub struct Reference {
    pub from_symbol: String,
    pub target_text: String,
    pub to_symbol: Option<String>,
    pub dep_type: String,
    pub file_path: String,
    pub line: u32,
    pub resolution: String,
    pub content_hash: String,
    pub depth: usize,
}

pub(crate) fn verify_file(root: &Path, path: &str, hash: &str) -> Result<()> {
    let path = root.join(path).canonicalize()?;
    if !path.starts_with(root) {
        return Err("Indexed file now resolves outside its workspace.".into());
    }
    const LIMIT: u64 = 1024 * 1024;
    const STALE: &str =
        "Context file changed since indexing; refresh the index before using its evidence.";
    let file = File::open(path)?;
    if hash.is_empty() {
        // The inventory keeps over-limit paths without hashing them. A
        // repeated refresh will not make those files eligible for evidence.
        if file.metadata()?.len() > LIMIT {
            return Err("Context file exceeds the 1 MiB indexing limit; split it into smaller files to retrieve evidence.".into());
        }
        return Err(STALE.into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT || crate::scan::hash_bytes(&bytes) != hash {
        return Err(STALE.into());
    }
    Ok(())
}

fn symbols(db: &Connection, query: &str, kind: &str, limit: usize) -> Result<Vec<Symbol>> {
    let pattern = format!(
        "%{}%",
        query
            .replace('\\', "\\\\")
            .replace('_', "\\_")
            .replace('%', "\\%")
    );
    let kind = kind.to_ascii_uppercase();
    let sql = format!(
        "SELECT {SYMBOL_FIELDS} FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE (c.kind!='MODULE' OR c.signature!='') AND (c.symbol LIKE ?1 ESCAPE '\\' OR c.name LIKE ?1 ESCAPE '\\') AND (?2='ALL' OR c.kind=?2) ORDER BY CASE WHEN c.symbol=?4 THEN 0 WHEN c.name=?4 THEN 1 ELSE 2 END,c.symbol,f.path,c.start_line,c.rowid LIMIT ?3"
    );
    Ok(db
        .prepare(&sql)?
        .query_map(
            params![pattern, kind, limit.clamp(1, 200) as i64, query],
            Symbol::row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn select_symbol(db: &Connection, query: &str) -> Result<Symbol> {
    let found = symbols(db, query, "all", 200)?;
    if let Some(symbol) = found.iter().find(|symbol| symbol.qualified_name == query) {
        let identical = found
            .iter()
            .filter(|candidate| candidate.qualified_name == query)
            .count();
        if identical == 1 {
            return Ok(symbol.clone());
        }
    }
    let exact = found
        .iter()
        .filter(|symbol| {
            symbol.qualified_name == query
                || symbol.name == query
                || symbol.qualified_name.ends_with(&format!(".{query}"))
        })
        .cloned()
        .collect::<Vec<_>>();
    let mut candidates = if exact.is_empty() { found } else { exact };
    if candidates.len() != 1 {
        return Err(format!(
            "Symbol selection is {}. Use a qualified name; candidates: {}",
            if candidates.is_empty() {
                "missing"
            } else {
                "ambiguous"
            },
            candidates
                .iter()
                .map(|symbol| format!(
                    "{} ({}:{})",
                    symbol.qualified_name, symbol.file_path, symbol.start_line
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )
        .into());
    }
    Ok(candidates.remove(0))
}

fn markdown_parent(db: &Connection, symbol: &Symbol, parent: &str) -> Result<Option<Symbol>> {
    // Document qualified names are not unique. Recover the structural parent
    // position from the same indexed body, not a global name match.
    let body: Option<String> = db
        .query_row(
            "SELECT body FROM files WHERE path=?1 AND content_hash=?2 AND indexed=1 AND body IS NOT NULL",
            params![symbol.file_path, symbol.content_hash],
            |row| row.get(0),
        )
        .optional()?;
    let Some(line) = body
        .as_deref()
        .and_then(|body| crate::documents::parent_line(body, symbol.start_line))
    else {
        return Ok(None);
    };
    let sql = format!(
        "SELECT {SYMBOL_FIELDS} FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE f.path=?1 AND f.content_hash=?2 AND c.start_line=?3 AND c.symbol=?4 AND c.language='markdown'"
    );
    Ok(db
        .query_row(
            &sql,
            params![symbol.file_path, symbol.content_hash, line, parent],
            Symbol::row,
        )
        .optional()?)
}

fn file_path(root: &Path, query: &str) -> Result<String> {
    let input = Path::new(query);
    let relative = if input.is_absolute() {
        input.canonicalize()?.strip_prefix(root)?.to_owned()
    } else {
        input
            .components()
            .try_fold(PathBuf::new(), |mut path, component| {
                match component {
                    Component::CurDir => {}
                    Component::Normal(part) => path.push(part),
                    _ => return Err("Context paths cannot traverse outside their workspace."),
                }
                Ok(path)
            })?
    };
    let path = root.join(&relative);
    let relative = match path.canonicalize() {
        Ok(path) => {
            if !path.starts_with(root) {
                return Err("Context paths cannot resolve outside their workspace.".into());
            }
            path.strip_prefix(root)?.to_owned()
        }
        Err(error) if !input.is_absolute() && error.kind() == std::io::ErrorKind::NotFound => {
            relative
        }
        Err(error) => return Err(error.into()),
    };
    crate::scan::relative_path(&relative)
}

fn file_reference<'a>(
    db: &Connection,
    root: &Path,
    query: &'a str,
) -> Result<(String, Option<Cow<'a, str>>)> {
    let split = query.rsplit_once('#');
    match file_path(root, query) {
        Ok(literal) => {
            let indexed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM files WHERE path=?1)",
                [&literal],
                |row| row.get(0),
            )?;
            // A filename can itself contain '#'; a literal catalog match wins.
            if indexed || split.is_none() {
                return Ok((literal, None));
            }
        }
        // For an absolute query the literal cannot canonicalize if its
        // final component includes a fragment. No other error is bypassed.
        Err(error)
            if split.is_some()
                && error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|cause| cause.kind() == std::io::ErrorKind::NotFound) => {}
        Err(error) => return Err(error),
    }
    let (file, fragment) = split.ok_or("Missing document anchor separator.")?;
    let path = file_path(root, file)?;
    let fragment = crate::documents::decode_fragment(fragment)?;
    Ok((path, Some(fragment)))
}

// Resolve an asset path against the source's indexed project path, not the
// filesystem. No canonicalization, opening a target, globbing or URL fetch.
fn catalog_asset_path(source: &str, target: &str) -> std::result::Result<String, &'static str> {
    if target.is_empty()
        || target.starts_with(['/', '\\'])
        || target.ends_with(['/', '\\'])
        || target.contains(':')
        || target.chars().any(char::is_control)
    {
        return Err("not_local_relative");
    }
    let mut parts = source
        .rsplit_once('/')
        .map(|(directory, _)| directory.split('/').collect::<Vec<_>>())
        .unwrap_or_default();
    for piece in target.split(['/', '\\']) {
        match piece {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("outside_workspace");
                }
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err("not_local_relative");
    }
    Ok(parts.join("/"))
}

// Only decode a relative glTF URI for catalog matching. Encoded separators
// cannot change segment boundaries; this never delegates to a URL client.
fn gltf_uri_path(uri: &str) -> std::result::Result<Cow<'_, str>, &'static str> {
    if uri.contains(['\\', '?', '#']) {
        return Err("invalid_uri");
    }
    if !uri.contains('%') {
        return Ok(Cow::Borrowed(uri));
    }
    let hex = |b: u8| char::from(b).to_digit(16).map(|n| n as u8);
    let mut chars = uri.bytes();
    let mut decoded = Vec::with_capacity(uri.len());
    while let Some(b) = chars.next() {
        if b == b'%' {
            let hi = chars.next().and_then(hex).ok_or("invalid_uri")?;
            let lo = chars.next().and_then(hex).ok_or("invalid_uri")?;
            let value = (hi << 4) | lo;
            if matches!(value, b'/' | b'\\') || value.is_ascii_control() {
                return Err("invalid_uri");
            }
            decoded.push(value);
        } else {
            decoded.push(b);
        }
    }
    String::from_utf8(decoded)
        .map(Cow::Owned)
        .map_err(|_| "invalid_uri")
}

// Godot res:// starts at the nearest real project marker, not the
// Context workspace or the scene directory. Only inspect the marker's
// metadata along the already verified source path. Never follow a marker link.
fn godot_project_root(workspace: &Path, source: &str) -> Option<String> {
    for ancestor in Path::new(source).parent()?.ancestors() {
        let marker = workspace.join(ancestor).join("project.godot");
        match marker.symlink_metadata() {
            Ok(metadata) if metadata.file_type().is_file() => {
                return if ancestor.as_os_str().is_empty() {
                    Some(String::new())
                } else {
                    crate::scan::relative_path(ancestor).ok()
                };
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    None
}

fn asset_edges(
    db: &Connection,
    workspace: &Path,
    source: &str,
    resources: impl Iterator<Item = crate::configurations::AssetReference>,
) -> Result<Vec<Value>> {
    let mut find = db.prepare_cached("SELECT content_hash FROM files WHERE path=?1")?;
    let mut edges = Vec::new();
    let mut godot_root = None;
    for resource in resources {
        let candidate = match resource.kind {
            "gltf_buffer" | "gltf_image" => {
                gltf_uri_path(&resource.text).and_then(|text| catalog_asset_path(source, &text))
            }
            "godot_ext_resource" => (|| {
                let uri = resource
                    .text
                    .strip_prefix("res://")
                    .ok_or("not_local_relative")?;
                if uri.contains('\\') {
                    return Err("not_local_relative");
                }
                // Normalize relative to the Godot project, before adding its
                // prefix, so ../ cannot escape into another indexed project.
                let target = catalog_asset_path("", uri)?;
                let project = godot_root
                    .get_or_insert_with(|| godot_project_root(workspace, source))
                    .as_deref()
                    .ok_or("godot_project_root_unverified")?;
                Ok(if project.is_empty() {
                    target
                } else {
                    format!("{project}/{target}")
                })
            })(),
            _ => catalog_asset_path(source, &resource.text),
        };
        let (resolution, path, hash) = match candidate {
            Ok(path) => match find
                .query_row([&path], |row| row.get::<_, String>(0))
                .optional()?
            {
                Some(hash) => ("indexed", Some(path), (!hash.is_empty()).then_some(hash)),
                None => ("not_indexed", None, None),
            },
            Err(resolution) => (resolution, None, None),
        };
        edges.push(json!({
            "kind":resource.kind,
            "line":resource.line,
            "target_text":resource.text,
            "target_path":path,
            "target_content_hash":hash,
            "resolution":resolution
        }));
    }
    Ok(edges)
}

fn activity_files(root: &Path, request: &Value) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let mut files = BTreeMap::<String, BTreeSet<String>>::new();
    for (field, source) in [
        ("active_files", "active_file_hint"),
        ("changed_files", "changed_file_hint"),
    ] {
        let Some(value) = request.get(field) else {
            continue;
        };
        for value in value
            .as_array()
            .ok_or_else(|| format!("{field} must be an array of paths."))?
        {
            let path = value
                .as_str()
                .ok_or_else(|| format!("{field} must contain only paths."))?;
            files
                .entry(file_path(root, path)?)
                .or_default()
                .insert(source.into());
        }
    }
    Ok(files)
}

fn source(
    db: &Connection,
    root: &Path,
    path: &str,
    start: u32,
    end: u32,
    symbol: Option<String>,
) -> Result<Evidence> {
    let (body, hash): (String, String) = db.query_row(
        "SELECT body,content_hash FROM files WHERE path=?1 AND indexed=1",
        [path],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    verify_file(root, path, &hash)?;
    let lines = body.lines().collect::<Vec<_>>();
    let end = end.min(start.saturating_add(71)).min(lines.len() as u32);
    if start == 0 || end < start {
        return Err("The indexed source range is empty or invalid.".into());
    }
    Ok(Evidence {
        file_path: path.into(),
        start_line: start,
        end_line: end,
        content: lines[(start - 1) as usize..end as usize].join("\n"),
        content_hash: hash,
        revision: catalog::state(db)?.revision,
        symbol,
        score: 1.0,
        sources: vec!["structure".into()],
    })
}

fn references(
    db: &Connection,
    symbol: &str,
    direction: &str,
    depth: usize,
    limit: usize,
) -> Result<Vec<Reference>> {
    if !["incoming", "outgoing", "both"].contains(&direction) {
        return Err("Dependency direction must be incoming, outgoing or both.".into());
    }
    let mut result = Vec::new();
    let mut visited = BTreeSet::new();
    let mut seen_rows = BTreeSet::new();
    let mut queue = VecDeque::from([(symbol.to_owned(), 0)]);
    while let Some((current, level)) = queue.pop_front() {
        if level >= depth || !visited.insert(current.clone()) {
            continue;
        }
        let sql = "SELECT r.rowid,r.source_symbol,r.target_text,r.target_symbol,r.kind,f.path,r.line,r.resolution,f.content_hash FROM symbol_references r JOIN files f ON f.rowid=r.file_rowid WHERE (?1!='incoming' AND r.source_symbol=?2) OR (?1!='outgoing' AND r.target_symbol=?2) ORDER BY r.kind='CONTAINS',f.path,r.line,r.rowid";
        for reference in db
            .prepare_cached(sql)?
            .query_map(params![direction, current], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    Reference {
                        from_symbol: row.get(1)?,
                        target_text: row.get(2)?,
                        to_symbol: row.get(3)?,
                        dep_type: row.get(4)?,
                        file_path: row.get(5)?,
                        line: row.get(6)?,
                        resolution: row.get(7)?,
                        content_hash: row.get(8)?,
                        depth: level + 1,
                    },
                ))
            })?
        {
            let (id, reference) = reference?;
            if !seen_rows.insert(id) {
                continue;
            }
            if reference.from_symbol == current {
                if let Some(next) = &reference.to_symbol {
                    queue.push_back((next.clone(), level + 1));
                }
            } else {
                queue.push_back((reference.from_symbol.clone(), level + 1));
            }
            result.push(reference);
            if result.len() >= limit.clamp(1, 200) {
                return Ok(result);
            }
        }
    }
    Ok(result)
}

fn verify_references(db: &Connection, root: &Path, references: &[Reference]) -> Result<()> {
    let mut files = BTreeMap::new();
    let mut targets = BTreeSet::new();
    for reference in references {
        files.insert(reference.file_path.clone(), reference.content_hash.clone());
        if let Some(target) = &reference.to_symbol {
            targets.insert(target);
        }
    }
    let mut statement = db.prepare_cached("SELECT f.path,f.content_hash FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE c.symbol=?1")?;
    for target in targets {
        for file in statement.query_map([target], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (path, hash) = file?;
            files.insert(path, hash);
        }
    }
    for (path, hash) in files {
        verify_file(root, &path, &hash)?;
    }
    Ok(())
}

// Raw lexical selection charges only the body. If that body fits but its
// citation does not, increasing the budget can otherwise erase the only hit.
// Keep selection in the same checked revision, before constructing either
// output. A generic renderer cannot infer a unique match from a partial file.
fn fit_single_citation(
    db: &Connection,
    root: &Path,
    hit: &mut Evidence,
    query: &str,
    budget: usize,
) -> Result<()> {
    if hit.start_line == hit.end_line
        || hit.sources != ["lexical"]
        || hit.file_path.eq_ignore_ascii_case(query)
        || hit
            .symbol
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(query))
        || crate::output::first_fragment_fits(hit, budget)?
    {
        return Ok(());
    }
    let body: String = db.query_row(
        "SELECT body FROM files WHERE path=?1 AND content_hash=?2 AND indexed=1",
        params![hit.file_path, hit.content_hash],
        |row| row.get(0),
    )?;
    let mut narrow = crate::evidence_window::LastResort::default();
    narrow.consider(hit.clone(), &body, query, budget);
    if let Some(line) = narrow.selected
        && crate::output::first_fragment_fits(&line, budget)?
    {
        verify_file(root, &line.file_path, &line.content_hash)?;
        *hit = line;
    }
    Ok(())
}

impl ContextEngine {
    pub fn lookup(&self, request: &Value) -> Result<Value> {
        self.lookup_with_cancel(request, &|| false)
    }

    pub fn lookup_with_cancel(
        &self,
        request: &Value,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.lookup_snapshot(request, None, cancelled)
    }

    pub fn lookup_hybrid(
        &self,
        models: &crate::inference::LocalModels,
        request: &Value,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.lookup_snapshot(request, Some(models), cancelled)
    }

    fn lookup_snapshot(
        &self,
        request: &Value,
        models: Option<&crate::inference::LocalModels>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        if cancelled() {
            return Err("Context lookup cancelled before execution.".into());
        }
        let kind = request["query_type"]
            .as_str()
            .ok_or("Context query_type is required.")?;
        let query = request["query"]
            .as_str()
            .ok_or("Context query text is required.")?;
        let limit = request["limit"].as_u64().unwrap_or(20).clamp(1, 200) as usize;
        let include_source = request["include_source"].as_bool().unwrap_or(true);
        let max_tokens = request["max_tokens"]
            .as_u64()
            .unwrap_or(12000)
            .try_into()
            .map_err(|_| "Context token budget is too large for this platform.")?;
        // Keep even an empty hit list and its activity hints on the same revision.
        let db = self.catalog.connection().unchecked_transaction()?;
        let state = catalog::state(&db)?;
        state.require_structure()?;
        let revision = state.revision;
        if kind == "task" || kind == "explore" {
            let history_requested = match request.get("include_history") {
                None => true,
                Some(value) => value.as_bool().ok_or("include_history must be boolean.")?,
            };
            let include_history = kind == "task" && history_requested;
            let max_files = request["max_files"].as_u64().unwrap_or(6).clamp(1, 200) as usize;
            let max_symbols = request["max_symbols"].as_u64().unwrap_or(12).clamp(1, 200) as usize;
            let preferred = activity_files(&self.root, request)?;
            let hybrid = models.is_some();
            let mut hits = match models {
                Some(models) => {
                    self.hybrid_snapshot(&db, models, query, max_symbols, max_tokens, cancelled)?
                }
                None => {
                    self.query_snapshot_with_cancel(&db, query, 200, max_tokens, false, cancelled)?
                }
            };
            if !hybrid
                && include_source
                && preferred.is_empty()
                && let [only] = hits.as_mut_slice()
            {
                if cancelled() {
                    return Err("Context task evidence selection cancelled.".into());
                }
                fit_single_citation(&db, &self.root, only, query.trim(), max_tokens)?;
            }
            let mut diagnostics = Vec::new();
            for (path, sources) in &preferred {
                if cancelled() {
                    return Err("Context task activity selection cancelled.".into());
                }
                let indexed: Option<(bool, Option<String>, String)> = db
                    .query_row(
                        "SELECT indexed,body,content_hash FROM files WHERE path=?1",
                        [path],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?;
                let Some((true, Some(body), hash)) = indexed else {
                    diagnostics.push(json!({"file_path":path,"status":"not_indexed"}));
                    continue;
                };
                verify_file(&self.root, path, &hash)?;
                if body.is_empty() {
                    diagnostics.push(json!({"file_path":path,"status":"empty"}));
                    continue;
                }
                let mut found = false;
                for hit in hits.iter_mut().filter(|hit| hit.file_path == *path) {
                    if hit.content_hash != hash {
                        return Err(
                            "Context file identity changed during task selection; retry the query."
                                .into(),
                        );
                    }
                    found = true;
                    for source in sources {
                        if !hit.sources.contains(source) {
                            hit.sources.push(source.clone());
                        }
                    }
                }
                if !found {
                    let mut hit = source(&db, &self.root, path, 1, u32::MAX, None)?;
                    hit.sources = sources.iter().cloned().collect();
                    hit.score = if sources.contains("active_file_hint") {
                        2.2
                    } else {
                        1.9
                    };
                    hits.push(hit);
                }
            }
            drop(db);
            let priority = |path: &str| {
                preferred.get(path).map_or(0, |sources| {
                    if sources.contains("active_file_hint") {
                        2
                    } else {
                        1
                    }
                })
            };
            hits.sort_by(|left, right| {
                priority(&right.file_path)
                    .cmp(&priority(&left.file_path))
                    .then_with(|| right.score.total_cmp(&left.score))
                    .then_with(|| left.file_path.cmp(&right.file_path))
                    .then_with(|| left.start_line.cmp(&right.start_line))
            });
            let mut files = BTreeSet::new();
            hits.retain(|hit| {
                files.contains(&hit.file_path)
                    || files.len() < max_files && files.insert(hit.file_path.clone())
            });
            hits.truncate(max_symbols);
            let mut to_verify = BTreeMap::<String, String>::new();
            if !hybrid {
                for hit in &hits {
                    match to_verify.get(&hit.file_path) {
                        Some(previous) if previous != &hit.content_hash => {
                            return Err(
                                "Context file identity changed in its read snapshot.".into()
                            );
                        }
                        None => {
                            to_verify.insert(hit.file_path.clone(), hit.content_hash.clone());
                        }
                        _ => {}
                    }
                }
            }
            files = hits.iter().map(|hit| hit.file_path.clone()).collect();
            if !include_source || max_tokens == 0 {
                hits.clear();
            }
            let mut used = 0;
            hits.retain(|hit| {
                let cost = hit.content.chars().count() / 4;
                if cost > max_tokens.saturating_sub(used) {
                    false
                } else {
                    used += cost;
                    true
                }
            });
            // Verify every selected file against disk once before delivery so no
            // stale file path or evidence can be published, without wasting disk
            // reads on candidate hits discarded by max_files / max_symbols.
            for (path, hash) in to_verify {
                if cancelled() {
                    return Err("Context lookup cancelled before delivery.".into());
                }
                verify_file(&self.root, &path, &hash)?;
            }
            let activity = json!({"status":if preferred.is_empty(){"not_requested"}else if diagnostics.is_empty(){"ready"}else{"partial"},"requested_files":preferred.len(),"diagnostics":diagnostics});
            let mut output = json!({"query_type":kind,"query":query,"revision":revision,"files":files,"evidence":hits,"estimated_tokens":used,"max_tokens":max_tokens,"budget_algorithm":"unicode_scalar_count_div_4_floor","activity":activity,"components":{"lexical":true,"structure":true,"semantic":hybrid,"neural_rerank":hybrid,"history":false,"memory":false},"unavailable_components":if hybrid{vec!["history","memory"]}else{vec!["semantic","history","memory"]}});
            let mut history = if include_history {
                crate::git_history::task(
                    &self.root,
                    query,
                    &files.into_iter().collect::<Vec<_>>(),
                    cancelled,
                )?
            } else {
                json!({"status":"not_requested","history":[]})
            };
            output["history"] = history
                .as_object_mut()
                .ok_or("Git history result must be an object.")?
                .remove("history")
                .unwrap_or_else(|| json!([]));
            let available = matches!(history["status"].as_str(), Some("ready" | "unborn"));
            output["components"]["history"] = json!(available);
            if !include_history || available {
                output["unavailable_components"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|item| item != "history");
            }
            output["git_history"] = history;
            if cancelled() {
                return Err("Context lookup cancelled before delivery.".into());
            }
            return Ok(output);
        }
        let mut evidence = Vec::new();
        let mut output = match kind {
            "search" => {
                let symbols = symbols(
                    &db,
                    if query == "*" { "" } else { query },
                    request["filter_kind"].as_str().unwrap_or("all"),
                    limit,
                )?;
                for symbol in &symbols {
                    verify_file(&self.root, &symbol.file_path, &symbol.content_hash)?;
                }
                json!({"symbols":symbols})
            }
            "symbol" => {
                let symbol = select_symbol(&db, query)?;
                verify_file(&self.root, &symbol.file_path, &symbol.content_hash)?;
                let parent = if let Some(parent) = &symbol.parent {
                    if symbol.language == "markdown" {
                        markdown_parent(&db, &symbol, parent)?
                    } else {
                        let sql = format!(
                            "SELECT {SYMBOL_FIELDS} FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE f.path=?1 AND c.symbol=?2 AND c.start_line<=?3 ORDER BY c.start_line DESC,c.rowid LIMIT 1"
                        );
                        db.query_row(
                            &sql,
                            params![symbol.file_path, parent, symbol.start_line],
                            Symbol::row,
                        )
                        .optional()?
                    }
                } else {
                    None
                };
                let sql = format!(
                    "SELECT {SYMBOL_FIELDS} FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE c.parent_symbol=?1 AND f.path=?3 ORDER BY c.start_line,c.rowid LIMIT ?2"
                );
                let children = db
                    .prepare(&sql)?
                    .query_map(
                        params![symbol.qualified_name, limit as i64, symbol.file_path],
                        Symbol::row,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if include_source {
                    evidence.push(source(
                        &db,
                        &self.root,
                        &symbol.file_path,
                        symbol.start_line,
                        symbol.end_line,
                        Some(symbol.qualified_name.clone()),
                    )?);
                }
                let dependencies = if request["include_dependencies"].as_bool().unwrap_or(true) {
                    references(
                        &db,
                        &symbol.qualified_name,
                        "both",
                        request["max_depth"].as_u64().unwrap_or(2) as usize,
                        limit,
                    )?
                } else {
                    Vec::new()
                };
                verify_references(&db, &self.root, &dependencies)?;
                json!({"symbol":symbol,"parent":parent,"children":children,"references":dependencies})
            }
            "file" | "outline" => {
                let (path, anchor) = file_reference(&db, &self.root, query)?;
                let sql = format!(
                    "SELECT {SYMBOL_FIELDS} FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE f.path=?1 AND (c.kind!='MODULE' OR c.signature!='') ORDER BY c.start_line,c.rowid LIMIT ?2"
                );
                let mut symbols = db
                    .prepare(&sql)?
                    .query_map(
                        params![
                            path,
                            if anchor.is_some() {
                                i64::MAX
                            } else {
                                limit as i64
                            }
                        ],
                        Symbol::row,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let hash: String = db.query_row(
                    "SELECT content_hash FROM files WHERE path=?1",
                    [&path],
                    |row| row.get(0),
                )?;
                verify_file(&self.root, &path, &hash)?;
                let mut children = None;
                let section = if let Some(anchor) = anchor.as_deref() {
                    let mut anchors = crate::documents::Anchors::default();
                    let section = symbols
                        .iter()
                        .find(|symbol| {
                            ["markdown", "rst", "text"].contains(&symbol.language.as_str())
                                && anchors.next(&symbol.name) == anchor
                        })
                        .cloned()
                        .ok_or("Document anchor was not found in the indexed file.")?;
                    if kind == "outline" && section.language == "markdown" {
                        let body: Option<String> = db.query_row(
                            "SELECT body FROM files WHERE path=?1 AND content_hash=?2",
                            params![path, hash],
                            |row| row.get(0),
                        )?;
                        let lines = body.as_deref().map_or_else(Vec::new, |body| {
                            crate::documents::direct_child_lines(body, section.start_line)
                        });
                        let mut direct: Vec<_> = symbols
                            .iter()
                            .filter(|symbol| {
                                symbol.language == "markdown"
                                    && symbol.parent.as_ref() == Some(&section.qualified_name)
                                    && lines.binary_search(&symbol.start_line).is_ok()
                            })
                            .take(limit + 1)
                            .cloned()
                            .collect();
                        let truncated = direct.len() > limit;
                        direct.truncate(limit);
                        children = Some((direct, truncated));
                    }
                    symbols = vec![section.clone()];
                    Some(section)
                } else {
                    None
                };
                if kind == "file" && include_source {
                    let (start, end, symbol) = section
                        .as_ref()
                        .map(|section| {
                            (
                                section.start_line,
                                section.end_line,
                                Some(section.qualified_name.clone()),
                            )
                        })
                        .unwrap_or((1, 72, None));
                    evidence.push(source(&db, &self.root, &path, start, end, symbol)?);
                }
                let mut output = json!({"file":path,"content_hash":hash,"symbols":symbols});
                if let Some((direct, truncated)) = children {
                    output["children"] = json!(direct);
                    output["children_truncated"] = json!(truncated);
                }
                let extension = Path::new(&path)
                    .extension()
                    .and_then(|value| value.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let extension = extension.as_str();
                if [
                    "json", "gltf", "xml", "svg", "tmx", "tsx", "ini", "cfg", "conf", "toml",
                    "yaml", "yml", "tscn", "tres",
                ]
                .contains(&extension)
                {
                    let body: String =
                        db.query_row("SELECT body FROM files WHERE path=?1", [&path], |row| {
                            row.get(0)
                        })?;
                    let resource_limit =
                        if request["include_dependencies"].as_bool().unwrap_or(true) {
                            limit + 1
                        } else {
                            0
                        };
                    let mut resources = None;
                    if crate::configurations::is_xml(extension, &body) {
                        (output["structural_parse"], resources) =
                            crate::configurations::xml_status(&body, extension, resource_limit);
                    } else if matches!(extension, "json" | "gltf") {
                        (output["structural_parse"], resources) =
                            crate::configurations::json_status(&body, extension, resource_limit);
                    } else if matches!(extension, "yaml" | "yml") {
                        let raw = std::fs::read(self.root.join(&path))?;
                        if crate::scan::hash_bytes(&raw) != hash {
                            return Err("YAML source changed during structural status verification; refresh the index.".into());
                        }
                        output["structural_parse"] = crate::configurations::yaml_status(&body);
                        output["structural_parse"]["source_decoding"] =
                            json!(if std::str::from_utf8(&raw).is_ok() {
                                "utf8"
                            } else {
                                "legacy_latin1"
                            });
                    } else if extension == "toml" {
                        let raw = std::fs::read(self.root.join(&path))?;
                        if crate::scan::hash_bytes(&raw) != hash {
                            return Err("TOML source changed during structural status verification; refresh the index.".into());
                        }
                        output["structural_parse"] = match std::str::from_utf8(&raw) {
                            Ok(raw) => crate::configurations::toml_status(raw),
                            Err(_) => {
                                json!({"status":"invalid_encoding","backend":"reverie_toml","error":"TOML requires valid UTF-8 source bytes.","text_search_available":true})
                            }
                        };
                    } else if matches!(extension, "ini" | "cfg" | "conf") {
                        output["structural_parse"] = crate::ini::status(&body);
                    } else if matches!(extension, "tscn" | "tres") {
                        resources = crate::configurations::godot_resources(
                            &body,
                            extension,
                            resource_limit,
                        );
                    }
                    if let Some(resources) = resources {
                        output["resource_references_truncated"] = json!(resources.len() > limit);
                        output["resource_references"] = json!(asset_edges(
                            &db,
                            &self.root,
                            &path,
                            resources.into_iter().take(limit)
                        )?);
                        output["resource_reference_contract"] = json!(if matches!(
                            extension,
                            "tscn" | "tres"
                        ) {
                            "One-hop Godot 4 declarations relative to the nearest project.godot marker; indexed targets only, no resource reads."
                        } else {
                            "One-hop relative references in this index revision; referenced resources are not read."
                        });
                    }
                }
                if let Some(anchor) = anchor {
                    output["anchor"] = json!(anchor);
                }
                output
            }
            "dependencies" => {
                let symbol = select_symbol(&db, query)?;
                verify_file(&self.root, &symbol.file_path, &symbol.content_hash)?;
                let references = references(
                    &db,
                    &symbol.qualified_name,
                    request["direction"].as_str().unwrap_or("outgoing"),
                    request["max_depth"].as_u64().unwrap_or(2) as usize,
                    limit,
                )?;
                verify_references(&db, &self.root, &references)?;
                json!({"symbol":symbol,"references":references,"resolution_contract":"Static lexical matches and explicitly marked unique-name inference; unresolved and ambiguous targets are retained."})
            }
            _ => {
                return Err(format!("Context query type has not yet been migrated: {kind}").into());
            }
        };
        if cancelled() {
            return Err("Context lookup cancelled before delivery.".into());
        }
        let mut remaining = max_tokens;
        evidence.retain(|hit| {
            let cost = hit.content.chars().count() / 4;
            if max_tokens == 0 || cost > remaining {
                false
            } else {
                remaining -= cost;
                true
            }
        });
        output["evidence"] = json!(evidence);
        output["query_type"] = json!(kind);
        output["revision"] = json!(revision);
        output["estimated_tokens"] = json!(max_tokens - remaining);
        output["limit"] = json!(limit);
        output["limit_reached"] = json!(
            output["symbols"]
                .as_array()
                .is_some_and(|items| items.len() == limit)
                || output["references"]
                    .as_array()
                    .is_some_and(|items| items.len() == limit)
                || output["children_truncated"].as_bool().unwrap_or(false)
                || output["resource_references_truncated"]
                    .as_bool()
                    .unwrap_or(false)
        );
        Ok(output)
    }
}
