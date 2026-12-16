use crate::catalog::Chunk;

/// A lexical document anchor, not a compiler or language-service identifier.
pub(crate) fn anchor(title: &str) -> String {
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

fn chapter(title: &str) -> bool {
    if let Some(rest) = title.strip_prefix('第') {
        let number = rest
            .chars()
            .take_while(|character| {
                character.is_ascii_digit()
                    || "零〇一二三四五六七八九十百千万两".contains(*character)
            })
            .count();
        return number > 0
            && rest
                .chars()
                .nth(number)
                .is_some_and(|character| "章卷节回部篇幕".contains(character));
    }
    title
        .to_ascii_lowercase()
        .strip_prefix("chapter ")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|character| character.is_ascii_digit() || "ivxlcdm".contains(character))
}

pub(crate) fn sections(module: &str, body: &str, extension: &str) -> Vec<Chunk> {
    let lines = body.lines().collect::<Vec<_>>();
    let mut headings = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        let indentation = raw.len() - raw.trim_start_matches(' ').len();
        if indentation >= 4 || raw.starts_with('\t') {
            continue;
        }
        if let Some(character @ ('`' | '~')) = line.chars().next() {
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
                (matches!(character, '=' | '-' | '~')
                    && underline.len() >= 3
                    && underline.chars().all(|next| next == character))
                .then_some((line, if character == '=' { 1 } else { 2 }))
            })
        };
        if let Some((title, level)) = heading {
            headings.push((index, title, level));
        }
    }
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
