//! Read the ordinary Godot 4 text resource prelude, not scene values or assets.
use super::AssetReference;
use std::{borrow::Cow, collections::BTreeMap};

fn header(line: &str) -> Option<(&str, &str)> {
    let text = line.trim_start().strip_prefix('[')?;
    let end = text.find(|c: char| c.is_ascii_whitespace() || c == ']')?;
    (end != 0).then(|| (&text[..end], &text[end..]))
}

fn attributes(mut rest: &str) -> Option<BTreeMap<&str, Cow<'_, str>>> {
    let mut fields = BTreeMap::new();
    loop {
        rest = rest.trim_start();
        if let Some(end) = rest.strip_prefix(']') {
            let end = end.trim_start();
            return (end.is_empty() || end.starts_with(';')).then_some(fields);
        }
        let key_end = rest.find(|c: char| c.is_ascii_whitespace() || c == '=' || c == ']')?;
        let key = &rest[..key_end];
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        rest = rest[key_end..].trim_start().strip_prefix('=')?.trim_start();
        let (value, end) = if rest.starts_with('"') {
            let mut escaped = false;
            let close = rest.char_indices().skip(1).find_map(|(index, ch)| {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    return Some(index + 1);
                }
                None
            })?;
            let value = serde_json::from_str::<String>(&rest[..close]).ok()?;
            (Cow::Owned(value), close)
        } else {
            let end = rest.find(|c: char| c.is_ascii_whitespace() || c == ']')?;
            if end == 0 {
                return None;
            }
            (Cow::Borrowed(&rest[..end]), end)
        };
        if !rest[end..].starts_with(|c: char| c.is_ascii_whitespace() || c == ']')
            || fields.insert(key, value).is_some()
        {
            return None;
        }
        rest = &rest[end..];
    }
}

pub(super) fn declaration(line: &str) -> Option<String> {
    let (kind, params) = header(line)?;
    let key = match kind {
        "node" => "name",
        "sub_resource" | "ext_resource" => "id",
        _ => return None,
    };
    attributes(params)?.remove(key).map(Cow::into_owned)
}

pub(crate) fn godot_resources(
    body: &str,
    extension: &str,
    limit: usize,
) -> Option<Vec<AssetReference>> {
    let expected = match extension {
        "tscn" => "gd_scene",
        "tres" => "gd_resource",
        _ => return None,
    };
    if limit == 0 {
        return None;
    }
    let mut lines = body.trim_start_matches('\u{feff}').lines().enumerate();
    let (_, first) = lines.find(|(_, line)| {
        let line = line.trim_start();
        !line.is_empty() && !line.starts_with(';')
    })?;
    let (name, first) = header(first)?;
    if name != expected || attributes(first)?.get("format").map(Cow::as_ref) != Some("3") {
        return None;
    }
    let mut resources = Vec::new();
    for (line, raw) in lines {
        let text = raw.trim_start();
        if text.is_empty() || text.starts_with(';') {
            continue;
        }
        // Actual declarations are in the prelude, before subresources, node
        // properties and arbitrary multiline value text.
        let Some(("ext_resource", parameters)) = header(text) else {
            break;
        };
        if let Some(mut fields) = attributes(parameters)
            && let Some(Cow::Owned(text)) = fields.remove("path")
        {
            resources.push(AssetReference {
                kind: "godot_ext_resource",
                text,
                line: (line + 1) as u32,
            });
            if resources.len() == limit {
                break;
            }
        }
    }
    Some(resources)
}
