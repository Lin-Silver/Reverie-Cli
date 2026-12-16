//! Reverie's non-executing YAML source reader. Scalar types are not constructed.
use crate::catalog::{Chunk, Reference};
use std::collections::{BTreeMap, BTreeSet};

enum Kind {
    Scalar,
    Mapping(Vec<Entry>),
    Sequence(Vec<usize>),
    Alias(String, usize),
    Nested(usize),
}
struct Node {
    first: usize,
    last: usize,
    kind: Kind,
}
struct Entry {
    key: String,
    first: usize,
    value: usize,
}
struct Reader<'a> {
    text: &'a str,
    position: usize,
    starts: Vec<usize>,
    nodes: Vec<Node>,
    anchors: BTreeMap<String, usize>,
    tag_handles: BTreeSet<String>,
}

impl Reader<'_> {
    fn content(&self, mut node: usize) -> usize {
        while let Kind::Nested(child) = self.nodes[node].kind {
            node = child;
        }
        node
    }
    fn tail(&self) -> &str {
        &self.text[self.position..]
    }
    fn line(&self) -> usize {
        self.starts.partition_point(|start| *start <= self.position) - 1
    }
    fn column(&self) -> usize {
        self.position - self.starts[self.line()]
    }
    fn error(&self, message: &str) -> String {
        format!("YAML {message} at line {}.", self.line() + 1)
    }
    fn advance(&mut self, token: &str) -> bool {
        if self.tail().starts_with(token) {
            self.position += token.len();
            true
        } else {
            false
        }
    }
    fn horizontal(&mut self) {
        while self.tail().starts_with([' ', '\t']) {
            self.position += 1;
        }
    }
    fn line_end(&mut self) -> Result<(), String> {
        self.horizontal();
        if self.tail().starts_with('#') {
            while !self.tail().is_empty() && !self.tail().starts_with('\n') {
                self.position += self.tail().chars().next().unwrap().len_utf8();
            }
        }
        if self.advance("\n") || self.tail().is_empty() {
            Ok(())
        } else {
            Err(self.error("has unexpected trailing content"))
        }
    }
    fn empty_lines(&mut self) -> Result<(), String> {
        loop {
            let start = self.position;
            self.horizontal();
            if self.tail().is_empty() {
                return Ok(());
            }
            if self.tail().starts_with(['#', '\n']) {
                self.line_end()?;
                continue;
            }
            if self.text[start..self.position].contains('\t') {
                return Err(self.error("indentation cannot contain tabs"));
            }
            return Ok(());
        }
    }
    fn flow_space(&mut self) {
        loop {
            self.horizontal();
            if self.tail().starts_with('#') {
                while !self.tail().is_empty() && !self.tail().starts_with('\n') {
                    self.position += self.tail().chars().next().unwrap().len_utf8();
                }
            }
            if !self.advance("\n") {
                return;
            }
        }
    }
    fn indicator(&self, token: &str) -> bool {
        self.tail()
            .strip_prefix(token)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with(char::is_whitespace))
    }
    fn mapping_colon(&self) -> Option<usize> {
        self.colon(false)
    }
    fn colon(&self, flow: bool) -> Option<usize> {
        let mut quote = None;
        let mut escaped = false;
        let mut depth = 0usize;
        let mut characters = self.tail().char_indices().peekable();
        while let Some((offset, ch)) = characters.next() {
            if ch == '\n' {
                break;
            }
            if let Some(delimiter) = quote {
                if delimiter == '\''
                    && ch == '\''
                    && characters.peek().is_some_and(|(_, next)| *next == '\'')
                {
                    characters.next();
                    continue;
                }
                if delimiter == '"' && ch == '\\' && !escaped {
                    escaped = true;
                    continue;
                }
                if ch == delimiter && !escaped {
                    quote = None;
                }
                escaped = false;
            } else {
                match ch {
                    '\'' | '"'
                        if offset == 0
                            || self.tail()[..offset].ends_with(|ch: char| {
                                ch.is_whitespace() || matches!(ch, '[' | '{' | ',' | ':')
                            }) =>
                    {
                        quote = Some(ch)
                    }
                    '[' | '{' => depth += 1,
                    ',' | ']' | '}' if flow && depth == 0 => break,
                    ']' | '}' => depth = depth.saturating_sub(1),
                    '#' if offset == 0 || self.tail()[..offset].ends_with(char::is_whitespace) => {
                        break;
                    }
                    ':' if depth == 0
                        && self.tail()[offset + 1..].chars().next().is_none_or(|next| {
                            next.is_whitespace() || flow && matches!(next, ',' | ']' | '}')
                        })
                        || ch == ':'
                            && depth == 0
                            && flow
                            && self.tail().starts_with(['\'', '"']) =>
                    {
                        return Some(self.position + offset);
                    }
                    _ => {}
                }
            }
        }
        None
    }
    fn allocate(&mut self, depth: usize) -> Result<usize, String> {
        if depth > 128 || self.nodes.len() >= 100_000 {
            return Err(self.error("nesting or node resource limit exceeded"));
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            first: self.line(),
            last: self.line(),
            kind: Kind::Scalar,
        });
        Ok(index)
    }
    fn quoted(&mut self) -> Result<String, String> {
        let quote = self.tail().chars().next().unwrap();
        self.position += 1;
        let mut value = String::new();
        while let Some(ch) = self.tail().chars().next() {
            self.position += ch.len_utf8();
            if ch == quote {
                if quote == '\'' && self.advance("'") {
                    value.push('\'');
                    continue;
                }
                return Ok(value);
            }
            if quote == '"' && ch == '\\' {
                let escaped = self
                    .tail()
                    .chars()
                    .next()
                    .ok_or_else(|| self.error("has an unterminated escape"))?;
                self.position += escaped.len_utf8();
                let decoded = match escaped {
                    '0' => '\0',
                    'a' => '\u{7}',
                    'b' => '\u{8}',
                    't' | '\t' => '\t',
                    'n' => '\n',
                    'v' => '\u{b}',
                    'f' => '\u{c}',
                    'r' => '\r',
                    'e' => '\u{1b}',
                    ' ' => ' ',
                    '"' => '"',
                    '/' => '/',
                    '\\' => '\\',
                    'N' => '\u{85}',
                    '_' => '\u{a0}',
                    'L' => '\u{2028}',
                    'P' => '\u{2029}',
                    '\n' => {
                        self.horizontal();
                        continue;
                    }
                    'x' | 'u' | 'U' => {
                        let count = match escaped {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let code = self
                            .tail()
                            .get(..count)
                            .filter(|code| code.bytes().all(|byte| byte.is_ascii_hexdigit()))
                            .ok_or_else(|| self.error("has an invalid Unicode escape"))?;
                        let decoded = u32::from_str_radix(code, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .ok_or_else(|| self.error("has an invalid Unicode scalar"))?;
                        self.position += count;
                        decoded
                    }
                    _ => return Err(self.error("has an invalid quoted escape")),
                };
                value.push(decoded);
            } else if ch == '\n' {
                self.horizontal();
                value.push(' ');
            } else {
                value.push(ch);
            }
        }
        Err(self.error("has an unterminated quoted scalar"))
    }
    fn name(&mut self) -> Result<String, String> {
        let start = self.position;
        while let Some(ch) = self.tail().chars().next() {
            if ch.is_whitespace() || matches!(ch, '[' | ']' | '{' | '}' | ',') {
                break;
            }
            self.position += ch.len_utf8();
        }
        if start == self.position {
            Err(self.error("has an empty anchor or alias"))
        } else {
            Ok(self.text[start..self.position].into())
        }
    }
    fn properties(&mut self, node: usize) -> Result<(), String> {
        let mut anchored = false;
        let mut tagged = false;
        loop {
            if self.advance("&") {
                if anchored {
                    return Err(self.error("has more than one anchor property"));
                }
                let name = self.name()?;
                if self.anchors.contains_key(&name) {
                    return Err(self.error("has a duplicate anchor"));
                }
                self.anchors.insert(name, node);
                anchored = true;
            } else if self.advance("!") {
                let tag_start = self.position - 1;
                if tagged {
                    return Err(self.error("has more than one tag property"));
                }
                if self.advance("<") {
                    let start = self.position;
                    while !self.tail().starts_with('>') {
                        let ch = self
                            .tail()
                            .chars()
                            .next()
                            .filter(|ch| !ch.is_whitespace())
                            .ok_or_else(|| self.error("has an invalid verbatim tag"))?;
                        self.position += ch.len_utf8();
                    }
                    if self.position == start {
                        return Err(self.error("has an empty verbatim tag"));
                    }
                    self.position += 1;
                } else {
                    while let Some(ch) = self.tail().chars().next() {
                        if ch.is_whitespace() || matches!(ch, '[' | ']' | '{' | '}' | ',') {
                            break;
                        }
                        self.position += ch.len_utf8();
                    }
                    let tag = &self.text[tag_start..self.position];
                    if let Some(end) = tag[1..].find('!') {
                        let handle = &tag[..end + 2];
                        if !self.tag_handles.contains(handle) || handle.len() == tag.len() {
                            return Err(self.error("tag handle is undefined or has no suffix"));
                        }
                    }
                }
                tagged = true;
            } else {
                return Ok(());
            }
            if !self.tail().is_empty() && !self.tail().starts_with(char::is_whitespace) {
                return Err(self.error("node properties require separation"));
            }
            self.horizontal();
        }
    }
    fn block(&mut self, indent: usize, depth: usize) -> Result<usize, String> {
        let node = self.allocate(depth)?;
        if self.indicator("-") {
            self.sequence(node, indent, depth)?;
        } else if self.mapping_colon().is_some() {
            self.mapping(node, indent, depth)?;
        } else {
            self.value_into(node, indent, depth, false, false)?;
        }
        Ok(node)
    }
    fn key(&mut self, colon: usize) -> Result<String, String> {
        let key = if self.tail().starts_with(['\'', '"']) {
            let key = self.quoted()?;
            self.horizontal();
            key
        } else {
            let key = self.text[self.position..colon].trim().to_owned();
            self.position = colon;
            key
        };
        if self.position != colon || !self.advance(":") {
            return Err(self.error("has an invalid mapping key"));
        }
        Ok(key)
    }
    fn mapping(&mut self, node: usize, indent: usize, depth: usize) -> Result<(), String> {
        let mut entries: Vec<Entry> = Vec::new();
        loop {
            let first = self.line();
            let colon = self
                .mapping_colon()
                .ok_or_else(|| self.error("mapping entry needs a colon"))?;
            let key = self.key(colon)?;
            self.horizontal();
            let value = self.allocate(depth + 1)?;
            self.value_into(value, indent, depth + 1, false, true)?;
            self.nodes[node].last = self.nodes[value].last.max(first);
            entries.retain(|entry| entry.key != key);
            entries.push(Entry { key, first, value });
            self.empty_lines()?;
            if self.tail().is_empty()
                || self.column() < indent
                || self.indicator("---")
                || self.indicator("...")
            {
                break;
            }
            if self.column() != indent {
                return Err(self.error("has unexpected mapping indentation"));
            }
            if self.indicator("-") {
                break;
            }
        }
        self.nodes[node].kind = Kind::Mapping(entries);
        Ok(())
    }
    fn sequence(&mut self, node: usize, indent: usize, depth: usize) -> Result<(), String> {
        let mut values = Vec::new();
        loop {
            if !self.indicator("-") {
                break;
            }
            self.position += 1;
            self.horizontal();
            let value = if !self.tail().starts_with(['\n', '#'])
                && !self.tail().is_empty()
                && (self.mapping_colon().is_some() || self.indicator("-"))
            {
                self.block(self.column(), depth + 1)?
            } else {
                let value = self.allocate(depth + 1)?;
                self.value_into(value, indent, depth + 1, false, false)?;
                value
            };
            self.nodes[node].last = self.nodes[value].last;
            values.push(value);
            self.empty_lines()?;
            if self.tail().is_empty() || self.column() < indent {
                break;
            }
            if self.column() != indent {
                return Err(self.error("has unexpected sequence indentation"));
            }
        }
        self.nodes[node].kind = Kind::Sequence(values);
        Ok(())
    }
    fn flow(&mut self, node: usize, depth: usize, mapping: bool) -> Result<(), String> {
        self.position += 1;
        self.flow_space();
        let closing = if mapping { "}" } else { "]" };
        let mut entries: Vec<Entry> = Vec::new();
        let mut values = Vec::new();
        while !self.advance(closing) {
            if self.tail().is_empty() {
                return Err(self.error("has an unterminated flow collection"));
            }
            if self.tail().starts_with(',') {
                return Err(self.error("flow sequence entries cannot be empty"));
            }
            let first = self.line();
            let mut has_value = true;
            let key = if mapping {
                let key = if let Some(colon) = self.colon(true) {
                    self.key(colon)?
                } else {
                    has_value = false;
                    if self.tail().starts_with(['\'', '"']) {
                        self.quoted()?
                    } else {
                        let start = self.position;
                        while let Some(ch) = self.tail().chars().next() {
                            if matches!(ch, ',' | '[' | ']' | '{' | '}' | '\n') {
                                break;
                            }
                            self.position += ch.len_utf8();
                        }
                        self.text[start..self.position].trim().to_owned()
                    }
                };
                self.flow_space();
                Some(key)
            } else {
                None
            };
            let value = self.allocate(depth + 1)?;
            if !mapping && let Some(colon) = self.colon(true) {
                let key = self.key(colon)?;
                self.flow_space();
                let child = self.allocate(depth + 2)?;
                self.value_into(child, 0, depth + 2, true, false)?;
                self.nodes[value].last = self.nodes[child].last;
                self.nodes[value].kind = Kind::Mapping(vec![Entry {
                    key,
                    first,
                    value: child,
                }]);
            } else if has_value {
                self.value_into(value, 0, depth + 1, true, false)?;
            }
            if let Some(key) = key {
                entries.retain(|entry| entry.key != key);
                entries.push(Entry { key, first, value });
            }
            values.push(value);
            self.flow_space();
            if self.advance(closing) {
                break;
            }
            if !self.advance(",") {
                return Err(self.error("flow collection needs a comma or closing delimiter"));
            }
            self.flow_space();
        }
        self.nodes[node].last = self.line();
        self.nodes[node].kind = if mapping {
            Kind::Mapping(entries)
        } else {
            Kind::Sequence(values)
        };
        Ok(())
    }
    fn scalar_block(&mut self, node: usize, indent: usize) -> Result<(), String> {
        self.position += 1;
        let mut explicit = None;
        let mut chomp = false;
        while let Some(ch) = self.tail().chars().next() {
            match ch {
                '1'..='9' if explicit.is_none() => {
                    explicit = ch.to_digit(10).map(|value| indent + value as usize)
                }
                '+' | '-' if !chomp => chomp = true,
                ' ' | '\t' | '#' | '\n' => break,
                _ => return Err(self.error("has an invalid block scalar header")),
            }
            self.position += 1;
        }
        self.line_end()?;
        let mut content_indent = explicit;
        while !self.tail().is_empty() {
            let start = self.position;
            let line = self.line();
            while self.tail().starts_with(' ') {
                self.position += 1;
            }
            let spaces = self.position - start;
            let blank = self.tail().starts_with('\n') || self.tail().is_empty();
            if !blank {
                if spaces <= indent {
                    self.position = start;
                    break;
                }
                let minimum = *content_indent.get_or_insert(spaces);
                if spaces < minimum {
                    self.position = start;
                    break;
                }
            }
            while !self.tail().is_empty() && !self.tail().starts_with('\n') {
                self.position += self.tail().chars().next().unwrap().len_utf8();
            }
            self.advance("\n");
            self.nodes[node].last = line;
        }
        Ok(())
    }
    fn value_into(
        &mut self,
        node: usize,
        indent: usize,
        depth: usize,
        flow: bool,
        indentless: bool,
    ) -> Result<(), String> {
        self.properties(node)?;
        let mut continuation_indent = None;
        if !flow && (self.tail().is_empty() || self.tail().starts_with(['\n', '#'])) {
            self.line_end()?;
            self.empty_lines()?;
            if !self.tail().is_empty()
                && (self.column() > indent
                    || indentless && self.column() == indent && self.indicator("-"))
            {
                let child = self.block(self.column(), depth + 1)?;
                self.nodes[node].last = self.nodes[child].last;
                self.nodes[node].kind = Kind::Nested(child);
            }
            return Ok(());
        }
        if self.tail().starts_with('[') {
            self.flow(node, depth, false)?;
        } else if self.tail().starts_with('{') {
            self.flow(node, depth, true)?;
        } else if self.tail().starts_with(['\'', '"']) {
            self.quoted()?;
            self.nodes[node].last = self.line();
        } else if self.advance("*") {
            let alias = self.name()?;
            let target = *self
                .anchors
                .get(&alias)
                .ok_or_else(|| self.error("alias has no preceding anchor"))?;
            self.nodes[node].last = self.line();
            self.nodes[node].kind = Kind::Alias(alias, target);
        } else if !flow && self.tail().starts_with(['|', '>']) {
            self.scalar_block(node, indent)?;
            return Ok(());
        } else {
            if self
                .tail()
                .starts_with(['@', '`', '%', '&', '!', '#', '|', '>'])
                || self.indicator("-")
                || self.indicator("?")
            {
                return Err(self.error("has an invalid plain scalar start"));
            }
            if !flow {
                let prefix = &self.text[self.starts[self.line()]..self.position];
                continuation_indent = Some(if prefix.trim().is_empty() {
                    self.column()
                } else {
                    indent + 1
                });
            }
            self.plain(flow)?;
            self.nodes[node].last = self.line();
        }
        if !flow {
            self.line_end()?;
            if let Some(minimum) = continuation_indent {
                self.empty_lines()?;
                while !self.tail().is_empty()
                    && self.column() >= minimum
                    && !self.indicator("---")
                    && !self.indicator("...")
                {
                    self.plain(false)?;
                    self.nodes[node].last = self.line();
                    self.line_end()?;
                    self.empty_lines()?;
                }
            }
        }
        Ok(())
    }
    fn plain(&mut self, flow: bool) -> Result<(), String> {
        let start = self.position;
        while let Some(ch) = self.tail().chars().next() {
            if ch == '\n' || flow && matches!(ch, ',' | ']' | '}' | '[' | '{') {
                break;
            }
            if ch == '#'
                && (self.position == start
                    || self.text[..self.position].ends_with(char::is_whitespace))
            {
                break;
            }
            if ch == ':'
                && self.tail()[1..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
            {
                return Err(self.error("has a mapping delimiter inside a plain scalar"));
            }
            self.position += ch.len_utf8();
        }
        Ok(())
    }
}

fn display_key(key: &str) -> String {
    if !key.is_empty()
        && key
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
    {
        key.into()
    } else {
        serde_json::to_string(key).expect("Rust strings serialize as JSON.")
    }
}
fn emit(
    reader: &Reader<'_>,
    node: usize,
    module: &str,
    parent: Option<&str>,
    lines: &[&str],
    output: &mut Vec<Chunk>,
    owners: &mut BTreeMap<usize, String>,
) {
    let Kind::Mapping(entries) = &reader.nodes[reader.content(node)].kind else {
        return;
    };
    for entry in entries {
        let value = &reader.nodes[entry.value];
        let symbol = format!("{module}.{}", display_key(&entry.key));
        let (kind, signature, documentation) = match &reader.nodes[reader.content(entry.value)].kind
        {
            Kind::Mapping(_) => ("CLASS", format!("{}: {{...}}", entry.key), String::new()),
            Kind::Sequence(values) => (
                "VARIABLE",
                format!("{}: [{} items]", entry.key, values.len()),
                String::new(),
            ),
            Kind::Alias(name, target) => (
                "CONSTANT",
                format!("{}: *{name}", entry.key),
                format!(
                    "YAML source alias to anchor at line {}; reference is not an expanded source body.",
                    reader.nodes[*target].first + 1
                ),
            ),
            Kind::Scalar => (
                "CONSTANT",
                lines[entry.first].trim().chars().take(100).collect(),
                String::new(),
            ),
            Kind::Nested(_) => unreachable!("content resolves nested source nodes"),
        };
        output.push(Chunk {
            name: entry.key.clone(),
            symbol: symbol.clone(),
            kind: kind.into(),
            start_line: (entry.first + 1) as u32,
            end_line: (value.last + 1) as u32,
            signature,
            documentation,
            body: lines[entry.first..=value.last].join("\n"),
            language: "yaml".into(),
            parent: parent.map(str::to_owned),
        });
        assign_owner(reader, entry.value, &symbol, owners, false);
        emit(
            reader,
            entry.value,
            &symbol,
            Some(&symbol),
            lines,
            output,
            owners,
        );
    }
}

fn assign_owner(
    reader: &Reader<'_>,
    node: usize,
    symbol: &str,
    owners: &mut BTreeMap<usize, String>,
    only_missing: bool,
) {
    if only_missing && owners.contains_key(&node) {
        return;
    }
    owners.insert(node, symbol.into());
    match &reader.nodes[node].kind {
        Kind::Mapping(entries) => {
            for entry in entries {
                assign_owner(reader, entry.value, symbol, owners, only_missing);
            }
        }
        Kind::Sequence(values) => {
            for value in values {
                assign_owner(reader, *value, symbol, owners, only_missing);
            }
        }
        Kind::Nested(child) => assign_owner(reader, *child, symbol, owners, only_missing),
        _ => {}
    }
}

fn source_node(
    reader: &Reader<'_>,
    node: usize,
    symbol: String,
    name: String,
    lines: &[&str],
) -> Chunk {
    let value = &reader.nodes[node];
    Chunk {
        name,
        symbol,
        kind: "CONSTANT".into(),
        start_line: (value.first + 1) as u32,
        end_line: (value.last + 1) as u32,
        signature: lines[value.first].trim().chars().take(100).collect(),
        documentation: "Physical YAML source node; aliases reference it without expanding its body or constructing tagged objects.".into(),
        body: lines[value.first..=value.last].join("\n"),
        language: "yaml".into(),
        parent: None,
    }
}

pub(super) fn parse(module: &str, original: &str) -> Result<(Vec<Chunk>, Vec<Reference>), String> {
    if original
        .chars()
        .any(|ch| ch < ' ' && !matches!(ch, '\t' | '\n' | '\r') || ch == '\u{7f}')
    {
        return Err("YAML has an invalid source control character.".into());
    }
    let text = original
        .strip_prefix('\u{feff}')
        .unwrap_or(original)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let starts = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
        .collect();
    let mut reader = Reader {
        text: &text,
        position: 0,
        starts,
        nodes: Vec::new(),
        anchors: BTreeMap::new(),
        tag_handles: ["!".into(), "!!".into()].into_iter().collect(),
    };
    reader.empty_lines()?;
    let mut directives = false;
    let mut version_seen = false;
    let mut declared_handles = BTreeSet::new();
    while reader.tail().starts_with('%') {
        let line = reader.tail().split('\n').next().unwrap().to_owned();
        let fields = line
            .split_whitespace()
            .take_while(|field| !field.starts_with('#'))
            .collect::<Vec<_>>();
        if fields.first() == Some(&"%YAML") {
            if version_seen || fields.len() != 2 || !matches!(fields[1], "1.1" | "1.2") {
                return Err(reader.error("version directive is invalid or duplicated"));
            }
            version_seen = true;
        } else if fields.first() == Some(&"%TAG") {
            if fields.len() != 3
                || !fields[1].starts_with('!')
                || !fields[1].ends_with('!')
                || !declared_handles.insert(fields[1].to_owned())
            {
                return Err(reader.error("tag directive is invalid or duplicated"));
            }
            reader.tag_handles.insert(fields[1].into());
        }
        reader.position += line.len();
        reader.line_end()?;
        reader.empty_lines()?;
        directives = true;
    }
    if reader.indicator("---") {
        reader.position += 3;
        reader.horizontal();
        if reader.tail().is_empty() || reader.tail().starts_with(['#', '\n']) {
            reader.line_end()?;
            reader.empty_lines()?;
        }
    } else if directives {
        return Err(reader.error("directives require an explicit document start"));
    }
    if reader.tail().is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let root = reader.block(reader.column(), 0)?;
    reader.empty_lines()?;
    if reader.indicator("...") {
        reader.position += 3;
        reader.line_end()?;
        reader.empty_lines()?;
    }
    if !reader.tail().is_empty() {
        return Err(reader.error("expected a single complete document"));
    }
    let mut chunks = Vec::new();
    let mut owners = BTreeMap::new();
    let lines = text.lines().collect::<Vec<_>>();
    emit(
        &reader,
        root,
        module,
        None,
        &lines,
        &mut chunks,
        &mut owners,
    );
    for (name, node) in &reader.anchors {
        let symbol = format!("{module}.@yaml_anchor_{node}");
        chunks.push(source_node(
            &reader,
            *node,
            symbol.clone(),
            format!("&{name}"),
            &lines,
        ));
        assign_owner(&reader, *node, &symbol, &mut owners, true);
    }
    let mut references = Vec::new();
    for (node, value) in reader.nodes.iter().enumerate() {
        let Kind::Alias(name, target) = &value.kind else {
            continue;
        };
        let source = owners.entry(node).or_insert_with(|| {
            let symbol = format!("{module}.@yaml_alias_{node}");
            chunks.push(source_node(
                &reader,
                node,
                symbol.clone(),
                format!("*{name}"),
                &lines,
            ));
            symbol
        });
        references.push(Reference {
            source: source.clone(),
            target: format!("{module}.@yaml_anchor_{target}"),
            kind: "yaml_alias".into(),
            line: (value.first + 1) as u32,
        });
    }
    // The existing catalog persists at most 512 chunks for a file.
    if chunks.len() > 512 {
        return Err(
            "YAML structural node resource limit exceeded; text search remains available.".into(),
        );
    }
    Ok((chunks, references))
}
