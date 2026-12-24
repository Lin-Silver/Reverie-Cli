//! Reverie's TOML 1.0 source reader. Values are parsed without executing them.
use super::Chunk;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Part {
    key: String,
    index: usize,
}
type KeyPath = Vec<Part>;
#[derive(Clone, Copy)]
enum Slot {
    Table {
        declared: bool,
        dotted: bool,
        closed: bool,
    },
    ArrayTables(usize),
    Value,
}

struct Reader<'a> {
    text: &'a str,
    position: usize,
    module: &'a str,
    starts: Vec<usize>,
    scope: KeyPath,
    slots: BTreeMap<KeyPath, Slot>,
    chunks: Vec<(KeyPath, Chunk)>,
    chunk_positions: BTreeMap<KeyPath, usize>,
}

fn bare(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-')
}
fn display_key(key: &str) -> String {
    if !key.is_empty() && key.chars().all(bare) {
        key.into()
    } else {
        serde_json::to_string(key).expect("A Rust string always serializes as JSON.")
    }
}

impl Reader<'_> {
    fn tail(&self) -> &str {
        &self.text[self.position..]
    }
    fn line(&self, position: usize) -> u32 {
        self.starts.partition_point(|start| *start <= position) as u32
    }
    fn error(&self, message: &str) -> String {
        format!("TOML {message} at line {}.", self.line(self.position))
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
    fn comment(&mut self) -> Result<(), String> {
        if self.advance("#") {
            while let Some(ch) = self.tail().chars().next() {
                if matches!(ch, '\n' | '\r') {
                    break;
                }
                if ch < ' ' && ch != '\t' || ch == '\u{7f}' {
                    return Err(self.error("invalid control character in comment"));
                }
                self.position += ch.len_utf8();
            }
        }
        Ok(())
    }
    fn newline(&mut self) -> bool {
        self.advance("\r\n") || self.advance("\n")
    }
    fn space(&mut self) -> Result<(), String> {
        loop {
            let old = self.position;
            self.horizontal();
            self.comment()?;
            self.newline();
            if old == self.position {
                return Ok(());
            }
        }
    }
    fn symbol(&self, path: &[Part]) -> String {
        let path = path
            .iter()
            .map(|part| {
                format!(
                    "{}{}",
                    display_key(&part.key),
                    if part.index > 1 {
                        format!("[{}]", part.index)
                    } else {
                        String::new()
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(".");
        if self.module.is_empty() {
            path
        } else {
            format!("{}.{path}", self.module)
        }
    }
    fn emit(&mut self, path: &KeyPath, start: usize, end: usize, kind: &str, preview: &str) {
        let first = self.line(start);
        let last = self.line(end.saturating_sub(1).max(start));
        let name = path.last().map(|part| part.key.clone()).unwrap_or_default();
        let parent = (path.len() > 1).then(|| self.symbol(&path[..path.len() - 1]));
        let chunk = Chunk {
            name: name.clone(),
            symbol: self.symbol(path),
            kind: kind.into(),
            start_line: first,
            end_line: last,
            signature: format!("{name} = {}", preview.chars().take(80).collect::<String>()),
            documentation: String::new(),
            body: String::new(),
            language: "toml".into(),
            parent,
        };
        if let Some(index) = self.chunk_positions.get(path) {
            let existing = &mut self.chunks[*index].1;
            let first = existing.start_line.min(chunk.start_line);
            let last = existing.end_line.max(chunk.end_line);
            *existing = chunk;
            existing.start_line = first;
            existing.end_line = last;
        } else {
            self.chunk_positions.insert(path.clone(), self.chunks.len());
            self.chunks.push((path.clone(), chunk));
        }
        for length in 1..path.len() {
            if let Some(index) = self.chunk_positions.get(&path[..length]) {
                self.chunks[*index].1.end_line = self.chunks[*index].1.end_line.max(last);
            }
        }
    }
    fn string(&mut self, key: bool) -> Result<String, String> {
        let quote = self
            .tail()
            .chars()
            .next()
            .ok_or_else(|| self.error("string opener is missing"))?;
        self.position += 1;
        let pair = quote.to_string().repeat(2);
        let multiline = self.advance(&pair);
        if key && multiline {
            return Err(self.error("multiline key is invalid"));
        }
        if multiline {
            self.newline();
        }
        let mut value = String::new();
        loop {
            let ch = self
                .tail()
                .chars()
                .next()
                .ok_or_else(|| self.error("unterminated string"))?;
            if ch == quote {
                let count = self.tail().chars().take_while(|ch| *ch == quote).count();
                if !multiline {
                    self.position += 1;
                    return Ok(value);
                }
                if count >= 3 {
                    if count > 5 {
                        return Err(self.error("too many closing string quotes"));
                    }
                    value.extend(std::iter::repeat_n(quote, count - 3));
                    self.position += count;
                    return Ok(value);
                }
                value.extend(std::iter::repeat_n(quote, count));
                self.position += count;
                continue;
            }
            if quote == '"' && ch == '\\' {
                self.position += 1;
                let escape = self
                    .tail()
                    .chars()
                    .next()
                    .ok_or_else(|| self.error("unfinished escape"))?;
                if multiline && matches!(escape, ' ' | '\t' | '\r' | '\n') {
                    self.horizontal();
                    if !self.newline() {
                        return Err(self.error("multiline continuation requires a newline"));
                    }
                    loop {
                        let old = self.position;
                        self.horizontal();
                        self.newline();
                        if self.position == old {
                            break;
                        }
                    }
                    continue;
                }
                self.position += escape.len_utf8();
                let decoded = match escape {
                    'b' => '\u{8}',
                    't' => '\t',
                    'n' => '\n',
                    'f' => '\u{c}',
                    'r' => '\r',
                    '"' => '"',
                    '\\' => '\\',
                    'u' | 'U' => {
                        let count = if escape == 'u' { 4 } else { 8 };
                        let raw = self
                            .tail()
                            .get(..count)
                            .filter(|raw| raw.bytes().all(|byte| byte.is_ascii_hexdigit()))
                            .ok_or_else(|| self.error("invalid Unicode escape"))?;
                        let code = u32::from_str_radix(raw, 16)
                            .map_err(|_| self.error("invalid Unicode escape"))?;
                        self.position += count;
                        char::from_u32(code)
                            .ok_or_else(|| self.error("Unicode escape is not a scalar value"))?
                    }
                    _ => return Err(self.error("unknown string escape")),
                };
                value.push(decoded);
                continue;
            }
            if matches!(ch, '\r' | '\n') {
                if !multiline || !self.newline() {
                    return Err(self.error("invalid newline in string"));
                }
                value.push('\n');
                continue;
            }
            if ch < ' ' && ch != '\t' || ch == '\u{7f}' {
                return Err(self.error("invalid control character in string"));
            }
            self.position += ch.len_utf8();
            value.push(ch);
        }
    }
    fn key(&mut self) -> Result<Vec<String>, String> {
        let mut keys = Vec::new();
        loop {
            self.horizontal();
            let key = if self.tail().starts_with(['\'', '"']) {
                self.string(true)?
            } else {
                let start = self.position;
                while let Some(ch) = self.tail().chars().next().filter(|ch| bare(*ch)) {
                    self.position += ch.len_utf8();
                }
                if start == self.position {
                    return Err(self.error("invalid or missing key"));
                }
                self.text[start..self.position].into()
            };
            keys.push(key);
            self.horizontal();
            if !self.advance(".") {
                return Ok(keys);
            }
        }
    }
    fn table_path(
        &mut self,
        keys: &[String],
        dotted: bool,
        start: usize,
        emit: bool,
    ) -> Result<KeyPath, String> {
        let mut path = if dotted { self.scope.clone() } else { vec![] };
        for key in keys {
            path.push(Part {
                key: key.clone(),
                index: 0,
            });
            match self.slots.get(&path).copied() {
                Some(Slot::ArrayTables(index)) if !dotted => {
                    path.last_mut().expect("A key was appended.").index = index;
                }
                Some(Slot::Table { closed: false, .. }) => {}
                Some(_) => {
                    return Err(self.error("a scalar or sealed inline table cannot become a table"));
                }
                None => {
                    self.slots.insert(
                        path.clone(),
                        Slot::Table {
                            declared: false,
                            dotted,
                            closed: false,
                        },
                    );
                    if emit {
                        self.emit(&path, start, self.position, "CLASS", "[implicit table]");
                    }
                }
            }
        }
        Ok(path)
    }
    fn header(&mut self) -> Result<(), String> {
        let start = self.position;
        self.position += 1;
        let array = self.advance("[");
        let keys = self.key()?;
        let Some((name, parents)) = keys.split_last() else {
            return Err(self.error("empty table header"));
        };
        if !self.advance(if array { "]]" } else { "]" }) {
            return Err(self.error("table header is not closed"));
        }
        let mut path = self.table_path(parents, false, start, true)?;
        path.push(Part {
            key: name.clone(),
            index: 0,
        });
        if array {
            let count = match self.slots.get(&path).copied() {
                None => 1,
                Some(Slot::ArrayTables(count)) => count + 1,
                _ => return Err(self.error("table array conflicts with an existing value")),
            };
            self.slots.insert(path.clone(), Slot::ArrayTables(count));
            path.last_mut().expect("A key was appended.").index = count;
        } else if let Some(slot) = self.slots.get(&path)
            && !matches!(
                slot,
                Slot::Table {
                    declared: false,
                    dotted: false,
                    closed: false
                }
            )
        {
            return Err(self.error("table was already defined"));
        }
        self.slots.insert(
            path.clone(),
            Slot::Table {
                declared: true,
                dotted: false,
                closed: false,
            },
        );
        self.emit(
            &path,
            start,
            self.position,
            "CLASS",
            if array { "[[table]]" } else { "[table]" },
        );
        self.scope = path;
        Ok(())
    }
    fn assignment(&mut self, scope: &KeyPath, emit: bool, depth: usize) -> Result<(), String> {
        let start = self.position;
        let keys = self.key()?;
        if !self.advance("=") {
            return Err(self.error("key requires an equals sign"));
        }
        self.horizontal();
        let Some((name, parents)) = keys.split_last() else {
            return Err(self.error("missing key"));
        };
        let saved = std::mem::replace(&mut self.scope, scope.clone());
        let path_result = self.table_path(parents, true, start, emit);
        self.scope = saved;
        let mut path = path_result?;
        path.push(Part {
            key: name.clone(),
            index: 0,
        });
        if self.slots.insert(path.clone(), Slot::Value).is_some() {
            return Err(self.error("key or table is already defined"));
        }
        let (kind, preview) = self.value(&path, emit, depth)?;
        if emit {
            self.emit(&path, start, self.position, kind, &preview);
        }
        Ok(())
    }
    fn value(
        &mut self,
        path: &KeyPath,
        emit: bool,
        depth: usize,
    ) -> Result<(&'static str, String), String> {
        if depth >= 256 {
            return Err(self.error("nesting resource limit exceeded"));
        }
        if self.tail().starts_with(['\'', '"']) {
            return Ok(("CONSTANT", self.string(false)?));
        }
        if self.advance("[") {
            self.space()?;
            let mut count = 0;
            while !self.advance("]") {
                let mut child = path.clone();
                child.push(Part {
                    key: String::new(),
                    index: count + 1,
                });
                self.value(&child, false, depth + 1)?;
                count += 1;
                self.space()?;
                if self.advance("]") {
                    return Ok(("VARIABLE", format!("[{count} items]")));
                }
                if !self.advance(",") {
                    return Err(self.error("array values require commas"));
                }
                self.space()?;
            }
            return Ok(("VARIABLE", format!("[{count} items]")));
        }
        if self.advance("{") {
            self.slots.insert(
                path.clone(),
                Slot::Table {
                    declared: true,
                    dotted: false,
                    closed: false,
                },
            );
            self.horizontal();
            if !self.advance("}") {
                loop {
                    self.assignment(path, emit, depth + 1)?;
                    self.horizontal();
                    if self.advance("}") {
                        break;
                    }
                    if !self.advance(",") {
                        return Err(self.error("inline table values require commas"));
                    }
                    self.horizontal();
                }
            }
            for (key, slot) in &mut self.slots {
                if key.starts_with(path)
                    && let Slot::Table { closed, .. } = slot
                {
                    *closed = true;
                }
            }
            return Ok(("CLASS", "{...}".into()));
        }
        let start = self.position;
        while self
            .tail()
            .chars()
            .next()
            .is_some_and(|ch| !matches!(ch, ',' | ']' | '}' | '#' | '\r' | '\n'))
        {
            self.position += self
                .tail()
                .chars()
                .next()
                .expect("A character was checked.")
                .len_utf8();
        }
        let raw = self.text[start..self.position].trim_end_matches([' ', '\t']);
        if !scalar(raw) {
            return Err(self.error("invalid scalar value"));
        }
        Ok(("CONSTANT", raw.into()))
    }
    fn parse(mut self) -> Result<Vec<Chunk>, String> {
        while self.position < self.text.len() {
            self.space()?;
            if self.position == self.text.len() {
                break;
            }
            if self.tail().starts_with('[') {
                self.header()?;
            } else {
                self.assignment(&self.scope.clone(), true, 0)?;
            }
            self.horizontal();
            self.comment()?;
            if self.position < self.text.len() && !self.newline() {
                return Err(self.error("statement must end at a newline"));
            }
        }
        Ok(self
            .chunks
            .into_iter()
            .map(|(_, mut chunk)| {
                let start = self.starts[(chunk.start_line - 1) as usize];
                let end = self
                    .starts
                    .get(chunk.end_line as usize)
                    .copied()
                    .unwrap_or(self.text.len());
                chunk.body = self.text[start..end]
                    .trim_end_matches(['\r', '\n'])
                    .replace("\r\n", "\n");
                chunk
            })
            .collect())
    }
}

fn digits(raw: &str, radix: u32) -> Option<String> {
    let mut result = String::new();
    let mut previous = false;
    for ch in raw.chars() {
        if ch == '_' {
            if !previous {
                return None;
            }
            previous = false;
        } else if ch.is_ascii() && ch.is_digit(radix) {
            result.push(ch);
            previous = true;
        } else {
            return None;
        }
    }
    previous.then_some(result)
}
fn integer(raw: &str) -> bool {
    for (prefix, base) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(raw) = raw.strip_prefix(prefix) {
            return digits(raw, base).is_some_and(|raw| i64::from_str_radix(&raw, base).is_ok());
        }
    }
    let unsigned = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    digits(unsigned, 10).is_some_and(|value| {
        (value.len() == 1 || !value.starts_with('0'))
            && format!("{}{value}", if raw.starts_with('-') { "-" } else { "" })
                .parse::<i64>()
                .is_ok()
    })
}
fn float(raw: &str) -> bool {
    if ["inf", "+inf", "-inf", "nan", "+nan", "-nan"].contains(&raw) {
        return true;
    }
    let unsigned = raw.strip_prefix(['+', '-']).unwrap_or(raw);
    let mut exponent = unsigned.split(['e', 'E']);
    let base = exponent.next().unwrap_or("");
    let power = exponent.next();
    if exponent.next().is_some() {
        return false;
    }
    if power
        .is_some_and(|power| digits(power.strip_prefix(['+', '-']).unwrap_or(power), 10).is_none())
    {
        return false;
    }
    let mut decimal = base.split('.');
    let whole = decimal.next().unwrap_or("");
    let fraction = decimal.next();
    if decimal.next().is_some() || fraction.is_none() && power.is_none() {
        return false;
    }
    if !digits(whole, 10).is_some_and(|whole| whole.len() == 1 || !whole.starts_with('0'))
        || fraction.is_some_and(|raw| digits(raw, 10).is_none())
    {
        return false;
    }
    raw.replace('_', "")
        .parse::<f64>()
        .is_ok_and(f64::is_finite)
}
fn date(raw: &str) -> bool {
    if raw.len() != 10 || raw.as_bytes()[4] != b'-' || raw.as_bytes()[7] != b'-' {
        return false;
    }
    let number = |a, b| {
        raw.get(a..b)
            .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse::<u32>().ok())
    };
    let (Some(year), Some(month), Some(day)) = (number(0, 4), number(5, 7), number(8, 10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    day > 0 && day <= max
}
fn time(raw: &str, offset: bool) -> bool {
    if raw.len() < 8 || raw.as_bytes()[2] != b':' || raw.as_bytes()[5] != b':' {
        return false;
    }
    let number = |a, b| {
        raw.get(a..b)
            .filter(|text| text.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|text| text.parse::<u32>().ok())
    };
    if number(0, 2).is_none_or(|value| value > 23)
        || number(3, 5).is_none_or(|value| value > 59)
        || number(6, 8).is_none_or(|value| value > 60)
    {
        return false;
    }
    let mut tail = &raw[8..];
    if tail.starts_with('.') {
        let count = tail[1..].bytes().take_while(u8::is_ascii_digit).count();
        if count == 0 {
            return false;
        }
        tail = &tail[count + 1..];
    }
    if tail.is_empty() {
        return true;
    }
    if !offset {
        return false;
    }
    if matches!(tail, "Z" | "z") {
        return true;
    }
    tail.len() == 6
        && tail.starts_with(['+', '-'])
        && tail.as_bytes()[3] == b':'
        && tail[1..3].parse::<u32>().is_ok_and(|value| value <= 23)
        && tail[4..6].parse::<u32>().is_ok_and(|value| value <= 59)
}
fn scalar(raw: &str) -> bool {
    if matches!(raw, "true" | "false")
        || integer(raw)
        || float(raw)
        || date(raw)
        || time(raw, false)
    {
        return true;
    }
    raw.len() >= 19
        && raw.get(..10).is_some_and(date)
        && raw
            .get(10..11)
            .is_some_and(|gap| matches!(gap, "T" | "t" | " "))
        && raw.get(11..).is_some_and(|raw| time(raw, true))
}

pub(super) fn parse(module: &str, text: &str) -> Result<Vec<Chunk>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Reader {
        text,
        position: 0,
        module,
        starts: std::iter::once(0)
            .chain(text.match_indices('\n').map(|(index, _)| index + 1))
            .collect(),
        scope: vec![],
        slots: BTreeMap::new(),
        chunks: vec![],
        chunk_positions: BTreeMap::new(),
    }
    .parse()
}
