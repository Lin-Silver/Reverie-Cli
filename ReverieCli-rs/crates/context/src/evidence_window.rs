//! Pick source lines inside an already ranked lexical hit. This never broadens
//! the candidate range or reads a different file / revision.
use crate::{Evidence, search::Hit};
use std::collections::BTreeMap;

const MAX_LINES: usize = 72;

pub(super) fn select(body: &str, hit: &Hit, input: &str) -> Option<(u32, u32, String)> {
    let start = hit.start_line.unwrap_or(1);
    let end = hit
        .end_line
        .unwrap_or(start.saturating_add(MAX_LINES as u32 - 1));
    if start == 0 || end < start {
        return None;
    }
    let lines: Vec<_> = body
        .lines()
        .skip((start - 1) as usize)
        .take((end - start + 1) as usize)
        .collect();
    if lines.is_empty() {
        return None;
    }
    let offset = if lines.len() <= MAX_LINES
        || hit.file_path.eq_ignore_ascii_case(input)
        || hit
            .symbol
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case(input))
    {
        0
    } else {
        best_offset(&lines, input, &hit.terms)
    };
    let selected = &lines[offset..(offset + MAX_LINES).min(lines.len())];
    let first = start + offset as u32;
    Some((
        first,
        first + (selected.len() - 1) as u32,
        selected.join("\n"),
    ))
}

// Prefer the original prefix whenever it already covers the match. Otherwise
// keep nearby context on both sides, without crossing the enclosing section.
fn centered(total: usize, first: usize, last: usize) -> usize {
    if last < MAX_LINES {
        return 0;
    }
    let padding = (MAX_LINES - (last - first + 1)) / 2;
    first.saturating_sub(padding).min(total - MAX_LINES)
}

/// Indexed source text has canonical LF newlines. A query pasted from
/// a Windows or older Mac editor must use that same form when locating
/// evidence. Keep the existing ASCII-only case comparison; do not
/// change the source bytes, search ranking, or literal lookup contract.
fn evidence_needle(input: &str) -> String {
    let needle = input.to_ascii_lowercase();
    if needle.contains('\r') {
        needle.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        needle
    }
}

fn best_offset(lines: &[&str], input: &str, ranked_terms: &[String]) -> usize {
    let needle = evidence_needle(input);
    let multiline = needle.contains('\n');
    if multiline {
        let mut block = lines.join("\n");
        block.make_ascii_lowercase();
        if let Some(pos) = block.find(&needle) {
            let first = block[..pos].bytes().filter(|&b| b == b'\n').count();
            let extra = needle.bytes().filter(|&b| b == b'\n').count();
            if extra < MAX_LINES {
                return centered(lines.len(), first, first + extra);
            }
        }
    }

    // Each ranked hit carries at most eight distinct terms. A last-seen row
    // per term suffices to score all contiguous windows in a single pass.
    let terms = match ranked_terms {
        [only] if only.eq_ignore_ascii_case(input) => &[][..],
        _ => ranked_terms,
    };
    let mut recent = vec![None; terms.len()];
    let mut best_count = 0;
    let mut offset = 0;
    let fold = needle.bytes().any(|b| b.is_ascii_alphabetic());
    let mut scratch = String::new();
    for (row, &raw) in lines.iter().enumerate() {
        let line = if fold && raw.bytes().any(|b| b.is_ascii_uppercase()) {
            scratch.clear();
            scratch.push_str(raw);
            scratch.make_ascii_lowercase();
            scratch.as_str()
        } else {
            raw
        };
        if !multiline && line.contains(&needle) {
            return centered(lines.len(), row, row);
        }
        let mut count = 0;
        let mut first = row;
        for (term, seen) in terms.iter().zip(&mut recent) {
            if line.contains(term) {
                *seen = Some(row);
            }
            if let Some(previous) = *seen
                && row - previous < MAX_LINES
            {
                first = first.min(previous);
                count += 1;
            }
        }
        if count > best_count {
            best_count = count;
            offset = centered(lines.len(), first, row);
        }
    }
    // SQLite's lexical tokenizer can already rank non-ASCII case variants.
    // In the absence of an ordinary literal/term match, prefer a source
    // line containing a lowercased ranked term over an unrelated prefix.
    // This is a presentation heuristic, not SQLite's exact token matching
    // or accent folding, and never changes literal lookup or source bytes.
    if best_count == 0 {
        let terms: Vec<_> = ranked_terms
            .iter()
            .filter(|term| !term.is_ascii())
            .map(|term| term.to_lowercase())
            .collect();
        if !terms.is_empty() {
            for (row, raw) in lines.iter().enumerate() {
                if raw.is_ascii() {
                    continue;
                }
                let folded = raw.to_lowercase();
                if terms.iter().any(|term| folded.contains(term)) {
                    return centered(lines.len(), row, row);
                }
            }
        }
    }
    offset
}

/// Only when no ordinary window fits. A smaller source must never displace a
/// normally affordable hit. Cache coordinates only within this read snapshot.
#[derive(Default)]
pub(super) struct LastResort {
    locations: BTreeMap<String, Option<(u32, u32)>>,
    pub(super) selected: Option<Evidence>,
}

impl LastResort {
    pub(super) fn consider(&mut self, mut hit: Evidence, body: &str, input: &str, budget: usize) {
        let Some((first, last)) = *self
            .locations
            .entry(hit.file_path.clone())
            .or_insert_with(|| unique_lines(body, input))
        else {
            return;
        };
        if first < hit.start_line || last > hit.end_line {
            return;
        }
        // Keep full physical lines, not just the matched substring. Do not
        // infer a line from a symbol, a path, or a bag of unrelated words.
        let text = hit
            .content
            .split('\n')
            .skip((first - hit.start_line) as usize)
            .take((last - first + 1) as usize)
            .collect::<Vec<_>>()
            .join("\n");
        if text.chars().count() / 4 <= budget {
            hit.start_line = first;
            hit.end_line = last;
            hit.content = text;
            self.selected = Some(hit);
        }
    }
}

fn unique_lines(body: &str, input: &str) -> Option<(u32, u32)> {
    let needle = evidence_needle(input);
    let folded;
    let source = if needle.bytes().any(|b| b.is_ascii_alphabetic()) {
        folded = body.to_ascii_lowercase();
        folded.as_str()
    } else {
        body
    };
    let pos = source.find(&needle)?;
    if source.rfind(&needle)? != pos {
        return None;
    }
    let first = source[..pos].bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    let extra = needle.bytes().filter(|&b| b == b'\n').count() as u32;
    Some((first, first + extra))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(edits: &[(usize, &str)]) -> String {
        let mut rows = vec!["ordinary journal line"; 200];
        for (row, value) in edits {
            rows[*row - 1] = value;
        }
        rows.join("\n")
    }
    fn hit(terms: &[&str], first: u32, last: u32) -> Hit {
        Hit {
            file_path: "manual.md".into(),
            symbol: Some("manual.Field Notes".into()),
            kind: Some("PROPERTY".into()),
            start_line: Some(first),
            end_line: Some(last),
            score: 1.0,
            terms: terms.iter().map(|term| term.to_string()).collect(),
        }
    }
    fn check(body: &str, terms: &[&str], query: &str, first: u32, last: u32, row: u32) {
        let (start, end, text) = select(body, &hit(terms, first, last), query).unwrap();
        assert!(
            (first..=last).contains(&start) && (first..=last).contains(&end),
            "range {start}..{end}"
        );
        assert_eq!(end - start + 1, 72);
        assert!(
            (start..=end).contains(&row),
            "row {row} omitted from {start}..={end}"
        );
        assert_eq!(
            text,
            body.lines()
                .skip((start - 1) as usize)
                .take(72)
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    #[test]
    fn accented_uppercase_ranked_term_is_kept_in_actual_source_window() {
        let body = fixture(&[(151, "A CAF\u{c9} note")]);
        check(&body, &["caf\u{e9}"], "caf\u{e9}", 1, 200, 151);
    }
    #[test]
    fn non_ascii_only_greek_term_is_kept_in_scoped_window() {
        let body = fixture(&[
            (5, "\u{394}\u{395}\u{39b}\u{3a4}\u{391}"),
            (134, "\u{394}\u{395}\u{39b}\u{3a4}\u{391}"),
        ]);
        let term = "\u{3b4}\u{3b5}\u{3bb}\u{3c4}\u{3b1}";
        check(&body, &[term], term, 41, 190, 134);
    }
    #[test]
    fn existing_literal_match_remains_first_priority() {
        let body = fixture(&[(10, "CAF\u{c9}"), (169, "cafe caf\u{e9}")]);
        check(&body, &["caf\u{e9}"], "caf\u{e9}", 1, 200, 169);
    }
    #[test]
    fn exact_file_or_symbol_query_keeps_prefix() {
        let body = fixture(&[(169, "CAF\u{c9}")]);
        for query in ["manual.md", "MANUAL.FIELD NOTES"] {
            let (start, end, _) = select(&body, &hit(&["caf\u{e9}"], 1, 200), query).unwrap();
            assert_eq!((start, end), (1, 72));
        }
    }
    #[test]
    fn no_usable_term_and_exact_outside_scope_do_not_expand_selection() {
        let body = fixture(&[(188, "CAF\u{c9}")]);
        let (start, end, _) = select(&body, &hit(&["caf\u{e9}"], 1, 140), "caf\u{e9}").unwrap();
        assert_eq!((start, end), (1, 72));
        let (start, end, _) = select(&body, &hit(&["missing"], 1, 200), "missing").unwrap();
        assert_eq!((start, end), (1, 72));
    }
    #[test]
    fn existing_ascii_han_and_multiline_match_are_unchanged() {
        let body = fixture(&[
            (100, "CODEPROBE"),
            (140, "\u{6c34}\u{6ef4}"),
            (177, "line A"),
            (178, "line B"),
        ]);
        check(&body, &["codeprobe"], "codeprobe", 1, 200, 100);
        check(
            &body,
            &["\u{6c34}\u{6ef4}"],
            "\u{6c34}\u{6ef4}",
            1,
            200,
            140,
        );
        check(&body, &["line a", "line b"], "line A\nline B", 1, 200, 177);
    }

    #[test]
    fn pasted_windows_or_classic_mac_multiline_query_keeps_contiguous_original_lines() {
        let body = fixture(&[(8, "lake"), (14, "route"), (146, "lake"), (147, "route")]);
        for query in ["lake\nroute", "lake\r\nroute", "lake\rroute"] {
            let (start, end, text) =
                select(&body, &hit(&["lake", "route"], 1, 200), query).unwrap();
            assert!(
                (start..=end).contains(&146) && (start..=end).contains(&147),
                "{query:?} missed 146/147: {start}..={end}"
            );
            assert_eq!(end - start + 1, 72);
            assert_eq!(
                text,
                body.lines()
                    .skip((start - 1) as usize)
                    .take(72)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            assert!(text.contains("lake\nroute"));
        }
    }
    #[test]
    fn a_normalized_multiline_query_can_retain_its_unique_low_budget_source() {
        let body = fixture(&[(146, "LAKE"), (147, "ROUTE")]);
        for query in ["lake\nroute", "lake\r\nroute", "lake\rroute"] {
            assert_eq!(unique_lines(&body, query), Some((146, 147)), "{query:?}");
            let (_, _, window) = select(&body, &hit(&["lake", "route"], 131, 200), query).unwrap();
            let mut rescue = LastResort::default();
            rescue.consider(
                Evidence {
                    file_path: "manual.md".into(),
                    start_line: 131,
                    end_line: 200,
                    content: window,
                    content_hash: "0".repeat(64),
                    revision: 1,
                    symbol: None,
                    score: 1.0,
                    sources: vec!["lexical".into()],
                },
                &body,
                query,
                3,
            );
            let selected = rescue.selected.expect("a unique two-line citation fits");
            assert_eq!((selected.start_line, selected.end_line), (146, 147));
            assert_eq!(selected.content, "LAKE\nROUTE");
        }
    }
    #[test]
    fn newline_normalization_does_not_pick_non_unique_rows_or_cross_hit_scope() {
        let body = fixture(&[(5, "lake"), (6, "route"), (146, "lake"), (147, "route")]);
        assert_eq!(unique_lines(&body, "lake\r\nroute"), None);
        let scope = hit(&["lake", "route"], 20, 130);
        let (start, end, text) = select(&body, &scope, "lake\r\nroute").unwrap();
        assert_eq!((start, end), (20, 91));
        assert!(!text.contains("lake\nroute"));
        let unique = fixture(&[(146, "lake"), (147, "route")]);
        assert_eq!(unique_lines(&unique, "lake\r\nroute"), Some((146, 147)));
        let (_, _, window) = select(&unique, &scope, "lake\r\nroute").unwrap();
        let mut rescue = LastResort::default();
        rescue.consider(
            Evidence {
                file_path: "manual.md".into(),
                start_line: 20,
                end_line: 91,
                content: window,
                content_hash: "0".repeat(64),
                revision: 1,
                symbol: None,
                score: 1.0,
                sources: vec!["lexical".into()],
            },
            &unique,
            "lake\r\nroute",
            3,
        );
        assert!(rescue.selected.is_none());
    }
}
