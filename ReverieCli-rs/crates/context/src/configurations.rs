use crate::catalog::{Chunk, Reference};
use serde_json::{Value, json};

mod godot;
mod toml;
mod xml;
mod yaml;

pub(crate) use godot::godot_resources;

pub(crate) fn asset_sections(module: &str, body: &str, language: &str) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut quoted = false;
    let mut comment_indent = None;
    for (index, raw) in body.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let name = match language {
            "tscn" | "tres" => {
                // A property may contain multiline text that looks like another header.
                let declaration = (!quoted && line.starts_with('['))
                    .then(|| godot::declaration(line))
                    .flatten();
                let mut chars = line.chars();
                while let Some(ch) = chars.next() {
                    match ch {
                        '\\' if quoted => {
                            chars.next();
                        }
                        '"' => quoted = !quoted,
                        ';' if !quoted => break,
                        _ => {}
                    }
                }
                declaration
            }
            "obj" => line
                .split('#')
                .next()
                .and_then(|text| text.split_once(char::is_whitespace))
                .filter(|(kind, _)| matches!(*kind, "o" | "g"))
                .map(|(_, name)| name.trim().to_owned()),
            "sass" => {
                let indent = raw.len() - raw.trim_start().len();
                if comment_indent.is_some_and(|i| indent > i) {
                    continue;
                }
                comment_indent = None;
                if line.starts_with("//") || line.starts_with("/*") {
                    comment_indent = Some(indent);
                    continue;
                }
                line.starts_with(['.', '#', '&', '%'])
                    .then(|| line.to_owned())
            }
            _ => None,
        };
        let Some(name) = name.filter(|s| !s.is_empty()) else {
            continue;
        };
        let row = (index + 1) as u32;
        chunks.push(Chunk {
            symbol: format!("{module}.{name}"),
            name,
            kind: "PROPERTY".into(),
            start_line: row,
            end_line: row,
            signature: line.chars().take(4096).collect(),
            documentation: String::new(),
            body: raw.chars().take(49_152).collect(),
            language: language.into(),
            parent: None,
        });
        if chunks.len() >= 512 {
            break;
        }
    }
    chunks
}

pub(crate) struct AssetReference {
    pub kind: &'static str,
    pub text: String,
    pub line: u32,
}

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
    if matches!(extension, "xml" | "tmx" | "svg") {
        return true;
    }
    if extension != "tsx" {
        return false;
    }
    let mut body = body.trim_start_matches('\u{feff}').trim_start();
    if body.starts_with("<?xml") {
        return true;
    }
    // Tiled TSX can omit the declaration and start with an inert XML
    // prologue. Inspect only the leading markup; never follow references.
    let mut xml_prologue = false;
    loop {
        let (start, end) = if body.starts_with("<!--") {
            ("<!--", "-->")
        } else if body.starts_with("<?") {
            ("<?", "?>")
        } else {
            break;
        };
        let Some((_, rest)) = body[start.len()..].split_once(end) else {
            return false;
        };
        xml_prologue = true;
        body = rest.trim_start();
    }
    body.strip_prefix("<tileset").is_some_and(|rest| {
        if xml_prologue {
            rest.starts_with('>') || rest.starts_with("/>") || rest.starts_with(xml::space)
        } else {
            // A bare TSX expression may also begin with a tileset element.
            // Unquoted JSX expressions, spreads and implicit booleans are
            // not evidence of an XML document.
            xml::has_xml_start_tail(rest)
        }
    })
}

pub(crate) fn xml_sections(module: &str, body: &str, language: &str) -> Vec<Chunk> {
    xml::parse(module, body, language).unwrap_or_default()
}

pub(crate) fn xml_status(
    body: &str,
    language: &str,
    resource_limit: usize,
) -> (Value, Option<Vec<AssetReference>>) {
    match xml::inspect(body, language, resource_limit) {
        Ok(resources) => (
            json!({"status":"ready","backend":"reverie_xml","source_ranges":"exact_lines","external_entities":"disabled","namespace_names":"lexical_qualified_names"}),
            resources,
        ),
        Err(error) => (
            json!({"status":"syntax_error","backend":"reverie_xml","error":error,"text_search_available":true,"external_entities":"disabled"}),
            None,
        ),
    }
}

pub(crate) fn json_status(
    body: &str,
    language: &str,
    resource_limit: usize,
) -> (Value, Option<Vec<AssetReference>>) {
    match serde_json::from_str::<Value>(body) {
        Ok(parsed) => {
            let resources = if language == "gltf"
                && resource_limit != 0
                && parsed["asset"]["version"].as_str() == Some("2.0")
            {
                // The existing validated span walker can see original lines and
                // duplicate fields that the materialized JSON object would lose.
                let mut spans = JsonSpans::new("", body, language, resource_limit);
                spans.value("", false, GltfPosition::Root);
                (!spans.ambiguous_gltf).then_some(spans.resources)
            } else {
                None
            };
            (
                json!({"status":"ready","backend":"native_json","source_ranges":"exact_lines"}),
                resources,
            )
        }
        Err(error) => (
            json!({"status":"syntax_error","backend":"native_json","error":error.to_string(),"text_search_available":true}),
            None,
        ),
    }
}

/// JSON syntax is validated first; the byte walker preserves each actual source span.
pub(crate) fn json_sections(module: &str, body: &str, language: &str) -> Vec<Chunk> {
    if serde_json::from_str::<Value>(body).is_err() {
        return vec![];
    }
    let mut parser = JsonSpans::new(module, body, language, 0);
    parser.value(module, true, GltfPosition::None);
    parser.chunks
}

#[derive(Clone, Copy)]
enum GltfPosition {
    None,
    Root,
    Entries(&'static str),
    Object(&'static str),
}

struct JsonSpans<'a> {
    text: &'a str,
    position: usize,
    lines: Vec<&'a str>,
    line_starts: Vec<usize>,
    chunks: Vec<Chunk>,
    language: &'a str,
    module: &'a str,
    resource_limit: usize,
    resources: Vec<AssetReference>,
    ambiguous_gltf: bool,
}

impl<'a> JsonSpans<'a> {
    fn new(module: &'a str, body: &'a str, language: &'a str, resource_limit: usize) -> Self {
        Self {
            text: body,
            position: 0,
            lines: body.lines().collect(),
            line_starts: std::iter::once(0)
                .chain(body.match_indices('\n').map(|(index, _)| index + 1))
                .collect(),
            chunks: vec![],
            language,
            module,
            resource_limit,
            resources: vec![],
            ambiguous_gltf: false,
        }
    }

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

    fn value(&mut self, parent: &str, emit: bool, gltf: GltfPosition) -> (&'static str, usize) {
        self.whitespace();
        match self.text.as_bytes()[self.position] {
            b'{' => {
                self.position += 1;
                self.whitespace();
                let mut count = 0;
                let (mut seen_buffers, mut seen_images) = (false, false);
                let (mut seen_uri, mut image_buffer_view) = (false, false);
                let mut uri = None;
                while self.text.as_bytes()[self.position] != b'}' {
                    let start = self.position;
                    let key = self.string();
                    self.whitespace();
                    self.position += 1; // Validated colon.
                    self.whitespace();
                    let value_start = self.position;
                    let symbol = format!("{parent}.{key}");
                    let child = match (gltf, key.as_str()) {
                        (GltfPosition::Root, "buffers") => {
                            self.ambiguous_gltf |= seen_buffers;
                            seen_buffers = true;
                            GltfPosition::Entries("gltf_buffer")
                        }
                        (GltfPosition::Root, "images") => {
                            self.ambiguous_gltf |= seen_images;
                            seen_images = true;
                            GltfPosition::Entries("gltf_image")
                        }
                        _ => GltfPosition::None,
                    };
                    let (kind, children) = self.value(&symbol, emit, child);
                    if let GltfPosition::Object(resource_kind) = gltf {
                        if resource_kind == "gltf_image" && key == "bufferView" {
                            image_buffer_view = true;
                        }
                        if key == "uri" {
                            if seen_uri {
                                uri = None;
                            } else if self.resources.len() < self.resource_limit
                                && let Ok(text) = serde_json::from_str::<String>(
                                    &self.text[value_start..self.position],
                                )
                                && !text
                                    .get(..5)
                                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
                            {
                                uri = Some(AssetReference {
                                    kind: resource_kind,
                                    text,
                                    line: self
                                        .line_starts
                                        .partition_point(|offset| *offset <= start)
                                        as u32,
                                });
                            }
                            seen_uri = true;
                        }
                    }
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
                if let Some(resource) = uri.filter(|_| !image_buffer_view) {
                    self.resources.push(resource);
                }
                ("CLASS", count)
            }
            b'[' => {
                self.position += 1;
                self.whitespace();
                let mut count = 0;
                while self.text.as_bytes()[self.position] != b']' {
                    let child = match gltf {
                        GltfPosition::Entries(kind) => GltfPosition::Object(kind),
                        _ => GltfPosition::None,
                    };
                    self.value(parent, false, child);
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
