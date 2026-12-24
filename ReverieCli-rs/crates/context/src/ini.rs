use crate::catalog::Chunk;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) fn status(body: &str) -> Value {
    match sections("", body) {
        Ok(_) => json!({"status":"ready","backend":"native_ini","source_ranges":"exact_lines",
            "default_inheritance":"DEFAULT options retain their original source scope"}),
        Err(error) => {
            json!({"status":"syntax_error","backend":"native_ini","error":error,"text_search_available":true})
        }
    }
}

/// Structural keys retain original source; signatures do not execute interpolation.
pub(crate) fn sections(module: &str, body: &str) -> Result<Vec<Chunk>, String> {
    let lines = body.lines().collect::<Vec<_>>();
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut seen_sections = BTreeSet::new();
    let mut seen_options = BTreeSet::new();
    let mut section: Option<usize> = None;
    let mut option: Option<(usize, usize)> = None;
    for (index, raw) in lines.iter().enumerate() {
        let text = raw.trim();
        if text.is_empty() || text.starts_with([';', '#']) {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if let Some((previous, minimum)) = option
            && indent > minimum
        {
            chunks[previous].end_line = (index + 1) as u32;
            continue;
        }
        if let Some(name) = text
            .strip_prefix('[')
            .and_then(|text| text.rsplit_once(']').map(|(name, _)| name))
        {
            if name.is_empty() || !seen_sections.insert(name.to_owned()) {
                return Err(format!(
                    "Invalid or duplicate INI section at line {}.",
                    index + 1
                ));
            }
            if let Some(previous) = section {
                chunks[previous].end_line = index as u32;
            }
            let symbol = format!("{module}.{name}");
            section = Some(chunks.len());
            option = None;
            seen_options.clear();
            chunks.push(Chunk {
                name: name.into(),
                symbol,
                kind: "CLASS".into(),
                start_line: (index + 1) as u32,
                end_line: lines.len() as u32,
                signature: format!("[{name}]"),
                documentation: String::new(),
                body: String::new(),
                language: "ini".into(),
                parent: None,
            });
            continue;
        }
        let Some(parent) = section else {
            return Err(format!("INI option has no section at line {}.", index + 1));
        };
        let Some(delimiter) = text.find(['=', ':']) else {
            return Err(format!(
                "INI option has no delimiter at line {}.",
                index + 1
            ));
        };
        let name = text[..delimiter].trim().to_lowercase();
        if name.is_empty() || !seen_options.insert(name.clone()) {
            return Err(format!(
                "Invalid or duplicate INI option at line {}.",
                index + 1
            ));
        }
        let parent = chunks[parent].symbol.clone();
        let signature = format!(
            "{name} = {}",
            text[delimiter + 1..]
                .trim()
                .chars()
                .take(80)
                .collect::<String>()
        );
        option = Some((chunks.len(), indent));
        chunks.push(Chunk {
            symbol: format!("{parent}.{name}"),
            name,
            kind: "CONSTANT".into(),
            start_line: (index + 1) as u32,
            end_line: (index + 1) as u32,
            signature,
            documentation: String::new(),
            body: String::new(),
            language: "ini".into(),
            parent: Some(parent),
        });
    }
    for chunk in &mut chunks {
        chunk.body = lines[chunk.start_line as usize - 1..chunk.end_line as usize].join("\n");
    }
    Ok(chunks)
}
