use base64::{Engine, engine::general_purpose::STANDARD};
use cap_std::fs::Dir;
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Read, path::Path, sync::LazyLock};

use crate::{Result, session::SessionStore};

pub(super) fn bind_source_ids(content: &mut Value) {
    if let Some(parts) = content.as_array_mut() {
        for part in parts {
            if matches!(part["type"].as_str(), Some("local_image" | "local_video")) {
                part["source_id"] = json!(uuid::Uuid::new_v4().simple().to_string());
            }
        }
    }
}

const MAX_ATTACHMENTS: usize = 20;
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 200_000;

static MENTIONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"@(?:"([^"]+)"|'([^']+)'|([^\s\x1c-\x1f]+))"#)
        .expect("constant attachment mention pattern")
});
static SPACES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t]{2,}").expect("constant attachment spacing pattern"));
static LINE_END_SPACES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t]+\n").expect("constant attachment line spacing pattern"));

#[derive(Debug)]
pub(super) struct PreparedInput {
    pub content: Value,
    pub attachments: Vec<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Media {
    Image,
    Video,
}

impl Media {
    fn tokens(self, bytes: u64) -> u64 {
        match self {
            Self::Image if bytes <= 256 * 1024 => 1024,
            Self::Image if bytes <= 1024 * 1024 => 1536,
            Self::Image => 2048,
            Self::Video if bytes <= 5 * 1024 * 1024 => 8192,
            Self::Video if bytes <= 50 * 1024 * 1024 => 16384,
            Self::Video => 32768,
        }
    }

    fn local_type(self) -> &'static str {
        match self {
            Self::Image => "local_image",
            Self::Video => "local_video",
        }
    }
}

fn media(path: &Path) -> Option<(Media, &'static str)> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let (kind, mime) = match extension.as_str() {
        "png" => (Media::Image, "image/png"),
        "jpg" | "jpeg" => (Media::Image, "image/jpeg"),
        "gif" => (Media::Image, "image/gif"),
        "bmp" => (Media::Image, "image/bmp"),
        "webp" => (Media::Image, "image/webp"),
        "tif" | "tiff" => (Media::Image, "image/tiff"),
        "mp4" => (Media::Video, "video/mp4"),
        "mov" => (Media::Video, "video/quicktime"),
        "m4v" => (Media::Video, "video/x-m4v"),
        "webm" => (Media::Video, "video/webm"),
        "avi" => (Media::Video, "video/x-msvideo"),
        "mkv" => (Media::Video, "video/x-matroska"),
        _ => return None,
    };
    Some((kind, mime))
}

struct Workspace {
    root: std::path::PathBuf,
    dir: Dir,
}

struct Snapshot {
    path: String,
    name: String,
    size: u64,
    version: String,
    bytes: Vec<u8>,
    media: Option<(Media, &'static str)>,
}

#[derive(Clone, Copy)]
enum ReadLimit {
    Explicit(u64),
    Recorded(u64),
}

impl ReadLimit {
    fn check(self, size: u64, requested: &str) -> Result<()> {
        match self {
            Self::Explicit(total) => {
                checked_total(total, size)?;
            }
            Self::Recorded(expected) if size != expected => {
                return Err(
                    format!("Attachment file size changed before delivery: {requested}").into(),
                );
            }
            Self::Recorded(_) => {}
        }
        Ok(())
    }

    fn check_read(self, size: u64, requested: &str) -> Result<()> {
        match self {
            Self::Recorded(expected) if size <= expected => Ok(()),
            _ => self.check(size, requested),
        }
    }
}

impl Workspace {
    fn new(root: &Path) -> Result<Self> {
        let root = root.canonicalize()?;
        let dir = Dir::open_ambient_dir(&root, cap_std::ambient_authority())?;
        Ok(Self { root, dir })
    }

    fn read(
        &self,
        requested: &str,
        limit: Option<ReadLimit>,
        keep_bytes: bool,
    ) -> Result<Snapshot> {
        if requested.is_empty() {
            return Err("Attachment path must be nonempty text.".into());
        }
        let resolved = reverie_platform::workspace_path(&self.root, requested)?;
        let relative = resolved.strip_prefix(&self.root)?;
        // Resolve first, then open through the workspace capability so a raced link cannot escape.
        let mut file = self.dir.open(relative)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(format!("Attachment path is not a file: {requested}").into());
        }
        if let Some(limit) = limit {
            limit.check(metadata.len(), requested)?;
        }
        let path = relative
            .to_str()
            .ok_or("Attachment paths must be valid Unicode.")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        let name = relative
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Attachment path has no valid filename.")?
            .to_owned();
        let mut bytes = Vec::new();
        let mut hash = Sha256::new();
        let mut size = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            size = size
                .checked_add(count as u64)
                .ok_or("Attachment file is too large.")?;
            if let Some(limit) = limit {
                limit.check_read(size, requested)?;
            }
            hash.update(&buffer[..count]);
            if keep_bytes {
                bytes.extend_from_slice(&buffer[..count]);
            }
        }
        if let Some(limit) = limit {
            limit.check(size, requested)?;
        }
        Ok(Snapshot {
            path,
            name,
            size,
            version: hash
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            bytes,
            media: media(relative),
        })
    }

    fn identity(&self, path: &str) -> String {
        format!(
            "{}\0{}",
            self.root.to_string_lossy().to_lowercase(),
            path.to_lowercase()
        )
    }
}

fn checked_total(total: u64, size: u64) -> Result<u64> {
    let combined = total.checked_add(size);
    if size > MAX_FILE_BYTES || combined.is_none_or(|total| total > MAX_TOTAL_BYTES) {
        return Err("Attachment exceeds the 50 MiB file / 200 MiB total limit.".into());
    }
    Ok(combined.expect("checked attachment byte total"))
}

fn allow_visual(config: &Value, model: &Value, kind: Media) -> Result<()> {
    match config["active_model_source"].as_str().unwrap_or("standard") {
        "standard" => {
            if model["supports_vision"] != true {
                return Err(
                    "Visual input unavailable: the current model requires supports_vision=true."
                        .into(),
                );
            }
            if kind == Media::Video {
                return Err("The current model does not support video input.".into());
            }
        }
        "modelscope" => {
            if kind == Media::Video {
                return Err("The ModelScope model does not support video input.".into());
            }
            if model["model_source"] != "modelscope"
                || model["provider"] != "openai-chat"
                || model["supports_vision"] != true
                || !model["vision_modalities"]
                    .as_array()
                    .is_some_and(|values| values.iter().any(|value| value == "image"))
            {
                return Err("Visual input unavailable: ModelScope image input requires supports_vision=true and image modality support on its configured route.".into());
            }
        }
        "nvidia" => {
            let modality = match kind {
                Media::Image => "image",
                Media::Video => "video",
            };
            if model["model_source"] != "nvidia"
                || model["provider"] != "openai-chat"
                || model["supports_vision"] != true
                || !model["vision_modalities"]
                    .as_array()
                    .is_some_and(|values| values.iter().any(|value| value == modality))
            {
                return Err(format!(
                    "Visual input unavailable: the NVIDIA model does not support {modality} input on its configured route."
                ).into());
            }
        }
        "custom" => {
            if kind == Media::Video
                || model["model_source"] != "custom"
                || model["supports_vision"] != true
            {
                return Err(
                    "Visual input unavailable: this custom model does not support image input."
                        .into(),
                );
            }
        }
        source => {
            return Err(format!("Visual input unavailable: model source {source:?} has no migrated Rust visual route.").into());
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum SourceRoot {
    Project,
    Execution,
}

impl SourceRoot {
    fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Execution => "execution",
        }
    }
}

fn marker(snapshot: &Snapshot, source_root: SourceRoot) -> Value {
    let (kind, mime) = snapshot.media.expect("validated media attachment");
    json!({"type":kind.local_type(),"file_path":snapshot.path,"file_name":snapshot.name,
        "mime_type":mime,"file_size":snapshot.size,"token_estimate":kind.tokens(snapshot.size),
        "version":snapshot.version,"sha256":snapshot.version,"workspace_root":source_root.as_str()})
}

fn visual_content(text: &str, attachments: &[Value]) -> Vec<Value> {
    let mut content = Vec::new();
    let mut sections = Vec::new();
    if !text.is_empty() {
        sections.push(text.to_owned());
    }
    if !attachments.is_empty() {
        let has_image = attachments.iter().any(|part| part["type"] == "local_image");
        let has_video = attachments.iter().any(|part| part["type"] == "local_video");
        let mut lines = vec![match (has_image, has_video) {
            (true, true) => "Attached local visual files:".to_owned(),
            (_, true) => "Attached local video files:".to_owned(),
            _ => "Attached local image files:".to_owned(),
        }];
        for part in attachments {
            let name = part["file_name"].as_str().unwrap_or_default();
            let path = part["file_path"].as_str().unwrap_or_default();
            lines.push(if name == path {
                format!("- {name}")
            } else {
                format!("- {name} ({path})")
            });
        }
        sections.push(lines.join("\n"));
    }
    if !sections.is_empty() {
        content.push(json!({"type":"text","text":sections.join("\n\n")}));
    }
    content.extend_from_slice(attachments);
    content
}

fn inline_media(
    workspace: &Workspace,
    text: &str,
    source_root: SourceRoot,
) -> Result<(String, Vec<Value>)> {
    let mut attachments = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = 0;
    let mut cleaned = String::new();
    for captures in MENTIONS.captures_iter(text) {
        let matched = captures.get(0).expect("whole attachment mention");
        if text[..matched.start()]
            .chars()
            .next_back()
            .is_some_and(|character| !python_whitespace(character))
        {
            continue;
        }
        let requested = (1..=3)
            .find_map(|index| captures.get(index))
            .expect("attachment mention path")
            .as_str();
        if media(Path::new(requested.trim_matches(python_whitespace))).is_none() {
            continue;
        }
        let snapshot = workspace.read(requested, None, false)?;
        if snapshot.media.is_none() {
            return Err(format!("Unsupported inline media format: {requested}").into());
        }
        cleaned.push_str(&text[cursor..matched.start()]);
        cursor = matched.end();
        if seen.insert(snapshot.path.to_lowercase()) {
            attachments.push(marker(&snapshot, source_root));
        }
    }
    if attachments.is_empty() {
        return Ok((text.to_owned(), attachments));
    }
    cleaned.push_str(&text[cursor..]);
    let cleaned = SPACES.replace_all(&cleaned, " ");
    let cleaned = LINE_END_SPACES.replace_all(&cleaned, "\n");
    Ok((
        cleaned.trim_matches(python_whitespace).to_owned(),
        attachments,
    ))
}

#[cfg(test)]
pub(super) fn prepare(
    root: &Path,
    text: &str,
    attachments: &Value,
    config: &Value,
    model: &Value,
) -> Result<PreparedInput> {
    prepare_with_roots(root, root, text, attachments, config, model)
}

pub(super) fn prepare_with_roots(
    project_root: &Path,
    execution_root: &Path,
    text: &str,
    attachments: &Value,
    config: &Value,
    model: &Value,
) -> Result<PreparedInput> {
    let cards = match attachments {
        Value::Null => &[][..],
        Value::Array(cards) => cards.as_slice(),
        _ => {
            return Err("Attachments must be an array; maximum 20 attachments per message.".into());
        }
    };
    if cards.len() > MAX_ATTACHMENTS {
        return Err("Maximum 20 attachments per message.".into());
    }
    let project_workspace = Workspace::new(project_root)?;
    let execution_workspace = Workspace::new(execution_root)?;
    let (clean_text, inline) = inline_media(&execution_workspace, text, SourceRoot::Execution)?;
    let mut seen: HashSet<String> = inline
        .iter()
        .filter_map(|part| part["file_path"].as_str())
        .map(|path| execution_workspace.identity(path))
        .collect();
    for part in &inline {
        allow_visual(
            config,
            model,
            if part["type"] == "local_video" {
                Media::Video
            } else {
                Media::Image
            },
        )?;
    }
    let mut has_visual = !inline.is_empty();
    let mut ordered = visual_content(&clean_text, &inline);
    let mut text_parts = vec![clean_text];
    let mut records = Vec::with_capacity(cards.len());
    let mut total = 0;
    for card in cards {
        let item = card
            .as_object()
            .ok_or("Attachment cards must be objects.")?;
        if item.get("status").is_some_and(|status| status != "ready") {
            return Err("Resolve failed or unfinished attachments before sending.".into());
        }
        let kind = match item.get("kind") {
            None => "reference",
            Some(Value::String(kind)) if matches!(kind.as_str(), "reference" | "copy") => kind,
            _ => return Err("Attachment kind must be reference or copy.".into()),
        };
        let requested = item
            .get("relativePath")
            .and_then(Value::as_str)
            .ok_or("Attachment relativePath must be nonempty text.")?;
        let snapshot = project_workspace.read(requested, Some(ReadLimit::Explicit(total)), true)?;
        total = checked_total(total, snapshot.size)?;
        if kind == "copy"
            && let Some(version) = item.get("version").filter(|version| !version.is_null())
        {
            let version = version
                .as_str()
                .ok_or("Attachment copy version must be text.")?;
            if !version.is_empty() && !version.eq_ignore_ascii_case(&snapshot.version) {
                return Err(format!("Attachment copy changed; re-import it: {requested}").into());
            }
        }
        let mut record = item.clone();
        record.remove("thumbnail");
        record.insert("relativePath".into(), json!(snapshot.path));
        record.insert("size".into(), json!(snapshot.size));
        record.insert("version".into(), json!(snapshot.version));
        record.insert("sha256".into(), json!(snapshot.version));
        if let Some((kind, _)) = snapshot.media {
            allow_visual(config, model, kind)?;
            has_visual = true;
            if seen.insert(project_workspace.identity(&snapshot.path)) {
                ordered.extend(visual_content(
                    "",
                    &[marker(&snapshot, SourceRoot::Project)],
                ));
            }
        } else {
            let decoded = std::str::from_utf8(&snapshot.bytes).map_err(|_| {
                format!("This binary format cannot be sent as text: {requested}. Use a supported image or a text file.")
            })?;
            let decoded = decoded.strip_prefix('\u{feff}').unwrap_or(decoded);
            let (line, excerpt) = line_number(item.get("line"))?;
            let mut body = if excerpt {
                let lines = python_lines(decoded);
                let start = line.saturating_sub(4).min(lines.len());
                let end = line.saturating_add(36).min(lines.len());
                lines[start..end].join("\n")
            } else {
                decoded.to_owned()
            };
            let cut = body
                .char_indices()
                .nth(MAX_TEXT_CHARS)
                .map(|(index, _)| index);
            if let Some(cut) = cut {
                body.truncate(cut);
            }
            let mut content = format!(
                "User attached: {requested} (SHA256 {}, line {line})\n{body}",
                snapshot.version
            );
            if cut.is_some() {
                content.push_str("\n[Content truncated at 200000 characters]");
            }
            record.insert("truncated".into(), json!(cut.is_some()));
            ordered.push(json!({"type":"text","text":content}));
            text_parts.push(content);
        }
        records.push(Value::Object(record));
    }
    Ok(PreparedInput {
        content: if has_visual {
            Value::Array(ordered)
        } else {
            json!(
                text_parts
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            )
        },
        attachments: records,
    })
}

fn python_whitespace(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}')
}

fn line_number(value: Option<&Value>) -> Result<(usize, bool)> {
    let value = match value {
        None | Some(Value::Null | Value::Bool(false)) => return Ok((1, false)),
        Some(Value::String(text)) if text.is_empty() => return Ok((1, false)),
        Some(value) => value,
    };
    let excerpt = !matches!(value, Value::Number(number) if number.as_f64() == Some(0.0));
    let number = match value {
        Value::Bool(true) => 1,
        Value::Number(number) => {
            if let Some(number) = number.as_i64() {
                i128::from(number)
            } else if let Some(number) = number.as_u64() {
                i128::from(number)
            } else {
                number
                    .as_f64()
                    .ok_or("Attachment line must be an integer.")?
                    .trunc() as i128
            }
        }
        Value::String(text) => text.trim_matches(python_whitespace).parse::<i128>()?,
        _ => return Err("Attachment line must be an integer.".into()),
    };
    Ok((usize::try_from(number.max(1))?, excerpt))
}

fn python_lines(text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if !matches!(
            character,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            continue;
        }
        result.push(&text[start..index]);
        start = index + character.len_utf8();
        if character == '\r' && characters.peek().is_some_and(|(_, next)| *next == '\n') {
            let (index, character) = characters.next().expect("peeked line feed");
            start = index + character.len_utf8();
        }
    }
    if start < text.len() {
        result.push(&text[start..]);
    }
    result
}

// Project every historical local marker into a fresh request, leaving stored messages lightweight.
#[cfg(test)]
pub(super) fn materialize_messages(
    root: &Path,
    messages: &[Value],
    config: &Value,
    model: &Value,
) -> Result<Vec<Value>> {
    materialize_messages_with_roots(root, root, messages, config, model)
}

#[cfg(test)]
pub(super) fn materialize_messages_with_roots(
    project_root: &Path,
    execution_root: &Path,
    messages: &[Value],
    config: &Value,
    model: &Value,
) -> Result<Vec<Value>> {
    materialize_recorded_messages(project_root, execution_root, messages, config, model, None)
}

pub(super) fn materialize_recorded_messages(
    project_root: &Path,
    execution_root: &Path,
    messages: &[Value],
    config: &Value,
    model: &Value,
    store: Option<&SessionStore>,
) -> Result<Vec<Value>> {
    let project_workspace = Workspace::new(project_root)?;
    let execution_workspace = Workspace::new(execution_root)?;
    let mut request = messages.to_vec();
    for message in &mut request {
        let Some(parts) = message.get_mut("content").and_then(Value::as_array_mut) else {
            continue;
        };
        let mut resolved = Vec::with_capacity(parts.len());
        for part in parts.iter() {
            if let Some(text) = part.as_str() {
                if !text.is_empty() {
                    resolved.push(json!({"type":"text","text":text}));
                }
                continue;
            }
            let Some(object) = part.as_object() else {
                continue;
            };
            let part_type = object
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if matches!(part_type.as_str(), "text" | "input_text" | "output_text") {
                let text = part["text"].as_str().unwrap_or_default();
                if !text.is_empty() {
                    resolved.push(json!({"type":"text","text":text}));
                }
                continue;
            }
            let kind = match part_type.as_str() {
                "local_image" => Media::Image,
                "local_video" => Media::Video,
                unsupported if unsupported.starts_with("local_") => {
                    return Err(format!("Unsupported local attachment type: {unsupported}").into());
                }
                _ => {
                    resolved.push(part.clone());
                    continue;
                }
            };
            let requested = match object.get("file_path") {
                Some(Value::String(path)) if !path.is_empty() => path.as_str(),
                None | Some(Value::Null | Value::String(_)) => object
                    .get("path")
                    .and_then(Value::as_str)
                    .filter(|path| !path.is_empty())
                    .ok_or("Local attachment file_path must be nonempty text.")?,
                _ => return Err("Local attachment file_path must be nonempty text.".into()),
            };
            let limit = object
                .get("file_size")
                .map(|size| {
                    size.as_u64()
                        .map(ReadLimit::Recorded)
                        .ok_or("Local attachment file_size must be a nonnegative integer.")
                })
                .transpose()?;
            // Markers written before root provenance was persisted used the execution root.
            let recorded = object
                .get("source_id")
                .map(|id| -> Result<Workspace> {
                    let id = id
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .ok_or("Local attachment source identity must be nonempty text.")?;
                    let store = store.ok_or("Local attachment source store is required.")?;
                    Workspace::new(&store.local_attachment_root(id, part)?)
                })
                .transpose()?;
            let workspace = if let Some(workspace) = &recorded {
                workspace
            } else {
                match object.get("workspace_root").and_then(Value::as_str) {
                    None | Some("execution") => &execution_workspace,
                    Some("project") => &project_workspace,
                    Some(other) => {
                        return Err(format!(
                            "Unsupported local attachment workspace root: {other}"
                        )
                        .into());
                    }
                }
            };
            let snapshot = workspace.read(requested, limit, true)?;
            let Some((actual_kind, mime)) = snapshot.media else {
                return Err(format!("Unsupported local attachment format: {requested}").into());
            };
            if kind != actual_kind {
                return Err(
                    format!("Local attachment type does not match its file: {requested}").into(),
                );
            }
            for field in ["version", "sha256"] {
                if let Some(version) = object.get(field) {
                    let version = version
                        .as_str()
                        .filter(|version| {
                            version.len() == 64
                                && version.bytes().all(|byte| byte.is_ascii_hexdigit())
                        })
                        .ok_or_else(|| {
                            format!("Local attachment {field} must be a SHA256 digest: {requested}")
                        })?;
                    if !version.eq_ignore_ascii_case(&snapshot.version) {
                        return Err(format!(
                            "Attachment content changed before delivery; re-attach it: {requested}"
                        )
                        .into());
                    }
                }
            }
            allow_visual(config, model, kind)?;
            let url = format!("data:{mime};base64,{}", STANDARD.encode(&snapshot.bytes));
            resolved.push(match kind {
                Media::Image => json!({"type":"image_url","image_url":{"url":url}}),
                Media::Video => json!({"type":"video_url","video_url":{"url":url}}),
            });
        }
        *parts = resolved;
    }
    Ok(request)
}

#[cfg(test)]
fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests;
