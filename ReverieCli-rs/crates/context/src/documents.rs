use crate::catalog::Chunk;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

/// Keep the existing lexical base for ordinary headings.
fn anchor(title: &str) -> String {
    title
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|character| {
            if character.is_alphanumeric() || matches!(character, '_' | '-') {
                Some(character)
            } else if character.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// Allocate slugs in source order across all headings, not per title only.
/// An authored suffix and a generated suffix occupy the same namespace.
#[derive(Default)]
pub(crate) struct Anchors {
    occupied: BTreeSet<String>,
    next: BTreeMap<String, usize>,
}

impl Anchors {
    pub(crate) fn next(&mut self, title: &str) -> String {
        let base = anchor(title);
        let counter = self.next.entry(base.clone()).or_default();
        loop {
            let candidate = if *counter == 0 {
                base.clone()
            } else {
                format!("{base}-{counter}")
            };
            *counter += 1;
            if self.occupied.insert(candidate.clone()) {
                return candidate;
            }
        }
    }
}

/// Decode a copied URI fragment once. Never pass it to path resolution.
pub(crate) fn decode_fragment(fragment: &str) -> Result<Cow<'_, str>, &'static str> {
    if !fragment.contains('%') {
        return Ok(Cow::Borrowed(fragment));
    }
    let hex = |value: u8| char::from(value).to_digit(16).map(|digit| digit as u8);
    let mut bytes = fragment.bytes();
    let mut decoded = Vec::with_capacity(fragment.len());
    while let Some(value) = bytes.next() {
        if value == b'%' {
            let a = bytes
                .next()
                .and_then(hex)
                .ok_or("Invalid document anchor percent escape.")?;
            let b = bytes
                .next()
                .and_then(hex)
                .ok_or("Invalid document anchor percent escape.")?;
            decoded.push((a << 4) | b);
        } else {
            decoded.push(value);
        }
    }
    String::from_utf8(decoded)
        .map(Cow::Owned)
        .map_err(|_| "Document anchor is not valid UTF-8.")
}

fn chapter(title: &str) -> bool {
    if matches!(title, "序章" | "序言" | "前言" | "尾声" | "终章" | "后记") {
        return true;
    }
    let separator = |ch: char| ch.is_whitespace() || ":：、.．—-".contains(ch);
    if let Some(rest) = title.strip_prefix('第') {
        let suffix = rest.trim_start_matches(|ch: char| {
            ch.is_ascii_digit() || "零〇一二三四五六七八九十百千万两".contains(ch)
        });
        let mut chars = suffix.chars();
        return rest.len() != suffix.len()
            && chars.next().is_some_and(|ch| "章卷节回部篇幕".contains(ch))
            && chars.next().is_none_or(separator);
    }
    let lower = title.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("chapter ") else {
        return false;
    };
    let number = rest
        .trim_start()
        .split(separator)
        .next()
        .unwrap_or_default();
    !number.is_empty()
        && (number.bytes().all(|b| b.is_ascii_digit()) || {
            let mut roman = number.trim_start_matches('m');
            for (unit, five, ten) in [("c", "d", "m"), ("x", "l", "c"), ("i", "v", "x")] {
                if let Some(rest) = roman
                    .strip_prefix(unit)
                    .and_then(|r| r.strip_prefix(ten).or_else(|| r.strip_prefix(five)))
                {
                    roman = rest;
                } else {
                    roman = roman.strip_prefix(five).unwrap_or(roman);
                    for _ in 0..3 {
                        roman = roman.strip_prefix(unit).unwrap_or(roman);
                    }
                }
            }
            roman.is_empty()
        })
}

fn headings<'a>(lines: &[&'a str], rst: bool) -> Vec<(usize, &'a str, usize)> {
    let mut comment = false;
    let mut headings = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if comment {
            comment = !line.contains("-->");
            continue;
        }
        let indentation = raw.len() - raw.trim_start_matches(' ').len();
        if indentation >= 4 || raw.starts_with('\t') {
            continue;
        }
        if !rst && fence.is_none() && line.starts_with("<!--") {
            comment = !line.contains("-->");
            continue;
        }
        if !rst && let Some(character @ ('`' | '~')) = line.chars().next() {
            let count = line.chars().take_while(|next| *next == character).count();
            if count >= 3 {
                match fence {
                    Some((open, minimum))
                        if open == character
                            && count >= minimum
                            && line[count..].trim().is_empty() =>
                    {
                        fence = None;
                    }
                    None => fence = Some((character, count)),
                    _ => {}
                }
                continue;
            }
        }
        if fence.is_some() || line.is_empty() {
            continue;
        }
        let hashes = line
            .chars()
            .take_while(|character| *character == '#')
            .count();
        let atx = (1..=6).contains(&hashes) && line[hashes..].starts_with(char::is_whitespace);
        let heading = if atx {
            let title = line[hashes..].trim();
            let stripped = title.trim_end_matches('#');
            let title = if stripped.ends_with(char::is_whitespace) {
                stripped.trim_end()
            } else {
                title
            };
            (!title.is_empty()).then_some((title, hashes))
        } else if chapter(line) {
            Some((line, 1))
        } else {
            lines.get(index + 1).and_then(|underline| {
                let underline = underline.trim();
                let character = underline.chars().next()?;
                ((matches!(character, '=' | '-') || (rst && character == '~'))
                    && underline.len() >= 3
                    && underline.chars().all(|next| next == character))
                .then_some((line, if character == '=' { 1 } else { 2 }))
            })
        };
        if let Some((title, level)) = heading {
            headings.push((index, title, level));
        }
    }
    headings
}

pub(crate) fn parent_line(body: &str, line: u32) -> Option<u32> {
    let lines = body.lines().collect::<Vec<_>>();
    let headings = headings(&lines, false);
    let line = line.checked_sub(1)? as usize;
    let pos = headings
        .binary_search_by_key(&line, |&(index, _, _)| index)
        .ok()?;
    let (_, _, level) = headings[pos];
    headings[..pos]
        .iter()
        .rev()
        .find(|&&(_, _, depth)| depth < level)
        .map(|&(index, _, _)| (index + 1) as u32)
}

pub(crate) fn direct_child_lines(body: &str, line: u32) -> Vec<u32> {
    let lines = body.lines().collect::<Vec<_>>();
    let headings = headings(&lines, false);
    let Some(position) = line.checked_sub(1).and_then(|line| {
        headings
            .binary_search_by_key(&(line as usize), |&(index, _, _)| index)
            .ok()
    }) else {
        return Vec::new();
    };
    let depth = headings[position].2;
    let mut sibling_depth = usize::MAX;
    let mut children = Vec::new();
    for &(index, _, next_depth) in &headings[position + 1..] {
        if next_depth <= depth {
            break;
        }
        // A heading may skip levels. The first deeper heading is a child,
        // and anything deeper than that child belongs to its own branch.
        if next_depth <= sibling_depth {
            children.push((index + 1) as u32);
            sibling_depth = next_depth;
        }
    }
    children
}

pub(crate) fn sections(module: &str, body: &str, extension: &str) -> Vec<Chunk> {
    let lines = body.lines().collect::<Vec<_>>();
    let headings = headings(&lines, extension == "rst");
    let mut parents: Vec<(usize, String)> = Vec::new();
    headings
        .iter()
        .enumerate()
        .map(|(position, &(index, title, level))| {
            while parents.last().is_some_and(|(depth, _)| *depth >= level) {
                parents.pop();
            }
            let symbol = format!("{module}.{title}");
            let parent = parents.last().map(|(_, symbol)| symbol.clone());
            parents.push((level, symbol.clone()));
            let end = headings
                .get(position + 1)
                .map(|(index, _, _)| *index)
                .unwrap_or(lines.len());
            Chunk {
                name: title.to_owned(),
                symbol,
                kind: "PROPERTY".into(),
                start_line: (index + 1) as u32,
                end_line: end as u32,
                signature: title.to_owned(),
                documentation: String::new(),
                body: lines[index..end].join("\n"),
                language: match extension {
                    "md" | "mdx" => "markdown",
                    "rst" => "rst",
                    _ => "text",
                }
                .into(),
                parent,
            }
        })
        .collect()
}
