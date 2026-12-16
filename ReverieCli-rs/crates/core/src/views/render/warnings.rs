use regex::Regex;
use std::{collections::BTreeSet, sync::OnceLock};

#[derive(Debug, Clone, Default)]
pub struct AuthoringFacts {
    pub browser_storage: BTreeSet<String>,
    pub has_controls: bool,
    pub initializes_host: bool,
    pub saves_state: bool,
    pub has_capability_reference: bool,
    pub has_empty_capability_literal: bool,
}

fn tag_end(html: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, byte) in html.as_bytes()[start..].iter().enumerate() {
        if quote == Some(*byte) {
            quote = None;
        } else if quote.is_none() {
            if matches!(*byte, b'\'' | b'"') {
                quote = Some(*byte);
            } else if *byte == b'>' {
                return Some(start + offset + 1);
            }
        }
    }
    None
}

fn script_attributes(mut attributes: &str) -> (bool, String) {
    let mut external = false;
    let mut kind = String::new();
    while !attributes.is_empty() {
        attributes = attributes.trim_start();
        let end = attributes
            .find(|character: char| character.is_ascii_whitespace() || "=/".contains(character))
            .unwrap_or(attributes.len());
        if end == 0 {
            attributes = &attributes[attributes.chars().next().unwrap().len_utf8()..];
            continue;
        }
        let name = attributes[..end].to_ascii_lowercase();
        attributes = attributes[end..].trim_start();
        let mut value = "";
        if let Some(rest) = attributes.strip_prefix('=') {
            attributes = rest.trim_start();
            if let Some(quote) = attributes
                .chars()
                .next()
                .filter(|character| matches!(character, '\'' | '"'))
            {
                let rest = &attributes[1..];
                let end = rest.find(quote).unwrap_or(rest.len());
                value = &rest[..end];
                attributes = rest.get(end + 1..).unwrap_or_default();
            } else {
                let end = attributes
                    .find(char::is_whitespace)
                    .unwrap_or(attributes.len());
                value = &attributes[..end];
                attributes = &attributes[end..];
            }
        }
        if name == "src" {
            external = true;
        }
        if name == "type" {
            kind = value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
        }
    }
    (external, kind)
}

fn inspect_script(facts: &mut AuthoringFacts, script: &str) {
    static STORAGE: OnceLock<Regex> = OnceLock::new();
    static CAPABILITY: OnceLock<Regex> = OnceLock::new();
    static EMPTY: OnceLock<Regex> = OnceLock::new();
    for capture in STORAGE.get_or_init(|| Regex::new(r"\b(localStorage|sessionStorage)\s*\.\s*(?:getItem|setItem|removeItem|clear|key)\s*\(").unwrap()).captures_iter(script) {
        facts.browser_storage.insert(capture[1].into());
    }
    facts.initializes_host |= script.contains("ui/initialize");
    facts.saves_state |= script.contains("reverie/view-state");
    facts.has_capability_reference |= CAPABILITY
        .get_or_init(|| Regex::new(r"\bcapability\b").unwrap())
        .is_match(script);
    facts.has_empty_capability_literal |= EMPTY
        .get_or_init(|| Regex::new(r#"\bcapability\s*:\s*(?:"\s*"|'\s*')"#).unwrap())
        .is_match(script);
}

/// Advisory inline-script scan, not a JavaScript validator, browser run, or security gate.
pub(super) fn inspect(html: &str) -> AuthoringFacts {
    static SCRIPT_END: OnceLock<Regex> = OnceLock::new();
    static STYLE_END: OnceLock<Regex> = OnceLock::new();
    let script_end = SCRIPT_END.get_or_init(|| Regex::new(r"(?i)</script\s*>").unwrap());
    let style_end = STYLE_END.get_or_init(|| Regex::new(r"(?i)</style\s*>").unwrap());
    let mut facts = AuthoringFacts::default();
    let mut position = 0;
    while let Some(offset) = html[position..].find('<') {
        let start = position + offset;
        if html[start..].starts_with("<!--") {
            let Some(end) = html[start + 4..].find("-->") else {
                break;
            };
            position = start + 4 + end + 3;
            continue;
        }
        let Some(end) = tag_end(html, start + 1) else {
            break;
        };
        position = end;
        let tag = html[start + 1..end - 1].trim();
        if !tag.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        let name_end = tag
            .find(|character: char| character.is_ascii_whitespace() || character == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        facts.has_controls |= ["input", "select", "textarea", "button"].contains(&name.as_str());
        if !["script", "style"].contains(&name.as_str()) || tag.ends_with('/') {
            continue;
        }
        let close = if name == "script" {
            script_end
        } else {
            style_end
        };
        let Some(closing) = close.find(&html[end..]) else {
            break;
        };
        if name == "script" {
            let (external, kind) = script_attributes(&tag[name_end..]);
            if !external
                && [
                    "",
                    "module",
                    "text/javascript",
                    "application/javascript",
                    "text/ecmascript",
                    "application/ecmascript",
                ]
                .contains(&kind.as_str())
            {
                inspect_script(&mut facts, &html[end..end + closing.start()]);
            }
        }
        position = end + closing.end();
    }
    facts
}

pub(super) fn storage_warnings(facts: &AuthoringFacts) -> Vec<String> {
    facts.browser_storage.iter().map(|api| format!("Possible {api} call in an inline script: browser storage is unavailable in this sandbox. Use the Offline host integration example and reverie/view-state, then render a corrected replacement revision. Registration does not verify runtime behavior.")).collect()
}

pub fn desktop_authoring_warnings(facts: &AuthoringFacts) -> Vec<String> {
    let mut warnings = Vec::new();
    if facts.has_controls && !facts.initializes_host {
        warnings.push("Host initialization is not evident in this artifact. Verify ui/initialize, host theme updates and the Offline host integration example. Registration does not verify runtime behavior.".into());
    }
    if facts.has_controls && !facts.saves_state {
        warnings.push("Private state persistence is not evident in this artifact. Preserve meaningful inputs and selections with reverie/view-state and verify reopening. Correct the artifact through a replacement revision if needed.".into());
    }
    if facts.has_controls
        && facts.initializes_host
        && (!facts.has_capability_reference || facts.has_empty_capability_literal)
    {
        warnings.push("A missing capability reference or empty capability literal was found in inline scripts. Verify that initialized, state and every later host message include the actual capability returned by ui/initialize at the top level. Preserve the complete Offline host integration helper; registration does not verify runtime behavior.".into());
    }
    warnings
}
