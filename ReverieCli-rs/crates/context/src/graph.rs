use crate::Result;
use rusqlite::{Connection, params};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

pub fn resolve(db: &Connection, cancelled: &impl Fn() -> bool) -> Result<()> {
    let check = || -> Result<()> {
        if cancelled() {
            return Err("Context indexing cancelled during symbol resolution.".into());
        }
        Ok(())
    };
    let mut by_name = HashMap::<String, HashSet<String>>::new();
    let mut types = HashSet::new();
    let mut counts = HashMap::<String, usize>::new();
    let mut statement = db.prepare(
        "SELECT name,symbol,kind FROM chunks WHERE kind!='MODULE' OR signature!='' ORDER BY symbol",
    )?;
    for pair in statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })? {
        check()?;
        let (name, symbol, kind) = pair?;
        if matches!(
            kind.as_str(),
            "CLASS" | "STRUCT" | "TRAIT" | "INTERFACE" | "ENUM"
        ) {
            types.insert(symbol.clone());
        }
        *counts.entry(symbol.clone()).or_default() += 1;
        by_name.entry(name).or_default().insert(symbol);
    }
    let symbols = counts
        .into_iter()
        .filter(|(_, count)| *count == 1)
        .map(|(name, _)| name)
        .collect::<HashSet<_>>();
    let mut imports = HashMap::<i64, HashMap<String, String>>::new();
    let mut references = Vec::new();
    // Materialize before updating this table; never advance a query across
    // writes to its own source rows.
    {
        let mut statement = db.prepare(
            "SELECT rowid,source_symbol,target_text,file_rowid,kind,target_symbol,resolution FROM symbol_references ORDER BY rowid",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            check()?;
            let file = row.get::<_, i64>(3)?;
            let source = row.get::<_, String>(1)?;
            let target = row.get::<_, String>(2)?;
            let import = row.get::<_, String>(4)? == "IMPORTS";
            if import {
                imports
                    .entry(file)
                    .or_default()
                    .insert(source.clone(), target.clone());
            }
            references.push((
                file,
                import,
                row.get::<_, i64>(0)?,
                source,
                target,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, String>(6)?,
            ));
        }
    }
    let mut update = db.prepare_cached(
        "UPDATE symbol_references SET target_symbol=?1,resolution=?2 WHERE rowid=?3",
    )?;
    let mut scratch = String::with_capacity(128);
    for (file, import, rowid, source, target, current_target, current_resolution) in references {
        check()?;
        let name: Cow<'_, str> = if target.contains(':') || target.contains("..") {
            Cow::Owned(target.replace(':', ".").replace("..", "."))
        } else {
            Cow::Borrowed(&target)
        };
        let receiver = ["self.", "this.", "Self."]
            .iter()
            .find(|prefix| name.starts_with(**prefix));
        let mut resolution = "lexical";
        let mut selected: Option<&str> = None;
        let mut bound = import || receiver.is_some();
        if let Some(receiver) = receiver {
            let mut scope = source.as_str();
            while let Some((parent, _)) = scope.rsplit_once('.') {
                if types.contains(parent) {
                    scratch.clear();
                    scratch.push_str(parent);
                    scratch.push('.');
                    scratch.push_str(&name[receiver.len()..]);
                    selected = symbols.get(scratch.as_str()).map(String::as_str);
                    resolution = "inferred_receiver_scope";
                    break;
                }
                scope = parent;
            }
        } else if import {
            selected = symbols.get(name.as_ref()).map(String::as_str);
            resolution = "explicit_import";
        } else {
            let file_imports = imports.get(&file);
            let mut scope = source.as_str();
            let (head, tail) = name.split_once('.').unwrap_or((name.as_ref(), ""));
            loop {
                scratch.clear();
                scratch.push_str(scope);
                scratch.push('.');
                scratch.push_str(&name);
                if let Some(local) = symbols.get(scratch.as_str()) {
                    selected = Some(local.as_str());
                    break;
                }
                if let Some(file_imports) = file_imports {
                    scratch.clear();
                    scratch.push_str(scope);
                    scratch.push('.');
                    scratch.push_str(head);
                    if let Some(target) = file_imports.get(scratch.as_str()) {
                        if tail.is_empty() {
                            selected = symbols.get(target.as_str()).map(String::as_str);
                        } else {
                            scratch.clear();
                            scratch.push_str(target);
                            scratch.push('.');
                            scratch.push_str(tail);
                            selected = symbols.get(scratch.as_str()).map(String::as_str);
                        }
                        bound = true;
                        resolution = "explicit_import";
                        break;
                    }
                }
                let Some((parent, _)) = scope.rsplit_once('.') else {
                    break;
                };
                scope = parent;
            }
            if !bound && selected.is_none() {
                selected = symbols.get(name.as_ref()).map(String::as_str);
            }
        }
        if selected.is_none() && bound {
            resolution = "unresolved";
        } else if selected.is_none() {
            let leaf = name.rsplit('.').next().unwrap_or(name.as_ref());
            if let Some(candidates) = by_name.get(leaf) {
                if candidates.len() == 1
                    && let Some(only) = candidates.iter().next()
                    && symbols.contains(only)
                {
                    selected = Some(only.as_str());
                    resolution = "inferred_unique_name";
                } else {
                    resolution = "ambiguous";
                }
            } else {
                resolution = "unresolved";
            }
        }
        if current_target.as_deref() == selected && current_resolution == resolution {
            continue;
        }
        update.execute(params![selected, resolution, rowid])?;
    }
    Ok(())
}
