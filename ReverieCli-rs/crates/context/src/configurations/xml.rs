//! Reverie's source-span XML reader. It never loads a DTD or external entity.
use super::Chunk;
use std::collections::{BTreeMap, BTreeSet};

struct Element {
    name: String,
    symbol: String,
    chunk: usize,
    children: BTreeMap<String, usize>,
}

struct Reader<'a> {
    text: &'a str,
    position: usize,
    module: &'a str,
    language: &'a str,
    starts: Vec<usize>,
    chunks: Vec<Chunk>,
    stack: Vec<Element>,
    root_seen: bool,
}

fn name_start(ch: char) -> bool {
    matches!(ch,':'|'_'|'A'..='Z'|'a'..='z'|'\u{c0}'..='\u{d6}'|'\u{d8}'..='\u{f6}'|'\u{f8}'..='\u{2ff}'|'\u{370}'..='\u{37d}'|'\u{37f}'..='\u{1fff}'|'\u{200c}'..='\u{200d}'|'\u{2070}'..='\u{218f}'|'\u{2c00}'..='\u{2fef}'|'\u{3001}'..='\u{d7ff}'|'\u{f900}'..='\u{fdcf}'|'\u{fdf0}'..='\u{fffd}'|'\u{10000}'..='\u{effff}')
}
fn name_char(ch: char) -> bool {
    name_start(ch)
        || matches!(ch,'-'|'.'|'0'..='9'|'\u{b7}'|'\u{300}'..='\u{36f}'|'\u{203f}'..='\u{2040}')
}
fn xml_char(ch: char) -> bool {
    matches!(ch,'\t'|'\r'|'\n'|'\u{20}'..='\u{d7ff}'|'\u{e000}'..='\u{fffd}'|'\u{10000}'..='\u{10ffff}')
}

impl Reader<'_> {
    fn line(&self, position: usize) -> u32 {
        self.starts.partition_point(|start| *start <= position) as u32
    }
    fn error(&self, message: &str) -> String {
        format!("XML {message} at line {}.", self.line(self.position))
    }
    fn tail(&self) -> &str {
        &self.text[self.position..]
    }
    fn advance(&mut self, expected: &str) -> bool {
        if self.tail().starts_with(expected) {
            self.position += expected.len();
            true
        } else {
            false
        }
    }
    fn whitespace(&mut self) -> bool {
        let start = self.position;
        while let Some(ch) = self.tail().chars().next() {
            if !matches!(ch, ' ' | '\t' | '\r' | '\n') {
                break;
            }
            self.position += ch.len_utf8();
        }
        start != self.position
    }
    fn name(&mut self) -> Result<String, String> {
        let start = self.position;
        let ch = self
            .tail()
            .chars()
            .next()
            .ok_or_else(|| self.error("name is missing"))?;
        if !name_start(ch) {
            return Err(self.error("invalid name"));
        }
        self.position += ch.len_utf8();
        while let Some(ch) = self.tail().chars().next() {
            if !name_char(ch) {
                break;
            }
            self.position += ch.len_utf8();
        }
        Ok(self.text[start..self.position].into())
    }
    fn decode(&self, raw: &str) -> Result<String, String> {
        let mut result = String::new();
        let mut tail = raw;
        while let Some(index) = tail.find('&') {
            result.push_str(&tail[..index]);
            tail = &tail[index + 1..];
            let end = tail
                .find(';')
                .ok_or_else(|| self.error("unterminated entity reference"))?;
            let name = &tail[..end];
            let ch = match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = if let Some(value) = name.strip_prefix("#x") {
                        u32::from_str_radix(value, 16).ok()
                    } else {
                        name.strip_prefix('#')
                            .and_then(|value| value.parse::<u32>().ok())
                    };
                    code.and_then(char::from_u32).filter(|ch|xml_char(*ch)).ok_or_else(||self.error("unknown or invalid entity reference; external entities are disabled"))?
                }
            };
            result.push(ch);
            tail = &tail[end + 1..];
        }
        result.push_str(tail);
        Ok(result)
    }
    fn chunk(
        &self,
        name: String,
        symbol: String,
        parent: Option<String>,
        kind: &str,
        span: std::ops::Range<usize>,
        signature: String,
    ) -> Chunk {
        let first = self.line(span.start);
        let last = self.line(span.end.saturating_sub(1).max(span.start));
        let first_byte = self.starts[(first - 1) as usize];
        let last_byte = self
            .starts
            .get(last as usize)
            .copied()
            .unwrap_or(self.text.len());
        Chunk {
            name,
            symbol,
            kind: kind.into(),
            start_line: first,
            end_line: last,
            signature,
            documentation: String::new(),
            body: self.text[first_byte..last_byte]
                .trim_end_matches(['\n', '\r'])
                .replace("\r\n", "\n"),
            language: self.language.into(),
            parent,
        }
    }
    fn close(&mut self, name: &str) -> Result<(), String> {
        let element = self
            .stack
            .pop()
            .ok_or_else(|| self.error("closing element has no opener"))?;
        if name != element.name {
            return Err(self.error("closing element does not match opener"));
        }
        let end = self.position;
        let first = self.chunks[element.chunk].start_line as usize - 1;
        let last = self.line(end.saturating_sub(1));
        self.chunks[element.chunk].end_line = last;
        self.chunks[element.chunk].body = self.text[self.starts[first]
            ..self
                .starts
                .get(last as usize)
                .copied()
                .unwrap_or(self.text.len())]
            .trim_end_matches(['\n', '\r'])
            .replace("\r\n", "\n");
        Ok(())
    }
    fn start_element(&mut self) -> Result<(), String> {
        let start = self.position;
        self.position += 1;
        let name = self.name()?;
        let (parent, segment) = if let Some(parent) = self.stack.last_mut() {
            let count = parent.children.entry(name.clone()).or_default();
            *count += 1;
            (
                parent.symbol.clone(),
                if *count > 1 {
                    format!("{name}[{count}]")
                } else {
                    name.clone()
                },
            )
        } else {
            if self.root_seen {
                return Err(self.error("multiple root elements"));
            }
            self.root_seen = true;
            (self.module.to_owned(), name.clone())
        };
        let symbol = if parent.is_empty() {
            segment
        } else {
            format!("{parent}.{segment}")
        };
        let chunk = self.chunks.len();
        self.chunks.push(self.chunk(
            name.clone(),
            symbol.clone(),
            (!self.stack.is_empty()).then_some(parent),
            "CLASS",
            start..self.position,
            format!("<{name}>"),
        ));
        let mut attributes = BTreeSet::new();
        loop {
            let gap = self.whitespace();
            if self.advance("/>") {
                self.stack.push(Element {
                    name: name.clone(),
                    symbol,
                    chunk,
                    children: BTreeMap::new(),
                });
                return self.close(&name);
            }
            if self.advance(">") {
                self.stack.push(Element {
                    name,
                    symbol,
                    chunk,
                    children: BTreeMap::new(),
                });
                return Ok(());
            }
            if !gap {
                return Err(self.error("attribute requires whitespace"));
            }
            let attr_start = self.position;
            let attribute = self.name()?;
            if !attributes.insert(attribute.clone()) {
                return Err(self.error("duplicate attribute"));
            }
            self.whitespace();
            if !self.advance("=") {
                return Err(self.error("attribute equals sign is missing"));
            }
            self.whitespace();
            let quote = self
                .tail()
                .chars()
                .next()
                .filter(|ch| matches!(ch, '\'' | '"'))
                .ok_or_else(|| self.error("attribute value must be quoted"))?;
            self.position += 1;
            let value_start = self.position;
            let end = self
                .tail()
                .find(quote)
                .ok_or_else(|| self.error("unterminated attribute"))?
                + self.position;
            let raw = &self.text[value_start..end];
            if raw.contains('<') {
                return Err(self.error("less-than character in attribute"));
            }
            let value = self.decode(raw)?;
            self.position = end + 1;
            self.chunks.push(self.chunk(
                format!("@{attribute}"),
                format!("{symbol}.@{attribute}"),
                Some(symbol.clone()),
                "CONSTANT",
                attr_start..self.position,
                format!(
                    "@{attribute} = {}",
                    value.chars().take(80).collect::<String>()
                ),
            ));
        }
    }
    fn parse(&mut self) -> Result<(), String> {
        self.advance("\u{feff}");
        while self.position < self.text.len() {
            if self.tail().starts_with("<!--") {
                self.position += 4;
                let end = self
                    .tail()
                    .find("-->")
                    .ok_or_else(|| self.error("unterminated comment"))?;
                if self.tail()[..end].contains("--") {
                    return Err(self.error("double hyphen in comment"));
                }
                self.position += end + 3;
            } else if self.tail().starts_with("<![CDATA[") {
                if self.stack.is_empty() {
                    return Err(self.error("CDATA outside root element"));
                }
                self.position += 9;
                let end = self
                    .tail()
                    .find("]]>")
                    .ok_or_else(|| self.error("unterminated CDATA"))?;
                self.position += end + 3;
            } else if self.tail().starts_with("<?") {
                let declaration = self.tail().starts_with("<?xml ");
                if declaration && (self.root_seen || self.position > 3) {
                    return Err(self.error("XML declaration must precede document"));
                }
                self.position += 2;
                let end = self
                    .tail()
                    .find("?>")
                    .ok_or_else(|| self.error("unterminated processing instruction"))?;
                self.position += end + 2;
            } else if self.tail().starts_with("<!") {
                return Err(self.error("DTD and external entity declarations are disabled"));
            } else if self.advance("</") {
                let name = self.name()?;
                self.whitespace();
                if !self.advance(">") {
                    return Err(self.error("unterminated closing element"));
                }
                self.close(&name)?;
            } else if self.tail().starts_with('<') {
                self.start_element()?;
            } else {
                let start = self.position;
                let end = self
                    .tail()
                    .find('<')
                    .map(|index| index + start)
                    .unwrap_or(self.text.len());
                let raw = &self.text[start..end];
                if raw.contains("]]>") {
                    return Err(self.error("CDATA terminator in ordinary text"));
                }
                let decoded = self.decode(raw)?;
                if self.stack.is_empty() && !decoded.trim().is_empty() {
                    return Err(self.error("text outside root element"));
                }
                if let Some(element) = self.stack.last()
                    && !decoded.trim().is_empty()
                {
                    let first = self.chunks[element.chunk].signature.clone();
                    if first.ends_with('>') {
                        self.chunks[element.chunk].signature = format!(
                            "{} = {}",
                            element.name,
                            decoded.trim().chars().take(80).collect::<String>()
                        );
                    }
                }
                self.position = end;
            }
        }
        if !self.stack.is_empty() {
            return Err(self.error("unclosed element"));
        }
        if !self.root_seen {
            return Err(self.error("root element is missing"));
        }
        Ok(())
    }
}

pub(super) fn parse(module: &str, text: &str, language: &str) -> Result<Vec<Chunk>, String> {
    if let Some((position, _)) = text.char_indices().find(|(_, ch)| !xml_char(*ch)) {
        return Err(format!(
            "XML invalid character at line {}.",
            text[..position]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count()
                + 1
        ));
    }
    let mut reader = Reader {
        text,
        position: 0,
        module,
        language,
        starts: std::iter::once(0)
            .chain(text.match_indices('\n').map(|(index, _)| index + 1))
            .collect(),
        chunks: vec![],
        stack: vec![],
        root_seen: false,
    };
    reader.parse()?;
    Ok(reader.chunks)
}
