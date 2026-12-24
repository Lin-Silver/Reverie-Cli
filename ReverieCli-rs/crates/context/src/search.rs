use rusqlite::{Connection, Row, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

const CONTENT_QUERY: &str = "SELECT f.rowid,f.path,NULL,NULL,NULL,NULL,\
    bm25(content_search,1.0,0.35) AS relevance \
    FROM content_search JOIN files f ON f.rowid=content_search.rowid \
    WHERE content_search MATCH ?1 ORDER BY relevance,f.path COLLATE NOCASE,f.rowid LIMIT ?2";

const CHUNK_QUERY: &str = "SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line,\
    bm25(chunk_search,5.5,3.0,1.8,1.0,0.6) AS relevance \
    FROM chunk_search JOIN chunks c ON c.rowid=chunk_search.rowid JOIN files f ON f.rowid=c.file_rowid \
    WHERE chunk_search MATCH ?1 ORDER BY relevance,f.path COLLATE NOCASE,c.start_line,c.symbol COLLATE NOCASE,c.rowid LIMIT ?2";

#[derive(Serialize)]
pub struct Hit {
    pub file_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    pub score: f64,
    pub terms: Vec<String>,
}

impl Hit {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            file_path: row.get(1)?,
            symbol: row.get(2)?,
            kind: row.get(3)?,
            start_line: row.get(4)?,
            end_line: row.get(5)?,
            score: 0.0,
            terms: Vec::new(),
        })
    }
}

fn phrase(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

fn normalize(weights: &[(String, f64)], cap: usize) -> Vec<(String, f64)> {
    let mut max_weights = HashMap::new();
    for (term, weight) in weights {
        let term = term.trim().to_lowercase();
        if !term.is_empty() && weight.is_finite() {
            let value = max_weights.entry(term).or_insert(0.0_f64);
            *value = value.max(*weight);
        }
    }
    let mut normalized: Vec<_> = max_weights.into_iter().collect();
    normalized.sort_unstable_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.cmp(&right.0))
    });
    normalized.truncate(cap);
    normalized
}

pub fn ranked(
    db: &Connection,
    weights: &[(String, f64)],
    limit: usize,
    chunks: bool,
) -> rusqlite::Result<Vec<Hit>> {
    let (sql, cap, min_rows, max_rows) = if chunks {
        (CHUNK_QUERY, 18, 32, 120)
    } else {
        (CONTENT_QUERY, 16, 24, 96)
    };
    let mut statement = db.prepare_cached(sql)?;
    let mut matches: HashMap<i64, (Hit, Vec<(String, f64)>)> = HashMap::new();
    for (term, weight) in normalize(weights, cap) {
        let mut rows = statement.query(params![
            phrase(&term),
            limit.saturating_mul(2).clamp(min_rows, max_rows) as i64
        ])?;
        let mut rank = 0;
        while let Some(row) = rows.next()? {
            rank += 1;
            let rowid: i64 = row.get(0)?;
            let relevance: f64 = row.get(6)?;
            let mut score = weight * (-relevance).max(0.0).ln_1p() / f64::from(rank).sqrt();
            if score <= 0.0 {
                continue;
            }
            let (hit, terms) = match matches.entry(rowid) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert((Hit::from_row(row)?, Vec::new()))
                }
            };
            if hit
                .symbol
                .as_ref()
                .is_some_and(|symbol| symbol.to_lowercase().contains(&term))
            {
                score *= 1.25;
            }
            hit.score += score;
            terms.push((term.clone(), score));
        }
    }
    let mut ranked: Vec<_> = matches
        .into_iter()
        .map(|(id, (mut hit, mut terms))| {
            if chunks {
                hit.score *= 1.0 + (terms.len().saturating_sub(1) as f64 * 0.09).min(0.36);
            }
            terms.sort_unstable_by(|left, right| {
                right
                    .1
                    .total_cmp(&left.1)
                    .then_with(|| left.0.cmp(&right.0))
            });
            hit.terms = terms
                .into_iter()
                .take(if chunks { 8 } else { 6 })
                .map(|pair| pair.0)
                .collect();
            let folded_path = hit.file_path.to_lowercase();
            (hit, folded_path, id)
        })
        .collect();
    ranked.sort_unstable_by(|left, right| {
        right
            .0
            .score
            .total_cmp(&left.0.score)
            .then_with(|| left.1.cmp(&right.1))
            .then_with(|| left.0.start_line.cmp(&right.0.start_line))
            .then_with(|| left.2.cmp(&right.2))
    });
    Ok(ranked
        .into_iter()
        .take(limit.max(1))
        .map(|(mut hit, _, _)| {
            hit.score = (hit.score * 10_000.0).round_ties_even() / 10_000.0;
            hit
        })
        .collect())
}

pub fn total(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT COUNT(*) FROM content_search", [], |row| row.get(0))
}

pub fn frequencies(db: &Connection, terms: &[String]) -> rusqlite::Result<BTreeMap<String, i64>> {
    let mut query =
        db.prepare_cached("SELECT COUNT(*) FROM content_search WHERE content_search MATCH ?1")?;
    let mut result = BTreeMap::new();
    for term in terms {
        let term = term.trim().to_lowercase();
        if term.is_empty() || result.contains_key(&term) {
            continue;
        }
        let input = format!("body : {}", phrase(&term));
        let count = query.query_row([input], |row| row.get(0))?;
        result.insert(term, count);
    }
    Ok(result)
}

pub fn paths(db: &Connection, prefix: &str, limit: u32) -> rusqlite::Result<Vec<String>> {
    let prefix = prefix
        .replace('\\', "\\\\")
        .replace('_', "\\_")
        .replace('%', "\\%");
    db.prepare_cached("SELECT path FROM files WHERE path LIKE ?1 ESCAPE '\\' ORDER BY path COLLATE NOCASE,path LIMIT ?2")?
        .query_map(params![format!("{prefix}%"), limit], |row| row.get(0))?.collect()
}

fn han(character: char) -> bool {
    matches!(
        character as u32,
        0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff
            | 0x20000..=0x2fa1f | 0x30000..=0x323af
    )
}

pub(crate) fn han_keyword_matches(
    db: &Connection,
    input: &str,
    limit: usize,
) -> rusqlite::Result<Vec<Hit>> {
    // unicode61 treats unspaced Han text as a single token. Keep FTS and the
    // exact-phrase lane intact, but match separated Han keywords as substrings.
    let mut keywords = Vec::new();
    for term in input.split(|character| !han(character)) {
        let length = term.chars().count();
        if (2..=32).contains(&length) && !keywords.contains(&term) {
            keywords.push(term);
            if keywords.len() == 8 {
                break;
            }
        }
    }
    if keywords.len() < 2 {
        return Ok(Vec::new());
    }
    han_substrings(db, &keywords, 1, limit)
}

pub(crate) fn han_phrase_fallback(
    db: &Connection,
    input: &str,
    limit: usize,
) -> rusqlite::Result<Vec<Hit>> {
    // Only approximate one reasonably short, uninterrupted Han phrase.
    // The caller has already checked exact and ordinary keyword search.
    let mut offsets = Vec::new();
    for (offset, character) in input.char_indices() {
        if !han(character) || offsets.len() == 32 {
            return Ok(Vec::new());
        }
        offsets.push(offset);
    }
    if offsets.len() < 5 {
        return Ok(Vec::new());
    }
    offsets.push(input.len());
    let pairs = offsets.len() - 2;
    let sample = pairs.min(8);
    let mut keywords = Vec::new();
    for index in 0..sample {
        let position = index * (pairs - 1) / (sample - 1);
        let term = &input[offsets[position]..offsets[position + 2]];
        if !keywords.contains(&term) {
            keywords.push(term);
        }
    }
    if keywords.len() < 3 {
        return Ok(Vec::new());
    }
    han_substrings(db, &keywords, keywords.len().div_ceil(2).max(3), limit)
}

fn han_substrings(
    db: &Connection,
    keywords: &[&str],
    minimum_matches: usize,
    limit: usize,
) -> rusqlite::Result<Vec<Hit>> {
    let encoded = serde_json::to_string(keywords)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    // Pre-filter against files (1x body size) + chunks_by_symbol covering index
    // before scanning chunks (which overlap 2x+ in total body bytes).
    db.prepare_cached(
        "WITH matched_files(rowid) AS MATERIALIZED ( \
             SELECT f.rowid FROM files f CROSS JOIN json_each(?1) keyword \
             WHERE f.indexed=1 AND (instr(f.body,keyword.value)>0 OR instr(f.path,keyword.value)>0) \
             GROUP BY f.rowid HAVING COUNT(*)>=?3 \
         ), candidate_chunks(rowid) AS ( \
             SELECT c.rowid FROM matched_files mf CROSS JOIN chunks c WHERE c.file_rowid=mf.rowid \
             UNION \
             SELECT c.rowid FROM chunks c CROSS JOIN json_each(?1) keyword \
             WHERE instr(c.symbol,keyword.value)>0 \
         ) \
         SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line, \
         COUNT(*) AS matched,GROUP_CONCAT(keyword.value) \
         FROM candidate_chunks cc JOIN chunks c ON c.rowid=cc.rowid JOIN files f ON f.rowid=c.file_rowid \
         CROSS JOIN json_each(?1) keyword \
         WHERE instr(c.body,keyword.value)>0 OR instr(c.symbol,keyword.value)>0 OR instr(f.path,keyword.value)>0 \
         GROUP BY c.rowid HAVING COUNT(*)>=?3 ORDER BY matched DESC,f.path COLLATE NOCASE,c.start_line,c.rowid LIMIT ?2",
    )?
    .query_map(params![encoded, limit.clamp(1, 200) as i64, minimum_matches as i64], |row| {
        let mut hit = Hit::from_row(row)?;
        hit.score = row.get::<_, u32>(6)? as f64 * 0.75;
        hit.terms = row.get::<_, String>(7)?.split(',').map(str::to_owned).collect();
        Ok(hit)
    })?
    .collect()
}

/// Extract ASCII-alphanumeric tokens strictly bounded on both sides by ASCII
/// non-alphanumeric separators. Every such token is guaranteed to be emitted
/// with identical boundaries by FTS5's default `porter unicode61` tokenizer
/// whenever `input` occurs as a substring of `c.body`.
fn interior_fts_tokens(input: &str) -> Vec<String> {
    let bytes = input.as_bytes();
    let is_sep = |b: u8| b.is_ascii() && !b.is_ascii_alphanumeric();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        let end = i;
        if start > 0 && end < bytes.len() && is_sep(bytes[start - 1]) && is_sep(bytes[end]) {
            let token = input[start..end].to_ascii_lowercase();
            if !tokens.contains(&token) {
                tokens.push(token);
            }
        }
    }
    // Prefer the longest (most selective) tokens first; cap at 6.
    tokens.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    tokens.truncate(6);
    tokens
}

pub fn literal(db: &Connection, input: &str, limit: usize) -> rusqlite::Result<Vec<Hit>> {
    // Bundled SQLite lower() only folds ASCII letters. Without any in the needle,
    // folding every chunk, symbol and path cannot change a literal match.
    let predicate = if input.bytes().any(|b| b.is_ascii_alphabetic()) {
        "instr(lower(c.body),lower(?1))>0 OR instr(lower(c.symbol),lower(?1))>0 OR instr(lower(f.path),lower(?1))>0"
    } else {
        "instr(c.body,?1)>0 OR instr(c.symbol,?1)>0 OR instr(f.path,?1)>0"
    };
    let sql = format!(
        "SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line, \
         CASE WHEN c.symbol=?1 COLLATE NOCASE THEN 3.0 ELSE 0.5 END \
         FROM chunks c JOIN files f ON f.rowid=c.file_rowid WHERE {predicate} \
         ORDER BY 7 DESC,f.path,c.start_line,c.rowid LIMIT ?2"
    );
    db.prepare_cached(&sql)?
        .query_map(params![input, limit.clamp(1, 200) as i64], |row| {
            let mut hit = Hit::from_row(row)?;
            hit.score = row.get(6)?;
            hit.terms = vec![input.into()];
            Ok(hit)
        })?
        .collect()
}

pub(crate) fn literal_indexed(
    db: &Connection,
    input: &str,
    limit: usize,
) -> rusqlite::Result<Vec<Hit>> {
    // Bundled SQLite lower() only folds ASCII letters. Without any in the needle,
    // folding every chunk, symbol and path cannot change a literal match.
    let fold_ascii = input.bytes().any(|b| b.is_ascii_alphabetic());
    let interior = interior_fts_tokens(input);
    let capped = limit.clamp(1, 200) as i64;
    if !interior.is_empty() {
        let fts_match = interior
            .iter()
            .map(|token| format!("body : {}", phrase(token)))
            .collect::<Vec<_>>()
            .join(" AND ");
        let sql = if fold_ascii {
            "WITH matched_paths(rowid) AS MATERIALIZED ( \
                 SELECT rowid FROM files WHERE instr(lower(path),lower(?1))>0 \
             ), candidate_chunks(rowid) AS ( \
                 SELECT rowid FROM chunk_search WHERE chunk_search MATCH ?3 \
                 UNION \
                 SELECT rowid FROM chunks WHERE instr(lower(symbol),lower(?1))>0 \
                 UNION \
                 SELECT c.rowid FROM matched_paths mp CROSS JOIN chunks c WHERE c.file_rowid=mp.rowid \
             ) \
             SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line, \
             CASE WHEN c.symbol=?1 COLLATE NOCASE THEN 3.0 ELSE 0.5 END \
             FROM candidate_chunks cc JOIN chunks c ON c.rowid=cc.rowid JOIN files f ON f.rowid=c.file_rowid \
             WHERE instr(lower(c.body),lower(?1))>0 OR instr(lower(c.symbol),lower(?1))>0 OR instr(lower(f.path),lower(?1))>0 \
             ORDER BY 7 DESC,f.path,c.start_line,c.rowid LIMIT ?2"
        } else {
            "WITH matched_paths(rowid) AS MATERIALIZED ( \
                 SELECT rowid FROM files WHERE instr(path,?1)>0 \
             ), candidate_chunks(rowid) AS ( \
                 SELECT rowid FROM chunk_search WHERE chunk_search MATCH ?3 \
                 UNION \
                 SELECT rowid FROM chunks WHERE instr(symbol,?1)>0 \
                 UNION \
                 SELECT c.rowid FROM matched_paths mp CROSS JOIN chunks c WHERE c.file_rowid=mp.rowid \
             ) \
             SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line, \
             CASE WHEN c.symbol=?1 COLLATE NOCASE THEN 3.0 ELSE 0.5 END \
             FROM candidate_chunks cc JOIN chunks c ON c.rowid=cc.rowid JOIN files f ON f.rowid=c.file_rowid \
             WHERE instr(c.body,?1)>0 OR instr(c.symbol,?1)>0 OR instr(f.path,?1)>0 \
             ORDER BY 7 DESC,f.path,c.start_line,c.rowid LIMIT ?2"
        };
        return db
            .prepare_cached(sql)?
            .query_map(params![input, capped, fts_match], |row| {
                let mut hit = Hit::from_row(row)?;
                hit.score = row.get(6)?;
                hit.terms = vec![input.into()];
                Ok(hit)
            })?
            .collect();
    }
    // No interior FTS token: pre-filter via files.body (1x size vs 2.2x overlapping
    // chunks.body) + chunks_by_symbol covering index. MATERIALIZED + CROSS JOIN
    // forces SQLite to scan files once instead of per chunk.
    let sql = if fold_ascii {
        "WITH matched_files(rowid) AS MATERIALIZED ( \
             SELECT rowid FROM files WHERE indexed=1 AND (instr(lower(body),lower(?1))>0 OR instr(lower(path),lower(?1))>0) \
         ), candidate_chunks(rowid) AS ( \
             SELECT c.rowid FROM matched_files mf CROSS JOIN chunks c WHERE c.file_rowid=mf.rowid \
             UNION \
             SELECT rowid FROM chunks WHERE instr(lower(symbol),lower(?1))>0 \
         ) \
         SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line, \
         CASE WHEN c.symbol=?1 COLLATE NOCASE THEN 3.0 ELSE 0.5 END \
         FROM candidate_chunks cc JOIN chunks c ON c.rowid=cc.rowid JOIN files f ON f.rowid=c.file_rowid \
         WHERE instr(lower(c.body),lower(?1))>0 OR instr(lower(c.symbol),lower(?1))>0 OR instr(lower(f.path),lower(?1))>0 \
         ORDER BY 7 DESC,f.path,c.start_line,c.rowid LIMIT ?2"
    } else {
        "WITH matched_files(rowid) AS MATERIALIZED ( \
             SELECT rowid FROM files WHERE indexed=1 AND (instr(body,?1)>0 OR instr(path,?1)>0) \
         ), candidate_chunks(rowid) AS ( \
             SELECT c.rowid FROM matched_files mf CROSS JOIN chunks c WHERE c.file_rowid=mf.rowid \
             UNION \
             SELECT rowid FROM chunks WHERE instr(symbol,?1)>0 \
         ) \
         SELECT c.rowid,f.path,c.symbol,c.kind,c.start_line,c.end_line, \
         CASE WHEN c.symbol=?1 COLLATE NOCASE THEN 3.0 ELSE 0.5 END \
         FROM candidate_chunks cc JOIN chunks c ON c.rowid=cc.rowid JOIN files f ON f.rowid=c.file_rowid \
         WHERE instr(c.body,?1)>0 OR instr(c.symbol,?1)>0 OR instr(f.path,?1)>0 \
         ORDER BY 7 DESC,f.path,c.start_line,c.rowid LIMIT ?2"
    };
    db.prepare_cached(sql)?
        .query_map(params![input, capped], |row| {
            let mut hit = Hit::from_row(row)?;
            hit.score = row.get(6)?;
            hit.terms = vec![input.into()];
            Ok(hit)
        })?
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interior_fts_tokens_extracts_only_separator_bounded_ascii_tokens() {
        assert_eq!(interior_fts_tokens("save_game"), Vec::<String>::new());
        assert_eq!(interior_fts_tokens("save game"), Vec::<String>::new());
        assert_eq!(
            interior_fts_tokens("resolve symbol references"),
            vec!["symbol"]
        );
        assert_eq!(
            interior_fts_tokens("ContextEngine index_with_cancel"),
            vec!["index", "with"]
        );
        assert_eq!(interior_fts_tokens("飞船失去动力"), Vec::<String>::new());
        assert_eq!(interior_fts_tokens("中文alpha中文"), Vec::<String>::new());
        assert_eq!(interior_fts_tokens("中文 alpha 中文"), vec!["alpha"]);
        assert_eq!(interior_fts_tokens("foo(bar,baz)qux"), vec!["bar", "baz"]);
    }
}
