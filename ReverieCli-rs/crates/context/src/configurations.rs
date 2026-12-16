use crate::catalog::{Chunk, Reference};
use serde_json::{Value, json};

mod toml;
mod xml;
mod yaml;

pub(crate) fn yaml_sections(module: &str, body: &str) -> (Vec<Chunk>, Vec<Reference>) {
    yaml::parse(module, body).unwrap_or_default()
}
pub(crate) fn yaml_status(body: &str) -> Value {
    match yaml::parse("", body) {
        Ok(_) => {
            json!({"status":"ready","backend":"reverie_yaml","source_ranges":"exact_lines","tag_construction":"disabled","aliases":"source_references_not_expanded_bodies"})
        }
        Err(error) => {
            json!({"status":if error.contains("resource limit"){"resource_limit"}else{"syntax_error"},"backend":"reverie_yaml","error":error,"text_search_available":true})
        }
    }
}

pub(crate) fn toml_sections(module: &str, body: &str) -> Vec<Chunk> {
    toml::parse(module, body).unwrap_or_default()
}
pub(crate) fn toml_status(body: &str) -> Value {
    match toml::parse("", body) {
        Ok(_) => json!({"status":"ready","backend":"reverie_toml","source_ranges":"exact_lines"}),
        Err(error) => {
            json!({"status":if error.contains("nesting resource limit"){"resource_limit"}else{"syntax_error"},"backend":"reverie_toml","error":error,"text_search_available":true})
        }
    }
}

pub(crate) fn is_xml(extension: &str, body: &str) -> bool {
    matches!(extension, "xml" | "tmx")
        || extension == "tsx" && {
            let body = body.trim_start_matches('\u{feff}').trim_start();
            body.starts_with("<?xml")
                || body.starts_with("<tileset ")
                || body.starts_with("<tileset>")
        }
}

pub(crate) fn xml_sections(module: &str, body: &str, language: &str) -> Vec<Chunk> {
    xml::parse(module, body, language).unwrap_or_default()
}

pub(crate) fn xml_status(body: &str) -> Value {
    match xml::parse("", body, "xml") {
        Ok(_) => {
            json!({"status":"ready","backend":"reverie_xml","source_ranges":"exact_lines","external_entities":"disabled","namespace_names":"lexical_qualified_names"})
        }
        Err(error) => {
            json!({"status":"syntax_error","backend":"reverie_xml","error":error,"text_search_available":true,"external_entities":"disabled"})
        }
    }
}

pub(crate) fn json_status(body: &str) -> Value {
    match serde_json::from_str::<Value>(body) {
        Ok(_) => json!({"status":"ready","backend":"native_json","source_ranges":"exact_lines"}),
        Err(error) => {
            json!({"status":"syntax_error","backend":"native_json","error":error.to_string(),"text_search_available":true})
        }
    }
}

/// JSON syntax is validated first; the byte walker preserves each actual source span.
pub(crate) fn json_sections(module: &str, body: &str, language: &str) -> Vec<Chunk> {
    if serde_json::from_str::<Value>(body).is_err() {
        return vec![];
    }
    let mut parser = JsonSpans {
        text: body,
        position: 0,
        lines: body.lines().collect(),
        line_starts: std::iter::once(0)
            .chain(body.match_indices('\n').map(|(index, _)| index + 1))
            .collect(),
        chunks: vec![],
        language,
        module,
    };
    parser.value(module, true);
    parser.chunks
}

struct JsonSpans<'a> {
    text: &'a str,
    position: usize,
    lines: Vec<&'a str>,
    line_starts: Vec<usize>,
    chunks: Vec<Chunk>,
    language: &'a str,
    module: &'a str,
}

impl JsonSpans<'_> {
    fn whitespace(&mut self) {
        while self
            .text
            .as_bytes()
            .get(self.position)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.position += 1;
        }
    }

    fn string(&mut self) -> String {
        let start = self.position;
        self.position += 1;
        while self.position < self.text.len() {
            match self.text.as_bytes()[self.position] {
                b'\\' => self.position += 2,
                b'"' => {
                    self.position += 1;
                    return serde_json::from_str(&self.text[start..self.position])
                        .expect("String was validated by serde_json before walking source spans.");
                }
                _ => self.position += 1,
            }
        }
        unreachable!("Validated JSON string has a closing quote.");
    }

    fn value(&mut self, parent: &str, emit: bool) -> (&'static str, usize) {
        self.whitespace();
        match self.text.as_bytes()[self.position] {
            b'{' => {
                self.position += 1;
                self.whitespace();
                let mut count = 0;
                while self.text.as_bytes()[self.position] != b'}' {
                    let start = self.position;
                    let key = self.string();
                    self.whitespace();
                    self.position += 1; // Validated colon.
                    self.whitespace();
                    let value_start = self.position;
                    let symbol = format!("{parent}.{key}");
                    let (kind, children) = self.value(&symbol, emit);
                    if emit {
                        let first = self.line_starts.partition_point(|offset| *offset <= start) - 1;
                        let last = self
                            .line_starts
                            .partition_point(|offset| *offset < self.position)
                            - 1;
                        let preview = self.text[value_start..self.position]
                            .chars()
                            .take(50)
                            .collect::<String>();
                        let signature = match kind {
                            "CLASS" => format!("{key}: {{...}}"),
                            "VARIABLE" => format!("{key}: [{children} items]"),
                            _ => format!("{key} = {preview}"),
                        };
                        self.chunks.push(Chunk {
                            name: key,
                            symbol,
                            kind: kind.into(),
                            start_line: (first + 1) as u32,
                            end_line: (last + 1) as u32,
                            signature,
                            documentation: String::new(),
                            body: self.lines[first..=last].join("\n"),
                            language: self.language.into(),
                            parent: (parent != self.module).then(|| parent.into()),
                        });
                    }
                    count += 1;
                    self.whitespace();
                    if self.text.as_bytes()[self.position] == b',' {
                        self.position += 1;
                        self.whitespace();
                    } else {
                        break;
                    }
                }
                self.position += 1;
                ("CLASS", count)
            }
            b'[' => {
                self.position += 1;
                self.whitespace();
                let mut count = 0;
                while self.text.as_bytes()[self.position] != b']' {
                    self.value(parent, false);
                    count += 1;
                    self.whitespace();
                    if self.text.as_bytes()[self.position] == b',' {
                        self.position += 1;
                        self.whitespace();
                    } else {
                        break;
                    }
                }
                self.position += 1;
                ("VARIABLE", count)
            }
            b'"' => {
                self.string();
                ("CONSTANT", 0)
            }
            _ => {
                while self
                    .text
                    .as_bytes()
                    .get(self.position)
                    .is_some_and(|byte| !byte.is_ascii_whitespace() && !b",]}".contains(byte))
                {
                    self.position += 1;
                }
                ("CONSTANT", 0)
            }
        }
    }
}
