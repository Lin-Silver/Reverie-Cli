use super::*;
use regex::Regex;
use std::collections::HashSet;

pub(super) mod project_memory;
mod quality;
pub(super) mod recovery;
mod specialist;

pub(super) use specialist::{definitions as specialist_definitions, execute as execute_specialist};

const SCHEMA: &str = "reverie.writer.project.v1";
const DEFAULT_CHAPTER_MINIMUM: u64 = 3000;
const DEFAULT_CHAPTER_TARGET: u64 = 6000;
const DEFAULT_CHAPTER_MAXIMUM: u64 = 20000;

fn new_chapter_policy(target: u64) -> Result<(u64, Option<u64>, u64)> {
    let target = target.max(500);
    if target > DEFAULT_CHAPTER_MAXIMUM {
        return Err(format!("Writer chapter target cannot exceed {DEFAULT_CHAPTER_MAXIMUM} non-whitespace characters; split the chapter.").into());
    }
    Ok((
        target,
        (target >= DEFAULT_CHAPTER_MINIMUM).then_some(DEFAULT_CHAPTER_MINIMUM),
        DEFAULT_CHAPTER_MAXIMUM,
    ))
}

fn chapter_maximum(state: &Value) -> Result<Option<u64>> {
    match state.get("chapter_maximum_chars") {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|value| *value > 0)
            .map(Some)
            .ok_or_else(|| "Invalid Writer chapter maximum; original data was preserved.".into()),
    }
}

fn chapter_length_issue(chars: u64, minimum: u64, maximum: Option<u64>) -> Option<String> {
    if let Some(maximum) = maximum.filter(|limit| minimum > *limit) {
        Some(format!(
            "Writer delivery minimum {minimum} exceeds chapter maximum {maximum}; revise the chapter plan."
        ))
    } else if chars < minimum {
        Some(format!(
            "Only {chars} non-whitespace characters; planned-delivery minimum is {minimum}."
        ))
    } else {
        maximum.filter(|limit| chars > *limit).map(|maximum| format!(
            "Chapter has {chars} non-whitespace characters; maximum is {maximum}. Revise the full chapter without truncating the preserved draft."
        ))
    }
}
fn recommended_append_chars(minimum: u64, current: u64, maximum: Option<u64>) -> u64 {
    let shortage = minimum.saturating_sub(current);
    if shortage == 0 || maximum.is_some_and(|limit| minimum > limit) {
        return 0;
    }
    shortage
        .saturating_add(120u64.max(minimum.div_ceil(10)))
        .min(maximum.map_or(u64::MAX, |limit| limit.saturating_sub(current)))
}

const DOCUMENTS: &[(&str, &str, &str)] = &[
    ("world_bible", "01-world-bible.md", "World Bible"),
    ("cast_bible", "02-cast-bible.md", "Cast Bible"),
    (
        "story_architecture",
        "03-story-architecture.md",
        "Story Architecture",
    ),
    ("style_guide", "04-style-guide.md", "Style Guide"),
    ("roadmap", "05-roadmap.md", "Chapter Roadmap"),
];
const CONTINUITY_FIELDS: &[&str] = &[
    "key_events",
    "character_updates",
    "relationship_updates",
    "timeline_updates",
    "opened_threads",
    "advanced_threads",
    "resolved_threads",
    "foreshadowing_opened",
    "foreshadowing_resolved",
];

fn number(value: &Value, key: &str, default: u64) -> Result<u64> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value
            .as_u64()
            .ok_or_else(|| format!("Writer {key} must be a nonnegative integer.").into()),
    }
}

// An absent minimum on a historical control card keeps its prior behavior.
// A supplied malformed value must not silently weaken the prepared contract.
fn prepared_chapter_minimum(control: &Value) -> Result<Option<u64>> {
    match control.get("minimum_chars_to_commit") {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|minimum| *minimum > 0)
            .map(Some)
            .ok_or_else(|| "Writer prepared chapter minimum must be a positive integer.".into()),
    }
}

fn effective_chapter_delivery_minimum(current: u64, prepared: Option<u64>) -> u64 {
    current.max(prepared.unwrap_or(0))
}

fn scaled_chars(value: u64, percent: u64) -> Result<u64> {
    u64::try_from(u128::from(value) * u128::from(percent) / 100)
        .map_err(|_| "Writer length recommendation exceeds the supported integer range.".into())
}

fn context_draft_recommendation(
    minimum: u64,
    saved: Option<u64>,
    policy_minimum: Option<u64>,
    target: Option<u64>,
) -> Result<u64> {
    // The saved card and the explicit project policy are recommendations,
    // not substitutes for the current checked delivery minimum.
    let policy_target = if policy_minimum.is_some_and(|value| value > 0) {
        target.unwrap_or(0)
    } else {
        0
    };
    Ok(scaled_chars(minimum, 115)?
        .max(saved.unwrap_or(0))
        .max(policy_target))
}

fn next_chapter(chapter: u64) -> Result<u64> {
    chapter
        .checked_add(1)
        .ok_or_else(|| "Writer chapter exceeds the supported integer range.".into())
}

fn novel_id(raw: &str) -> Result<String> {
    let mut result = String::new();
    let mut separator = false;
    for ch in raw.trim().chars() {
        if ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            result.push(ch);
            separator = false;
        } else if !separator {
            result.push('-');
            separator = true;
        }
    }
    let result = result
        .trim_matches(['-', '_', '.'])
        .chars()
        .take(80)
        .collect::<String>();
    if result.is_empty() {
        return Err("novel_id must contain at least one letter or number.".into());
    }
    Ok(result)
}

fn output(root: &Path, args: &Value) -> Result<PathBuf> {
    safe_path(
        root,
        if text(args, "output_dir").is_empty() {
            "novels"
        } else {
            text(args, "output_dir")
        },
    )
}

fn state_path(project: &Path) -> Result<PathBuf> {
    safe_path(project, "tracking/state.json")
}
fn artifact(project: &Path, folder: &str, chapter: u64, extension: &str) -> Result<PathBuf> {
    safe_path(
        project,
        &format!(
            "{}chapter-{chapter:04}.{extension}",
            if folder.is_empty() {
                String::new()
            } else {
                format!("{folder}/")
            }
        ),
    )
}
fn read_text(path: &Path) -> Result<String> {
    normalize_text_bytes(&read_bytes(path, 16 * 1024 * 1024)?)
}
fn normalize_text_bytes(bytes: &[u8]) -> Result<String> {
    Ok(std::str::from_utf8(bytes)?
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n"))
}
fn prose(body: &str) -> &str {
    if body.starts_with('#') {
        body.splitn(3, '\n')
            .nth(2)
            .unwrap_or("")
            .trim_end_matches('\n')
    } else {
        body.trim_end_matches('\n')
    }
}
// Bibles may be edited outside the generated "# Heading\n\nBody" layout.
// A present but empty header is not completed evidence; count real content
// after the first ATX header, even when its optional blank line is absent.
fn bible_has_content(body: &str) -> bool {
    let mut lines = body.lines().skip_while(|line| line.trim().is_empty());
    let Some(first) = lines.next() else {
        return false;
    };
    let unindented = first.trim_start_matches(' ');
    if first.len() - unindented.len() > 3 {
        return true;
    }
    let first = unindented.trim_end();
    let raw = first.trim_start_matches('#');
    let opening = first.len() - raw.len();
    let header = (1..=6).contains(&opening) && (raw.is_empty() || raw.starts_with([' ', '\t']));
    !header || lines.any(|line| !line.trim().is_empty())
}

fn length(body: &str) -> usize {
    body.chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '\u{1c}'..='\u{1f}'))
        .count()
}
fn as_list(value: &Value) -> Vec<Value> {
    match value {
        Value::Null => vec![],
        Value::Array(values) => values.clone(),
        value => vec![value.clone()],
    }
}
fn display(value: &Value) -> String {
    match value {
        Value::String(value) => value.trim().into(),
        Value::Null => String::new(),
        value => serde_json::to_string(value).unwrap_or_default(),
    }
}

fn data(args: &Value) -> Result<Value> {
    let mut data = match &args["data"] {
        Value::Object(data) => Value::Object(data.clone()),
        Value::String(raw) if !raw.trim().is_empty() => {
            strict_json(raw).or_else(|_| bounded_yaml(raw))?
        }
        Value::Null => json!({}),
        _ => return Err("Writer data must be an object or a JSON/YAML string object.".into()),
    };
    let values = data
        .as_object_mut()
        .ok_or("Writer data must contain an object.")?;
    for (key, value) in args
        .as_object()
        .ok_or("Writer arguments must be an object.")?
    {
        if key != "data" {
            values.entry(key.clone()).or_insert(value.clone());
        }
    }
    Ok(data)
}

fn validate(state: &Value, id: &str) -> Result<()> {
    if state["schema"] != SCHEMA || state["novel_id"] != id || !state["chapters"].is_object() {
        return Err("Invalid Writer project state; original data was preserved.".into());
    }
    for key in [
        "target_chars",
        "chapter_target_chars",
        "planned_chapters",
        "total_chars",
        "completed_chapters",
    ] {
        number(state, key, 0)?;
    }
    if let Some(maximum) = chapter_maximum(state)?
        && (number(state, "chapter_target_chars", 0)? > maximum
            || number(state, "chapter_minimum_chars", 0)? > maximum)
    {
        return Err("Invalid Writer chapter length policy; original data was preserved.".into());
    }
    for (key, record) in state["chapters"].as_object().unwrap() {
        let chapter = key.parse::<u64>()?;
        if chapter == 0 || record["chapter"] != chapter {
            return Err("Writer chapter identity does not match its state key.".into());
        }
    }
    specialist::memory(state)?;
    Ok(())
}

fn summaries(root: &Path, args: &Value) -> Result<Vec<Value>> {
    let directory = output(root, args)?;
    let mut result = vec![];
    if !directory.is_dir() {
        return Ok(result);
    }
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let id = entry
            .file_name()
            .to_str()
            .ok_or("Writer project name must be UTF-8.")?
            .to_owned();
        let project = safe_path(&directory, &id)?;
        let path = state_path(&project)?;
        if path.is_file() {
            let state = read_json(&path)?;
            validate(&state, &id)?;
            result.push(public(root, &project, &state)?);
        }
    }
    result.sort_by(|a, b| text(a, "novel_id").cmp(text(b, "novel_id")));
    Ok(result)
}

pub(super) fn infer_binding(root: &Path) -> Result<Option<Value>> {
    let items = summaries(root, &json!({}))?;
    let unfinished = items
        .iter()
        .filter(|item| item["status"] != "complete")
        .collect::<Vec<_>>();
    let active = unfinished
        .iter()
        .filter(|item| !item["active_chapter"].is_null())
        .copied()
        .collect::<Vec<_>>();
    let selected = if active.len() == 1 {
        Some(active[0])
    } else if active.is_empty() && unfinished.len() == 1 {
        Some(unfinished[0])
    } else {
        None
    };
    selected
        .map(|item| {
            binding_value(
                root,
                Path::new(text(item, "project_dir")),
                text(item, "novel_id"),
            )
        })
        .transpose()
}

pub(super) fn binding_value(root: &Path, project: &Path, id: &str) -> Result<Value> {
    Ok(
        json!({"novel_id":id,"project_dir":project.strip_prefix(root)?.to_string_lossy().replace('\\',"/")}),
    )
}

fn load_project(root: &Path, args: &Value) -> Result<(PathBuf, Value)> {
    let id = if text(args, "novel_id").is_empty() {
        let items = summaries(root, args)?;
        let unfinished = items
            .iter()
            .filter(|item| item["status"] != "complete")
            .collect::<Vec<_>>();
        let active = unfinished
            .iter()
            .filter(|item| !item["active_chapter"].is_null())
            .copied()
            .collect::<Vec<_>>();
        if active.len() == 1 {
            text(active[0], "novel_id").to_owned()
        } else if active.is_empty() && unfinished.len() == 1 {
            text(unfinished[0], "novel_id").to_owned()
        } else {
            return Err(
                "novel_id is required unless there is a single unfinished Writer project.".into(),
            );
        }
    } else {
        novel_id(text(args, "novel_id"))?
    };
    let path = safe_path(&output(root, args)?, &id)?;
    let state = read_json(&state_path(&path)?)?;
    validate(&state, &id)?;
    Ok((path, state))
}

fn ordered(state: &Value) -> Vec<&Value> {
    let mut records = state["chapters"]
        .as_object()
        .unwrap()
        .values()
        .collect::<Vec<_>>();
    records.sort_by_key(|record| record["chapter"].as_u64().unwrap_or(0));
    records
}

fn chapter_source_sha256(project: &Path, chapter: u64) -> Result<Option<String>> {
    let path = artifact(project, "chapters", chapter, "md")?;
    if path.is_file() {
        Ok(Some(digest(&read_bytes(&path, 16 * 1024 * 1024)?)))
    } else {
        Ok(None)
    }
}

fn chapter_basis_sha256(project: &Path, records: &[&Value], before_chapter: u64) -> Result<String> {
    let mut sources = Vec::<(u64, Option<String>)>::new();
    for record in records {
        if let Some(chapter) = record["chapter"]
            .as_u64()
            .filter(|value| *value < before_chapter)
        {
            sources.push((chapter, chapter_source_sha256(project, chapter)?));
        }
    }
    Ok(digest(&serde_json::to_vec(&sources)?))
}

fn bible_source_hashes(project: &Path) -> Result<Value> {
    let mut sources = serde_json::Map::new();
    for (_, file, _) in DOCUMENTS {
        let path = safe_path(project, file)?;
        let source = if path.is_file() {
            json!(digest(&read_bytes(&path, 16 * 1024 * 1024)?))
        } else {
            Value::Null
        };
        sources.insert((*file).into(), source);
    }
    Ok(Value::Object(sources))
}

fn chapter_input_basis(project: &Path, records: &[&Value], before_chapter: u64) -> Result<Value> {
    let mut chapters = Vec::new();
    for record in records.iter().filter(|record| {
        record["chapter"]
            .as_u64()
            .is_some_and(|chapter| chapter < before_chapter)
    }) {
        let chapter = number(record, "chapter", 0)?;
        chapters.push(json!({
            "chapter":chapter,
            "record_sha256":record["sha256"],
            "source_sha256":chapter_source_sha256(project, chapter)?
        }));
    }
    Ok(json!({
        "schema":"reverie.writer.input-basis.v1",
        "bibles":bible_source_hashes(project)?,
        "prior_chapters":chapters
    }))
}

fn input_basis_status(saved: &Value, current: &Value) -> Value {
    if !saved.is_object() {
        return json!({"status":"untracked","changed_bibles":[],"changed_chapters":[]});
    }
    let saved_bibles = saved["bibles"].as_object();
    let current_bibles = current["bibles"].as_object();
    let mut changed_bibles = Vec::new();
    let mut missing_bibles = Vec::new();
    for (_, file, _) in DOCUMENTS {
        let old = saved_bibles.and_then(|sources| sources.get(*file));
        let new = current_bibles.and_then(|sources| sources.get(*file));
        if new.is_none_or(Value::is_null) {
            missing_bibles.push(*file);
        } else if old != new {
            changed_bibles.push(*file);
        }
    }

    let saved_chapters = saved["prior_chapters"].as_array();
    let current_chapters = current["prior_chapters"].as_array();
    let mut changed_chapters = Vec::new();
    let chapters_tracked = saved_chapters.is_some();
    if let (Some(saved_chapters), Some(current_chapters)) = (saved_chapters, current_chapters)
        && saved_chapters != current_chapters
    {
        let max_len = saved_chapters.len().max(current_chapters.len());
        for index in 0..max_len {
            if saved_chapters.get(index) != current_chapters.get(index)
                && let Some(chapter) = current_chapters
                    .get(index)
                    .and_then(|record| record["chapter"].as_u64())
                    .or_else(|| {
                        saved_chapters
                            .get(index)
                            .and_then(|record| record["chapter"].as_u64())
                    })
            {
                changed_chapters.push(chapter);
            }
        }
    }
    let missing_chapter_numbers = current_chapters
        .into_iter()
        .flatten()
        .filter(|record| record["source_sha256"].is_null())
        .filter_map(|record| record["chapter"].as_u64())
        .collect::<Vec<_>>();
    let missing_chapters = current_chapters.is_none() || !missing_chapter_numbers.is_empty();
    let changed = !changed_bibles.is_empty()
        || !changed_chapters.is_empty()
        || saved["schema"] != current["schema"];
    let status = if !missing_bibles.is_empty() || missing_chapters {
        "missing"
    } else if changed {
        "changed"
    } else if !chapters_tracked {
        "untracked"
    } else {
        "current"
    };
    json!({"status":status,"changed_bibles":changed_bibles,"changed_chapters":changed_chapters,
        "missing_bibles":missing_bibles,"missing_chapters":missing_chapter_numbers})
}

pub(super) fn story_memory_input_basis(
    project: &Path,
    state: &Value,
    chapter: u64,
) -> Result<Value> {
    let card_path = artifact(project, "control-cards", chapter, "json")?;
    if state["active_chapter"].as_u64() == Some(chapter) && card_path.is_file() {
        let card = read_json(&card_path)?;
        if card["input_basis"].is_object() {
            return Ok(json!({"status":"pending_commit","chapter":chapter,
                "input_basis":card["input_basis"]}));
        }
    }
    if let Some(record) = state["chapters"].get(chapter.to_string())
        && record["input_basis"].is_object()
    {
        return Ok(json!({"status":"current","chapter":chapter,
            "chapter_sha256":record["sha256"],"input_basis":record["input_basis"]}));
    }
    Ok(json!({"status":"untracked","chapter":chapter}))
}

pub(super) fn story_memory_source_status(
    project: &Path,
    state: &Value,
    basis: &Value,
) -> Result<Value> {
    match text(basis, "status") {
        "pending_commit" => {
            let chapter = number(basis, "chapter", 0)?;
            let current_basis = chapter_input_basis(project, &ordered(state), chapter)?;
            let input_status = input_basis_status(&basis["input_basis"], &current_basis);
            let status = match text(&input_status, "status") {
                "current" => "pending_commit",
                changed => changed,
            };
            Ok(
                json!({"status":status,"commit_status":"pending_commit","chapter":chapter,
                "changed_bibles":input_status["changed_bibles"],
                "changed_chapters":input_status["changed_chapters"],
                "missing_bibles":input_status["missing_bibles"],
                "missing_chapters":input_status["missing_chapters"]}),
            )
        }
        "current" => {
            let chapter = number(basis, "chapter", 0)?;
            let current_source = chapter_source_sha256(project, chapter)?;
            let saved_source = basis["chapter_sha256"].as_str();
            let current_basis = chapter_input_basis(project, &ordered(state), chapter)?;
            let input_status = input_basis_status(&basis["input_basis"], &current_basis);
            let source_status = match (saved_source, current_source.as_deref()) {
                (_, None) => "missing",
                (Some(saved), Some(current)) if saved == current => "current",
                (Some(_), Some(_)) => "changed",
                (None, Some(_)) => "untracked",
            };
            let status = if source_status != "current" {
                source_status
            } else {
                text(&input_status, "status")
            };
            Ok(json!({"status":status,"chapter":chapter,
                "changed_bibles":input_status["changed_bibles"],
                "changed_chapters":input_status["changed_chapters"],
                "missing_bibles":input_status["missing_bibles"],
                "chapter_source_status":source_status}))
        }
        _ => Ok(json!({"status":"untracked","changed_bibles":[],"changed_chapters":[]})),
    }
}

fn bind_pending_story_memory(
    state: &mut Value,
    chapter: u64,
    chapter_sha256: &str,
    input_basis: &Value,
) {
    if let Some(story) = state.get_mut("story_memory").and_then(Value::as_object_mut) {
        for kind in ["characters", "locations"] {
            if let Some(records) = story.get_mut(kind).and_then(Value::as_object_mut) {
                for record in records.values_mut() {
                    if record["source_basis"]["status"] == "pending_commit"
                        && record["source_basis"]["chapter"].as_u64() == Some(chapter)
                        && record["source_basis"]["input_basis"] == *input_basis
                    {
                        record["source_basis"] = json!({"status":"current","chapter":chapter,
                            "chapter_sha256":chapter_sha256,"input_basis":input_basis});
                    }
                }
            }
        }
        if let Some(events) = story.get_mut("plot_events").and_then(Value::as_array_mut) {
            for event in events {
                if event["source_basis"]["status"] == "pending_commit"
                    && event["source_basis"]["chapter"].as_u64() == Some(chapter)
                    && event["source_basis"]["input_basis"] == *input_basis
                {
                    event["source_basis"] = json!({"status":"current","chapter":chapter,
                        "chapter_sha256":chapter_sha256,"input_basis":input_basis});
                }
            }
        }
    }
}

fn public(root: &Path, project: &Path, state: &Value) -> Result<Value> {
    let total = number(state, "total_chars", 0)?;
    let target = number(state, "target_chars", 0)?;
    let reader = safe_path(root, &format!("novel/{}", text(state, "novel_id")))?;
    let mut output = json!({"novel_id":state["novel_id"],"title":state["title"],"status":state["status"],"configured":state["configured"],
        "project_dir":project,"reader_project_dir":reader,"reader_manuscript_path":reader.join("manuscript.txt"),
        "target_chars":target,"chapter_target_chars":state["chapter_target_chars"],"chapter_minimum_chars":state["chapter_minimum_chars"],
        "total_chars":total,"total_han_chars":state["total_han_chars"],"remaining_chars":target.saturating_sub(total),
        "planned_chapters":state["planned_chapters"],"completed_chapters":state["completed_chapters"],"active_chapter":state["active_chapter"],
        "next_chapter":next_chapter(ordered(state).last().and_then(|item|item["chapter"].as_u64()).unwrap_or(0))?,"open_threads":state["open_threads"],"active_wstyles":state["active_wstyles"],"updated_at":state["updated_at"],"native_commit_pending":commit_pending(project)?});
    if let Some(maximum) = chapter_maximum(state)? {
        output["chapter_maximum_chars"] = json!(maximum);
    }
    Ok(output)
}

fn save(project: &Path, state: &mut Value) -> Result<()> {
    state["updated_at"] = json!(crate::session::now());
    write_json(&state_path(project)?, state)
}

fn explicit_length(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["十万字","十万","100k"].iter().any(|token|lower.contains(token)) || Regex::new(r"\d+(?:\.\d+)?\s*(?:万|w|k)(?:\s*(?:字|字符|characters?))?|\d{4,6}\s*(?:字|字符|characters?)").unwrap().is_match(&lower)
}

fn bootstrap(root: &Path, args: &Value) -> Result<Value> {
    let id = novel_id(text(args, "novel_id"))?;
    let title = text(args, "title");
    let brief = text(args, "brief");
    if title.is_empty() || brief.is_empty() {
        return Err("Writer bootstrap requires title and brief.".into());
    }
    let project = safe_path(&output(root, args)?, &id)?;
    // Preserve the existing-project diagnostic without acquiring a lock or
    // creating directories for a rejected new project. Recheck under lock.
    if state_path(&project)?.exists() {
        return Err("Writer project already exists; use status or context to resume it.".into());
    }
    let (chapter, chapter_minimum, chapter_maximum) = new_chapter_policy(number(
        args,
        "chapter_target_chars",
        DEFAULT_CHAPTER_TARGET,
    )?)?;
    let _lock = lock(&safe_path(&project, "tracking/native.lock")?)?;
    if state_path(&project)?.exists() {
        return Err("Writer project already exists; use status or context to resume it.".into());
    }
    let mut target = number(args, "target_chars", 100000)?.max(1000);
    let combined = format!("{title}\n{brief}").to_lowercase();
    let long = [
        "小说",
        "连载",
        "长篇",
        "多章节",
        "chaptered",
        "serial",
        "novel",
    ]
    .iter()
    .any(|word| combined.contains(word));
    let short = [
        "短篇",
        "中篇",
        "单篇",
        "短文",
        "微小说",
        "one-shot",
        "oneshot",
        "novella",
    ]
    .iter()
    .any(|word| combined.contains(word));
    if long && !short && !explicit_length(&combined) {
        target = target.max(100000);
    }
    let mut state = json!({"schema":SCHEMA,"novel_id":id,"title":title,"brief":brief,"status":"planning","configured":false,
        "target_chars":target,"chapter_target_chars":chapter,"planned_chapters":target.div_ceil(chapter),"total_chars":0,"total_han_chars":0,
        "completed_chapters":0,"active_chapter":null,"open_threads":[],"resolved_threads":[],"chapters":{},"created_at":crate::session::now()});
    if let Some(minimum) = chapter_minimum {
        state["chapter_minimum_chars"] = json!(minimum);
    }
    state["chapter_maximum_chars"] = json!(chapter_maximum);
    write_bytes(&safe_path(&project,"00-project-brief.md")?,format!("# {title}\n\n## Original brief\n\n{brief}\n\n## Delivery contract\n\n- Minimum characters: {target}\n- Planned chapters: {}\n- Chapter target: {chapter}\n",target.div_ceil(chapter)).as_bytes())?;
    for (_, filename, heading) in DOCUMENTS {
        write_bytes(
            &safe_path(&project, filename)?,
            format!("# {heading}\n\n").as_bytes(),
        )?;
    }
    for (filename, heading) in [
        ("continuity", "Continuity"),
        ("timeline", "Timeline"),
        ("foreshadowing", "Foreshadowing"),
    ] {
        write_bytes(
            &safe_path(&project, &format!("tracking/{filename}.md"))?,
            format!("# {heading} Ledger\n\n").as_bytes(),
        )?;
    }
    save(&project, &mut state)?;
    object_result(public(root, &project, &state)?)
}

fn missing_documents(project: &Path) -> Result<Vec<String>> {
    let mut missing = vec![];
    for (key, file, _) in DOCUMENTS {
        let path = safe_path(project, file)?;
        if !path.is_file() || !bible_has_content(&read_text(&path)?) {
            missing.push((*key).into());
        }
    }
    Ok(missing)
}

fn configure(root: &Path, project: &Path, state: &mut Value, args: &Value) -> Result<Value> {
    let data = data(args)?;
    let mut updated = vec![];
    for (key, file, heading) in DOCUMENTS {
        let body = display(&data[*key]);
        if !body.is_empty() {
            write_bytes(
                &safe_path(project, file)?,
                format!("# {heading}\n\n{body}\n").as_bytes(),
            )?;
            updated.push(*key);
        }
    }
    let missing = missing_documents(project)?;
    if updated.is_empty() && !missing.is_empty() {
        return Err(format!(
            "configure requires project documents: {}",
            missing.join(", ")
        )
        .into());
    }
    state["configured"] = json!(missing.is_empty());
    state["status"] = json!(if missing.is_empty() {
        "writing"
    } else {
        "planning"
    });
    save(project, state)?;
    let mut output = public(root, project, state)?;
    output["saved_documents"] = json!(updated);
    output["missing_documents"] = json!(missing);
    object_result(output)
}

fn delivery_minimum(state: &Value) -> u64 {
    state["chapter_minimum_chars"]
        .as_u64()
        .filter(|value| *value > 0)
        .unwrap_or_else(|| {
            state["target_chars"]
                .as_u64()
                .unwrap_or(0)
                .saturating_sub(state["total_chars"].as_u64().unwrap_or(0))
                .div_ceil(
                    state["planned_chapters"]
                        .as_u64()
                        .unwrap_or(0)
                        .saturating_sub(state["completed_chapters"].as_u64().unwrap_or(0))
                        .max(1),
                )
        })
}

fn title_number_tail(value: &str, chinese: bool) -> Option<&str> {
    let value = value.trim_start();
    let digits = value
        .char_indices()
        .take_while(|(_, ch)| {
            ch.is_ascii_digit()
                || matches!(ch, '０'..='９')
                || (chinese && "一二三四五六七八九十百〇零".contains(*ch))
        })
        .map(|(index, ch)| index + ch.len_utf8())
        .last()?;
    Some(value[digits..].trim_start())
}

fn title_chinese_marker(value: &str) -> Option<(char, &str)> {
    let tail = title_number_tail(value.strip_prefix('第')?, true)?;
    let kind = tail.chars().next()?;
    if !"章节回卷集".contains(kind) {
        return None;
    }
    Some((kind, tail[kind.len_utf8()..].trim_start()))
}

fn title_english_marker(value: &str, abbreviated: bool) -> Option<&str> {
    for prefix in ["chapter", "chap.", "chap"] {
        if (!abbreviated && prefix != "chapter")
            || !value
                .get(..prefix.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
        {
            continue;
        }
        return title_number_tail(&value[prefix.len()..], false);
    }
    None
}

fn title_separator(value: &str, english: bool) -> Option<&str> {
    value
        .strip_prefix(':')
        .or_else(|| value.strip_prefix('：'))
        .or_else(|| english.then(|| value.strip_prefix('-')).flatten())
        .map(str::trim_start)
}

fn quoted_outline_title(value: &str, chapter_form: bool) -> Option<&str> {
    let open = value.chars().next()?;
    let close = match open {
        '《' => '》',
        '「' => '」',
        '"' => '"',
        '『' if !chapter_form => '』',
        '“' if !chapter_form => '”',
        _ => return None,
    };
    let tail = &value[open.len_utf8()..];
    let title = tail[..tail.find(close)?].trim();
    (!title.is_empty()).then_some(title)
}

// ATX closing hashes are markup only with a valid opening delimiter and
// whitespace before the closing run. Keep literal C#, escaped #, and hashtags.
fn title_heading_text(first: &str) -> &str {
    let raw = first.trim_start_matches('#');
    let opening = first.len() - raw.len();
    let text = raw.trim();
    if !(1..=6).contains(&opening) || !raw.starts_with([' ', '\t']) {
        return text;
    }
    let without_closing = text.trim_end_matches('#');
    if without_closing.len() != text.len()
        && (without_closing.is_empty() || without_closing.ends_with([' ', '\t']))
    {
        without_closing.trim_end()
    } else {
        text
    }
}

// Retain the old Writer fallback title conventions without using the whole outline as a title.
fn derive_chapter_title(outline: &str, chapter: u64) -> String {
    let outline = outline.trim();
    let first = outline
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    let markdown = first.starts_with('#');
    let first = title_heading_text(first);
    if first.is_empty() {
        return String::new();
    }
    // An actual Markdown heading was already supported by the native Writer.
    let source = if markdown { first } else { outline };
    for (index, _) in source.match_indices('第') {
        if let Some(('章', tail)) = title_chinese_marker(&source[index..])
            && let Some(title) = quoted_outline_title(tail, true)
        {
            return title.chars().take(100).collect();
        }
    }

    let normalized = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview = normalized.chars().take(160).collect::<String>();
    for (index, _) in preview.char_indices() {
        let tail = &preview[index..];
        if let Some(label) = tail
            .strip_prefix("标题")
            .or_else(|| tail.strip_prefix("章名"))
            && let Some(fragment) = title_separator(label.trim_start(), false)
        {
            let title = fragment
                .split(['。', '！', '？'])
                .next()
                .unwrap_or("")
                .chars()
                .take(40)
                .collect::<String>();
            if !title.trim().is_empty() {
                return title.trim().to_owned();
            }
        }
    }
    for (index, _) in preview.char_indices() {
        if let Some(tail) = title_english_marker(&preview[index..], true)
            && let Some(fragment) = title_separator(tail, true)
        {
            let title = fragment.chars().take(40).collect::<String>();
            if !title.trim().is_empty() {
                return title.trim().to_owned();
            }
        }
    }
    if let Some(title) = quoted_outline_title(&preview, false)
        && title.chars().count() <= 40
    {
        return title.to_owned();
    }

    let sentence = normalized
        .split(['。', '！', '？', '；'])
        .next()
        .unwrap_or("")
        .trim();
    let marker = title_chinese_marker(sentence)
        .map(|(_, tail)| tail)
        .or_else(|| title_english_marker(sentence, false));
    if markdown && marker.is_none() {
        return first.chars().take(100).collect();
    }
    let sentence = marker
        .map(|tail| title_separator(tail, true).unwrap_or(tail))
        .unwrap_or(sentence);
    let candidate = sentence
        .split([
            '，', ',', '、', ':', '：', '-', '(', ')', '（', '）', '[', ']', '【', '】',
        ])
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches([
            '《', '》', '「', '」', '『', '』', '“', '”', '"', '\'', '<', '>', '〈', '〉',
        ]);
    let len = candidate.chars().filter(|ch| !ch.is_whitespace()).count();
    if (2..=20).contains(&len) {
        candidate.to_owned()
    } else {
        format!("第{chapter}章")
    }
}

fn prepare(
    root: &Path,
    project: &Path,
    state: &mut Value,
    args: &Value,
    wstyle: &Value,
) -> Result<Value> {
    if state["configured"] != true || !missing_documents(project)?.is_empty() {
        return Err("Configure all five Writer bibles before preparing a chapter.".into());
    }
    if state["status"] == "complete"
        || (number(state, "total_chars", 0)? >= number(state, "target_chars", 0)?
            && number(state, "completed_chapters", 0)? >= number(state, "planned_chapters", 0)?)
    {
        return Err(
            "The Writer delivery target is met; run audit before opening more chapters.".into(),
        );
    }
    let chapter = number(
        args,
        "chapter",
        next_chapter(number(state, "completed_chapters", 0)?)?,
    )?;
    if chapter == 0 {
        return Err("Writer chapter must be positive.".into());
    }
    next_chapter(chapter)?;
    if let Some(active) = state["active_chapter"].as_u64()
        && active != chapter
        && !state["chapters"]
            .as_object()
            .unwrap()
            .contains_key(&active.to_string())
    {
        return Err(format!(
            "Chapter {active} is prepared but uncommitted; finish or reprepare it first."
        )
        .into());
    }
    let data = data(args)?;
    let outline = display(&data["outline"]);
    let title = if !text(args, "title").is_empty() {
        text(args, "title").to_owned()
    } else if !text(&data, "title").is_empty() {
        text(&data, "title").into()
    } else {
        derive_chapter_title(&outline, chapter)
    };
    if title.is_empty() || outline.is_empty() {
        return Err("Writer prepare_chapter requires title and data.outline.".into());
    }
    let target = number(
        &data,
        "target_chars",
        number(state, "chapter_target_chars", 10000)?,
    )?
    .max(number(state, "chapter_target_chars", 10000)?)
    .max(500);
    let minimum = number(state, "chapter_minimum_chars", scaled_chars(target, 70)?)?
        .max(delivery_minimum(state))
        .max(350);
    let maximum = chapter_maximum(state)?;
    if maximum.is_some_and(|limit| target > limit || minimum > limit) {
        return Err("Writer control-card target or minimum exceeds the chapter maximum; split or revise the plan.".into());
    }
    let recommendation = minimum
        .max(scaled_chars(minimum, 115)?)
        .max(if state.get("chapter_minimum_chars").is_some() {
            target
        } else {
            0
        })
        .min(maximum.unwrap_or(u64::MAX));
    let mut card = json!({"chapter":chapter,"title":title,"outline":outline,"target_chars":target,"minimum_chars_to_commit":minimum,
        "recommended_draft_chars":recommendation,"wstyle":wstyle,"prepared_at":crate::session::now()});
    if let Some(maximum) = maximum {
        card["maximum_chars_to_commit"] = json!(maximum);
    }
    for key in [
        "scene_beats",
        "continuity_requirements",
        "relationship_progression",
    ] {
        card[key] = json!(as_list(&data[key]));
    }
    for key in ["opening_hook", "ending_hook"] {
        card[key] = json!(display(&data[key]));
    }
    let intent = serde_json::Map::from_iter(
        [
            "narrative_function",
            "character_goal",
            "causal_change",
            "emotional_change",
            "reader_expectation",
        ]
        .iter()
        .filter(|key| !display(&data[**key]).is_empty())
        .map(|key| ((*key).into(), json!(display(&data[*key])))),
    );
    if !intent.is_empty() {
        card["quality_intent"] = json!(intent);
    }
    card["input_basis"] = chapter_input_basis(project, &ordered(state), chapter)?;
    quality::validate_control(&card)?;
    let pending = artifact(project, "drafts", chapter, "json")?;
    let previous = artifact(project, "control-cards", chapter, "json")?;
    if pending.is_file() {
        let draft = read_json(&pending)?;
        if previous.is_file() {
            let saved_card = read_json(&previous)?;
            let fingerprint = |value: &Value| {
                let mut value = value.clone();
                value.as_object_mut().unwrap().remove("prepared_at");
                value.as_object_mut().unwrap().remove("wstyle");
                value
            };
            if fingerprint(&saved_card) == fingerprint(&card) {
                if draft["requires_reprepare"] == true {
                    return Err("The exhausted chapter requires a materially revised outline/control card; identical reprepare cannot reset its repair limit.".into());
                }
                // Treat repeated preparation as a read of the current card, not
                // a reset of the preserved draft or its remaining repair budget.
                return object_result(context(root, project, state, chapter, Some(saved_card))?);
            }
        }
    }
    write_json(&artifact(project, "control-cards", chapter, "json")?, &card)?;
    archive_pending(project, chapter, true)?;
    state["active_chapter"] = json!(chapter);
    state["status"] = json!("writing");
    save(project, state)?;
    object_result(context(root, project, state, chapter, Some(card))?)
}

fn archive_pending(project: &Path, chapter: u64, remove: bool) -> Result<()> {
    let path = artifact(project, "drafts", chapter, "json")?;
    if path.is_file() {
        let bytes = read_bytes(&path, 16 * 1024 * 1024)?;
        write_bytes(
            &safe_path(
                project,
                &format!(
                    "drafts/revisions/chapter-{chapter:04}-{}.json",
                    digest(&bytes)
                ),
            )?,
            &bytes,
        )?;
        if remove {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn context(
    root: &Path,
    project: &Path,
    state: &Value,
    chapter: u64,
    card: Option<Value>,
) -> Result<Value> {
    let mut bibles = serde_json::Map::new();
    let mut bible_sources = serde_json::Map::new();
    for (_, file, _) in DOCUMENTS {
        let path = safe_path(project, file)?;
        if path.is_file() {
            let bytes = read_bytes(&path, 16 * 1024 * 1024)?;
            let body = normalize_text_bytes(&bytes)?;
            let complete = bible_has_content(&body);
            bibles.insert((*file).into(), json!(body));
            let mut receipt =
                json!({"complete":complete,"chars":body.chars().count(),"sha256":digest(&bytes)});
            if !complete {
                receipt["empty"] = json!(true);
                receipt["missing"] = json!(false);
            }
            bible_sources.insert((*file).into(), receipt);
        } else {
            bibles.insert((*file).into(), json!(""));
            bible_sources.insert(
                (*file).into(),
                json!({"complete":false,"missing":true,"chars":0,"sha256":null}),
            );
        }
    }
    let pending = artifact(project, "drafts", chapter, "json")?;
    let chapter_path = artifact(project, "chapters", chapter, "md")?;
    let current = if pending.is_file() {
        text(&read_json(&pending)?["data"], "content").to_owned()
    } else if chapter_path.is_file() {
        prose(&read_text(&chapter_path)?).to_owned()
    } else {
        String::new()
    };
    let pending = if pending.is_file() {
        let mut data = read_json(&pending)?;
        let body = text(&data["data"], "content");
        data["content_tail"] = json!(
            body.chars()
                .rev()
                .take(1600)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        );
        data.as_object_mut().unwrap().remove("data");
        Some(data)
    } else {
        None
    };
    let recent = ordered(state)
        .into_iter()
        .filter(|record| {
            record["chapter"]
                .as_u64()
                .is_some_and(|prior| prior < chapter)
        })
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .cloned()
        .collect::<Vec<_>>();
    let all_chapters = ordered(state);
    let current_input_basis = chapter_input_basis(project, &all_chapters, chapter)?;
    let current_input_basis_status = card
        .as_ref()
        .map(|card| input_basis_status(&card["input_basis"], &current_input_basis))
        .unwrap_or_else(|| json!({"status":"untracked","changed_bibles":[],"changed_chapters":[]}));
    let mut continuity_ledger = Vec::new();
    let mut continuity_gaps = Vec::new();
    let mut source_identities = Vec::<(u64, Option<String>)>::new();
    for record in all_chapters.iter().filter(|record| {
        record["chapter"]
            .as_u64()
            .is_some_and(|prior| prior < chapter)
    }) {
        let prior_chapter = record["chapter"].as_u64().unwrap_or(0);
        let source_sha256 = chapter_source_sha256(project, prior_chapter)?;
        let stored_sha256 = record["sha256"].as_str();
        let source_status = match (source_sha256.as_deref(), stored_sha256) {
            (None, _) => "missing",
            (Some(_), None) => "untracked",
            (Some(actual), Some(stored)) if actual == stored => "current",
            (Some(_), Some(_)) => "changed",
        };
        let expected_basis = digest(&serde_json::to_vec(&source_identities)?);
        let stored_basis = record["continuity_basis_sha256"].as_str();
        let basis_status = match stored_basis {
            Some(stored) if stored == expected_basis => "current",
            Some(_) => "stale",
            None => "untracked",
        };
        let chapter_input_basis = chapter_input_basis(project, &all_chapters, prior_chapter)?;
        let chapter_input_status = input_basis_status(&record["input_basis"], &chapter_input_basis);
        let summary_status = match (
            text(record, "summary_source"),
            text(record, "summary").is_empty(),
        ) {
            (_, true) => "missing",
            ("extractive_fallback", false) => "extractive_fallback",
            ("model", false) => "model",
            (_, false) => "legacy_unknown",
        };
        let captured = record["continuity_metadata_fields"].as_array();
        let missing_fields = captured.map(|fields| {
            CONTINUITY_FIELDS
                .iter()
                .filter(|field| {
                    !fields
                        .iter()
                        .any(|captured| captured.as_str() == Some(**field))
                })
                .copied()
                .collect::<Vec<_>>()
        });
        let metadata_status = match missing_fields.as_ref() {
            None => "untracked",
            Some(fields) if fields.is_empty() => "complete",
            Some(_) => "partial",
        };
        let entry = json!({
            "chapter":prior_chapter,
            "title":record["title"],
            "path":record["path"],
            "sha256":record["sha256"],
            "source_sha256":source_sha256,
            "source_status":source_status,
            "summary":record["summary"],
            "summary_source":record["summary_source"],
            "summary_status":summary_status,
            "key_events":record["key_events"],
            "character_updates":record["character_updates"],
            "relationship_updates":record["relationship_updates"],
            "timeline_updates":record["timeline_updates"],
            "opened_threads":record["opened_threads"],
            "advanced_threads":record["advanced_threads"],
            "resolved_threads":record["resolved_threads"],
            "foreshadowing_opened":record["foreshadowing_opened"],
            "foreshadowing_resolved":record["foreshadowing_resolved"],
            "continuity_basis_sha256":record["continuity_basis_sha256"],
            "expected_basis_sha256":expected_basis,
            "basis_status":basis_status,
            "input_basis":record["input_basis"],
            "input_basis_status":chapter_input_status,
            "continuity_metadata_fields":record["continuity_metadata_fields"],
            "metadata_status":metadata_status,
            "missing_metadata_fields":missing_fields
        });
        if source_status != "current" {
            continuity_gaps.push(
                json!({"chapter":prior_chapter,"kind":format!("chapter_source_{source_status}")}),
            );
        }
        if basis_status != "current" {
            continuity_gaps
                .push(json!({"chapter":prior_chapter,"kind":format!("{basis_status}_basis")}));
        }
        if text(&chapter_input_status, "status") != "current" {
            continuity_gaps.push(json!({"chapter":prior_chapter,
                "kind":format!("{}_input_basis", text(&chapter_input_status, "status")),
                "changed_bibles":chapter_input_status["changed_bibles"],
                "changed_chapters":chapter_input_status["changed_chapters"],
                "missing_bibles":chapter_input_status["missing_bibles"]}));
        }
        if summary_status != "model" {
            continuity_gaps
                .push(json!({"chapter":prior_chapter,"kind":format!("{summary_status}_summary")}));
        }
        if metadata_status != "complete" {
            continuity_gaps.push(json!({"chapter":prior_chapter,"kind":format!("{metadata_status}_continuity_metadata"),"missing_fields":missing_fields}));
        }
        continuity_ledger.push(entry);
        source_identities.push((prior_chapter, source_sha256));
    }
    let prepared = card
        .as_ref()
        .map(prepared_chapter_minimum)
        .transpose()?
        .flatten();
    let minimum = effective_chapter_delivery_minimum(delivery_minimum(state), prepared);
    let maximum = chapter_maximum(state)?;
    if maximum.is_some_and(|limit| minimum > limit) {
        return Err(
            "Writer delivery minimum exceeds the chapter maximum; split or revise the plan.".into(),
        );
    }
    let recommendation = context_draft_recommendation(
        minimum,
        card.as_ref()
            .and_then(|card| card["recommended_draft_chars"].as_u64()),
        state["chapter_minimum_chars"].as_u64(),
        state["chapter_target_chars"].as_u64(),
    )?;
    let recommendation = recommendation.min(maximum.unwrap_or(u64::MAX));
    let mut output = json!({"project":public(root,project,state)?,"chapter":chapter,"control_card":card,"pending_draft":pending,
        "minimum_chars_to_commit":minimum,"recommended_draft_chars":recommendation,"recent_chapters":recent,"continuity_ledger":continuity_ledger,"continuity_gaps":continuity_gaps,"chapter_input_basis":current_input_basis,"chapter_input_basis_status":current_input_basis_status,"open_threads":state["open_threads"],"bibles":bibles,"bible_sources":bible_sources,"story_memory":specialist::memory_context(project,state)?,"editorial_review":wstyle::latest_review(project,chapter,&current)?});
    if let Some(maximum) = maximum {
        output["maximum_chars_to_commit"] = json!(maximum);
    }
    Ok(output)
}

// Keep a handful of common English titles attached to name-like text on the
// same line. This is a bounded fallback, not general sentence segmentation.
fn editorial_title_period(before: &str, after: &str) -> bool {
    let word = before
        .rsplit(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .next();
    if !matches!(word, Some("Mr" | "Mrs" | "Ms" | "Dr" | "Prof")) {
        return false;
    }
    let adjacent = after.trim_start_matches([' ', '\t']);
    if adjacent.len() == after.len() {
        return false;
    }
    let mut name = adjacent.chars();
    name.next().is_some_and(char::is_uppercase) && name.next().is_some_and(char::is_lowercase)
}

fn chapter_summary(content: &str, supplied: &str) -> String {
    if !supplied.is_empty() {
        return supplied.into();
    }

    // Keep the extractive fallback a literal prefix: punctuation carries meaning.
    let mut complete = 0;
    let mut has_text = false;
    let mut end = content.len();
    let mut previous: Option<char> = None;
    for (count, (offset, ch)) in content.char_indices().enumerate() {
        // Decimal/version separators are literal content, not sentence ends.
        let numeric_dot = ch == '.'
            && previous.is_some_and(|value| value.is_ascii_digit())
            && content[offset + ch.len_utf8()..]
                .chars()
                .next()
                .is_some_and(|value| value.is_ascii_digit());
        let title_dot = ch == '.'
            && !numeric_dot
            && editorial_title_period(&content[..offset], &content[offset + ch.len_utf8()..]);
        let terminal =
            !numeric_dot && !title_dot && matches!(ch, '。' | '！' | '？' | '.' | '!' | '?');
        let closing = matches!(
            ch,
            '”' | '’' | '"' | '\'' | '」' | '』' | ')' | '）' | ']' | '】' | '〉' | '》'
        );
        if count == 320 || (complete >= 2 && !terminal && !closing) {
            end = offset;
            break;
        }
        if terminal && has_text {
            complete += 1;
            has_text = false;
        } else if !terminal && !closing && !ch.is_whitespace() {
            has_text = true;
        }
        previous = Some(ch);
    }
    content[..end].to_owned()
}

// A first line resembling a different chapter is still manuscript text. Only
// accept digit-by-digit numbering or an unambiguous written Chinese ordinal.
fn heading_chinese_number_matches(raw: &str, chapter: u64) -> bool {
    const DIGITS: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    let number = raw.replace('〇', "零");
    if number.is_empty() {
        return false;
    }
    if number.chars().all(|c| DIGITS.contains(&c)) {
        return number.chars().try_fold(0u64, |n, c| {
            n.checked_mul(10)?
                .checked_add(DIGITS.iter().position(|d| *d == c)? as u64)
        }) == Some(chapter);
    }
    // The recognized heading grammar has no 万/亿 unit. Do not guess the
    // meaning of a malformed or colloquial string such as 一百二.
    if !(10..=9999).contains(&chapter) {
        return false;
    }
    let mut expected = String::new();
    let mut gap = false;
    for (scale, unit) in [
        (1000, Some('千')),
        (100, Some('百')),
        (10, Some('十')),
        (1, None),
    ] {
        let digit = (chapter / scale % 10) as usize;
        if digit == 0 {
            gap = !expected.is_empty();
            continue;
        }
        if gap {
            expected.push('零');
            gap = false;
        }
        if !(scale == 10 && expected.is_empty() && digit == 1) {
            expected.push(DIGITS[digit]);
        }
        if let Some(unit) = unit {
            expected.push(unit);
        }
    }
    let number = number.replace("两千", "二千").replace("两百", "二百");
    number == expected
        || ((10..20).contains(&chapter) && number.strip_prefix('一') == Some(expected.as_str()))
}

fn normalize_heading(body: &str, title: &str, chapter: u64) -> String {
    let mut lines = body.lines();
    let first = lines.next().unwrap_or("");
    let legacy_heading = first.trim().trim_start_matches('#').trim();
    let heading = title_heading_text(first.trim());
    let chapter_heading=Regex::new(&format!(r"(?i)^(?:chapter\s*{chapter}|第\s*(?:{chapter}|(?P<han>[一二三四五六七八九十百千零〇两]+))\s*[章节回])[ :：.、\-–—]*(?:{})?$",regex::escape(title))).unwrap();
    let current_chapter_heading = |line: &str| {
        chapter_heading.captures(line).is_some_and(|matched| {
            matched
                .name("han")
                .is_none_or(|n| heading_chinese_number_matches(n.as_str(), chapter))
        })
    };
    if heading == title
        || legacy_heading == title
        || current_chapter_heading(heading)
        || current_chapter_heading(legacy_heading)
    {
        lines.collect::<Vec<_>>().join("\n").trim().into()
    } else {
        body.trim().into()
    }
}

fn prior_prose(project: &Path, state: &Value, exclude: u64) -> Result<String> {
    let mut result = String::new();
    for record in ordered(state) {
        if number(record, "chapter", 0)? != exclude {
            let path = safe_path(project, text(record, "path"))?;
            result.push_str(prose(&read_text(&path)?));
            result.push('\n');
        }
    }
    Ok(result)
}

pub(super) fn mechanical_report(
    project: &Path,
    state: &Value,
    chapter: u64,
    content: &str,
    control: &Value,
) -> Result<Value> {
    quality::report(
        content,
        number(
            control,
            "target_chars",
            number(state, "chapter_target_chars", 500)?,
        )?,
        // Historical review uses the prepared card's minimum, not the
        // current remaining total of the book.
        prepared_chapter_minimum(control)?.unwrap_or(0),
        number(state, "chapter_minimum_chars", 0)?,
        chapter_maximum(state)?,
        &prior_prose(project, state, chapter)?,
    )
}

fn merge_append(prior: &str, append: &str) -> String {
    let paragraphs = Regex::new(r"\n\s*\n+").unwrap();
    let old = paragraphs
        .split(prior.trim())
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let new = paragraphs
        .split(append.trim())
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    append_unseen_paragraphs(&old, &new)
}

// Equality for destructive overlap removal must preserve meaning. Compare
// paragraph text literally, normalizing only outer whitespace and line endings.
fn append_paragraph_key(value: &str) -> String {
    value.trim().replace("\r\n", "\n").replace('\r', "\n")
}

fn append_unseen_paragraphs(old: &[&str], new: &[&str]) -> String {
    let a = old
        .iter()
        .map(|part| append_paragraph_key(part))
        .collect::<Vec<_>>();
    let b = new
        .iter()
        .map(|part| append_paragraph_key(part))
        .collect::<Vec<_>>();
    // A complete exact replay of the saved draft is a single linear prefix
    // check, including long drafts beyond the bounded local overlap window.
    if !a.is_empty() && b.starts_with(&a) {
        return new[a.len()..].join("\n\n");
    }
    let mut skip = 0;
    for overlap in (1..=a.len().min(b.len()).min(24)).rev() {
        if a[a.len() - overlap..] == b[..overlap] {
            skip = overlap;
            break;
        }
    }
    // A paragraph elsewhere in the saved prose is not an overlap. Preserve
    // intentional repeated dialogue or motifs that occur after the boundary.
    new[skip..].join("\n\n")
}

fn refresh_totals(state: &mut Value) -> Result<()> {
    let records = ordered(state);
    let mut chars = 0u64;
    let mut han = 0u64;
    let mut opened = vec![];
    let mut resolved = vec![];
    for record in &records {
        chars = chars
            .checked_add(number(record, "chars", 0)?)
            .ok_or("Writer character total overflow.")?;
        han = han
            .checked_add(number(record, "han_chars", 0)?)
            .ok_or("Writer Han total overflow.")?;
        for item in as_list(&record["opened_threads"]) {
            let item = display(&item);
            if !opened.contains(&item) {
                opened.push(item);
            }
        }
        for item in as_list(&record["resolved_threads"]) {
            let item = display(&item);
            if !resolved.contains(&item) {
                resolved.push(item);
            }
        }
    }
    let count = records.len();
    opened.retain(|item| !resolved.contains(item));
    state["total_chars"] = json!(chars);
    state["total_han_chars"] = json!(han);
    state["completed_chapters"] = json!(count);
    state["open_threads"] = json!(opened);
    state["resolved_threads"] = json!(resolved);
    Ok(())
}

fn replace_ledger(path: &Path, chapter: u64, section: &str) -> Result<()> {
    let mut existing = if path.is_file() {
        read_text(path)?
    } else {
        format!("# {}\n\n", path.file_stem().unwrap().to_string_lossy())
    };
    let marker = format!("## Chapter {chapter}:");
    if let Some(start) = existing.find(&marker) {
        let end = existing[start + marker.len()..]
            .find("\n## Chapter ")
            .map(|offset| start + marker.len() + offset + 1)
            .unwrap_or(existing.len());
        existing.replace_range(start..end, "");
    }
    write_bytes(
        path,
        format!("{}\n\n{}\n", existing.trim_end(), section.trim_end()).as_bytes(),
    )
}

fn ledgers(project: &Path, record: &Value) -> Result<()> {
    let chapter = number(record, "chapter", 0)?;
    let heading = format!("## Chapter {chapter}: {}\n\n", text(record, "title"));
    let mut continuity = format!("{heading}{}\n", text(record, "summary"));
    for (label, key) in [
        ("Key events", "key_events"),
        ("Character changes", "character_updates"),
        ("Relationship changes", "relationship_updates"),
    ] {
        if !as_list(&record[key]).is_empty() {
            continuity.push_str(&format!("\n### {label}\n"));
            for item in as_list(&record[key]) {
                continuity.push_str(&format!("- {}\n", display(&item)));
            }
        }
    }
    replace_ledger(
        &safe_path(project, "tracking/continuity.md")?,
        chapter,
        &continuity,
    )?;
    let mut timeline = heading.clone();
    for item in as_list(&record["timeline_updates"]) {
        timeline.push_str(&format!("- {}\n", display(&item)));
    }
    replace_ledger(
        &safe_path(project, "tracking/timeline.md")?,
        chapter,
        &timeline,
    )?;
    let mut foreshadowing = heading;
    for (label, key) in [
        ("Opened", "foreshadowing_opened"),
        ("Resolved", "foreshadowing_resolved"),
    ] {
        for item in as_list(&record[key]) {
            foreshadowing.push_str(&format!("- {label}: {}\n", display(&item)));
        }
    }
    replace_ledger(
        &safe_path(project, "tracking/foreshadowing.md")?,
        chapter,
        &foreshadowing,
    )
}

fn reader_chapter(chapter: u64, title: &str, body: &str) -> String {
    format!("Chapter {chapter}: {title}\n\n{}\n", body.trim_end())
}
fn reader_manuscript(title: &str, chapters: &[String]) -> String {
    let mut parts = vec![title.trim().to_owned(), String::new()];
    parts.extend(chapters.iter().map(|part| part.trim_end().to_owned()));
    format!("{}\n", parts.join("\n\n").trim_end())
}

fn exports(root: &Path, project: &Path, state: &Value) -> Result<()> {
    let directory = safe_path(root, &format!("novel/{}", text(state, "novel_id")))?;
    let mut rendered = vec![];
    for record in ordered(state) {
        let chapter = number(record, "chapter", 0)?;
        let body = read_text(&safe_path(project, text(record, "path"))?)?;
        let text = reader_chapter(chapter, text(record, "title"), prose(&body));
        write_bytes(&artifact(&directory, "", chapter, "txt")?, text.as_bytes())?;
        rendered.push(text);
    }
    if !rendered.is_empty() {
        write_bytes(
            &safe_path(&directory, "manuscript.txt")?,
            reader_manuscript(text(state, "title"), &rendered).as_bytes(),
        )?;
    }
    Ok(())
}

fn commit(
    root: &Path,
    project: &Path,
    state: &mut Value,
    args: &Value,
    wstyle: &Value,
) -> Result<Value> {
    if state["status"] == "complete" {
        return Err("Writer project is complete; a new chapter requires an explicit new project or revision.".into());
    }
    let chapter = number(args, "chapter", number(state, "active_chapter", 0)?)?;
    if chapter == 0 {
        return Err("commit_chapter requires a prepared chapter.".into());
    }
    next_chapter(chapter)?;
    let card = read_json(&artifact(project, "control-cards", chapter, "json")?)?;
    let prepared_minimum = prepared_chapter_minimum(&card)?;
    let mut data = data(args)?;
    if data
        .get("append_content")
        .is_some_and(|append| !append.is_string() && !append.is_null())
    {
        return Err("data.append_content must be a string containing only the new prose, not a boolean flag; put the continuation in data.append_content. The preserved draft and repair count are unchanged.".into());
    }
    let pending_path = artifact(project, "drafts", chapter, "json")?;
    let pending = if pending_path.is_file() {
        Some(read_json(&pending_path)?)
    } else {
        None
    };
    if pending
        .as_ref()
        .is_some_and(|pending| pending["requires_reprepare"] == true)
    {
        return Err("Three Writer repair attempts were exhausted; materially reprepare the control card before committing again. The full rejected draft was preserved.".into());
    }
    let mut segments = vec![];
    if !text(&data, "append_content").is_empty() {
        let old = pending
            .as_ref()
            .ok_or("append_content requires a preserved rejected draft.")?;
        if old["recovery_mode"] != "append_only" {
            return Err("This draft requires a full revised chapter; append_content is only for a length-only rejection.".into());
        }
        let prior = text(&old["data"], "content");
        let append = merge_append(prior, text(&data, "append_content"));
        if append.is_empty() {
            return Err(
                "Append retry repeated the preserved tail; continue from the first unseen beat."
                    .into(),
            );
        }
        let mut merged = old["data"].clone();
        for (key, value) in data.as_object().unwrap() {
            if key != "append_content" && !value.is_null() {
                merged[key] = value.clone();
            }
        }
        merged["content"] = json!(format!("{prior}\n\n{append}"));
        data = merged;
        segments = old["wstyle_segments"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        segments.push(json!({"start":prior.chars().count()+2,"end":text(&data,"content").chars().count(),"wstyle":wstyle}));
    }
    let title = if !text(args, "title").is_empty() {
        text(args, "title")
    } else if !text(&data, "title").is_empty() {
        text(&data, "title")
    } else {
        text(&card, "title")
    }
    .to_owned();
    let content = normalize_heading(text(&data, "content"), &title, chapter);
    if content.is_empty() || title.is_empty() {
        return Err("Writer commit requires a complete title and data.content.".into());
    }
    if segments.is_empty() {
        segments.push(json!({"start":0,"end":content.chars().count(),"wstyle":wstyle}));
    }
    if card["input_basis"].is_object() {
        let current_basis = chapter_input_basis(project, &ordered(state), chapter)?;
        let status = input_basis_status(&card["input_basis"], &current_basis);
        if text(&status, "status") != "current" {
            data["content"] = json!(content);
            let retries = pending
                .as_ref()
                .and_then(|item| item["quality_retry_count"].as_u64())
                .unwrap_or(0);
            write_json(
                &pending_path,
                &json!({"chapter":chapter,"title":title,"data":data,"quality":null,
                    "max_quality_retry_attempts":3,"quality_retry_count":retries,
                    "blocking_issues":["Prepared chapter sources changed before commit."],
                    "recovery_mode":"stale_input","requires_reprepare":false,
                    "input_basis_status":status,"wstyle_segments":segments,
                    "saved_at":crate::session::now()}),
            )?;
            return Err(DeliveryFailure::preserved(chapter, "stale_input", format!(
                "Writer chapter {chapter} was prepared from changed sources ({}). The complete rejected prose is preserved with its repair count unchanged; inspect context and prepare again before committing.",
                status
            )).into());
        }
    }
    let quality = quality::report(
        &content,
        number(
            &card,
            "target_chars",
            number(state, "chapter_target_chars", 10000)?,
        )?,
        effective_chapter_delivery_minimum(delivery_minimum(state), prepared_minimum),
        number(state, "chapter_minimum_chars", 0)?,
        chapter_maximum(state)?,
        &prior_prose(project, state, chapter)?,
    )?;
    if quality["passed"] != true {
        let retries = pending
            .as_ref()
            .and_then(|item| item["quality_retry_count"].as_u64())
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Writer repair count exceeds the supported integer range.")?;
        let exhausted = retries >= 3;
        let minimum = number(&quality, "minimum_chars", 0)?;
        let current = number(&quality, "chars", 0)?;
        let shortage = minimum.saturating_sub(current);
        let maximum = chapter_maximum(state)?;
        let deliverable = maximum.is_none_or(|limit| minimum <= limit);
        let only_length = deliverable
            && shortage > 0
            && quality["blocking_issues"].as_array().unwrap().len() == 1;
        data["content"] = json!(content);
        archive_pending(project, chapter, false)?;
        let recommended = if only_length {
            recommended_append_chars(minimum, current, maximum)
        } else {
            0
        };
        write_json(
            &pending_path,
            &json!({"chapter":chapter,"title":title,"data":data,"quality":quality,"recommended_append_chars":recommended,
            "quality_retry_count":retries,"max_quality_retry_attempts":3,"blocking_issues":quality["blocking_issues"],"recovery_mode":if exhausted{"reprepare"}else if only_length{"append_only"}else{"full_rewrite"},"requires_reprepare":exhausted,"wstyle_segments":segments,"saved_at":crate::session::now()}),
        )?;
        return Err(DeliveryFailure::preserved(chapter, "quality_gate", format!("Writer chapter {chapter} failed deterministic gates ({retries}/3): {}. Full rejected prose is preserved. {}",quality["blocking_issues"],if exhausted{"Materially reprepare the control card before another commit.".to_owned()}else if only_length{format!("Continue from the first unseen beat using data.append_content, recommended at least {recommended} new non-whitespace characters; every gate runs again.")}else{"Revise the full data.content; append-only is unavailable for this failure.".into()})).into());
    }
    let path = artifact(project, "chapters", chapter, "md")?;
    let chapter_text = format!("# Chapter {chapter}: {title}\n\n{content}\n");
    let chapter_before_sha256 = if path.is_file() {
        let original = read_bytes(&path, 16 * 1024 * 1024)?;
        let before = digest(&original);
        if original != chapter_text.as_bytes() {
            let revision = safe_path(
                project,
                &format!("chapters/revisions/chapter-{chapter:04}-{before}.md"),
            )?;
            write_bytes(&revision, &original)?;
            if let Some(previous) = state["chapters"].get(chapter.to_string()) {
                write_json(&revision.with_extension("json"), previous)?;
            }
        }
        Some(before)
    } else {
        None
    };
    let supplied = text(&data, "summary");
    let summary = chapter_summary(&content, supplied);
    let mut record = json!({"chapter":chapter,"title":title,"path":format!("chapters/chapter-{chapter:04}.md"),"chars":quality["chars"],"han_chars":quality["han_chars"],"sha256":digest(chapter_text.as_bytes()),"continuity_basis_sha256":chapter_basis_sha256(project, &ordered(state), chapter)?,"input_basis":card["input_basis"],"summary":summary,"summary_source":if supplied.is_empty(){"extractive_fallback"}else{"model"},"quality":quality,"wstyle_segments":segments,"committed_at":crate::session::now()});
    for key in CONTINUITY_FIELDS.iter().copied() {
        record[key] = json!(as_list(&data[key]));
    }
    record["continuity_metadata_fields"] = json!(
        CONTINUITY_FIELDS
            .iter()
            .copied()
            .filter(|key| data.get(*key).is_some_and(|value| !value.is_null()))
            .collect::<Vec<_>>()
    );
    state["chapters"][chapter.to_string()] = record.clone();
    bind_pending_story_memory(
        state,
        chapter,
        text(&record, "sha256"),
        &card["input_basis"],
    );
    refresh_totals(state)?;
    state["active_chapter"] = Value::Null;
    state["updated_at"] = json!(crate::session::now());
    let mut after = serde_json::to_vec_pretty(state)?;
    after.push(b'\n');
    write_json(
        &safe_path(project, "tracking/native-commit.json")?,
        &json!({"schema":"reverie.writer.native-commit.v1","status":"prepared", "chapter":chapter,
        "chapter_text":chapter_text,"chapter_before_sha256":chapter_before_sha256,"next_state":state,
        "state_before_sha256":digest(&read_bytes(&state_path(project)?,16*1024*1024)?),"state_after_sha256":digest(&after)}),
    )?;
    resume_commit(root, project, true)?;
    object_result(json!({"chapter":record,"project":public(root,project,state)?}))
}

fn commit_pending(project: &Path) -> Result<bool> {
    let path = safe_path(project, "tracking/native-commit.json")?;
    Ok(path.is_file() && read_json(&path)?["status"] == "prepared")
}

fn resume_commit(root: &Path, project: &Path, emit_receipt: bool) -> Result<()> {
    let path = safe_path(project, "tracking/native-commit.json")?;
    if !path.is_file() {
        return Ok(());
    }
    let mut journal = read_json(&path)?;
    if journal["status"] != "prepared" {
        return Ok(());
    }
    if journal["schema"] != "reverie.writer.native-commit.v1" {
        return Err("Unknown Writer commit journal; source state was preserved.".into());
    }
    let mut after = serde_json::to_vec_pretty(&journal["next_state"])?;
    after.push(b'\n');
    if digest(&after) != text(&journal, "state_after_sha256") {
        return Err(
            "Writer commit journal failed content validation; source state was preserved.".into(),
        );
    }
    let existing = digest(&read_bytes(&state_path(project)?, 16 * 1024 * 1024)?);
    if existing != text(&journal, "state_before_sha256")
        && existing != text(&journal, "state_after_sha256")
    {
        return Err("Writer state changed outside the pending commit; inspect its preserved journal before recovery.".into());
    }
    let state = &journal["next_state"];
    validate(state, project.file_name().unwrap().to_str().unwrap_or(""))?;
    let chapter = number(&journal, "chapter", 0)?;
    let record = &state["chapters"][chapter.to_string()];
    let chapter_text = journal["chapter_text"]
        .as_str()
        .ok_or("Writer journal has no complete chapter text.")?;
    if digest(chapter_text.as_bytes()) != text(record, "sha256") {
        return Err(
            "Writer journal chapter identity is invalid; original data was preserved.".into(),
        );
    }
    if record["input_basis"].is_object() {
        let current_basis = chapter_input_basis(project, &ordered(state), chapter)?;
        let status = input_basis_status(&record["input_basis"], &current_basis);
        if text(&status, "status") != "current" {
            return Err(format!(
                "Writer journal sources changed before recovery ({}); the original journal and chapter data were preserved.",
                status
            )
            .into());
        }
    }
    for other in ordered(state) {
        if number(other, "chapter", 0)? != chapter {
            let bytes = read_bytes(&safe_path(project, text(other, "path"))?, 16 * 1024 * 1024)?;
            if digest(&bytes) != text(other, "sha256") {
                return Err("An earlier Writer chapter changed; inspect it before recovering the pending commit.".into());
            }
        }
    }
    // Export can fail after the chapter was written. Never replay over edits
    // made while the author was resolving that failure.
    let current = chapter_source_sha256(project, chapter)?;
    let already_written = current.as_deref() == Some(text(record, "sha256"));
    if !already_written {
        let before = match journal.get("chapter_before_sha256") {
            Some(Value::Null) => None,
            Some(Value::String(hash)) => Some(hash.clone()),
            Some(_) => return Err("Invalid Writer chapter baseline; journal preserved.".into()),
            // Older v1 journals lack this field. Only trust the last committed
            // chapter identity, not whatever happens to be on disk now.
            None => read_json(&state_path(project)?)?["chapters"][chapter.to_string()]["sha256"]
                .as_str()
                .map(str::to_owned),
        };
        if current != before || existing == text(&journal, "state_after_sha256") {
            return Err(format!(
                "Writer chapter changed before export recovery (chapter {chapter}); the edited text and pending journal were preserved. Resolve the conflict before retrying."
            ).into());
        }
    }
    archive_pending(project, chapter, false)?;
    if !already_written {
        write_bytes(
            &artifact(project, "chapters", chapter, "md")?,
            chapter_text.as_bytes(),
        )?;
    }
    ledgers(project, record)?;
    if let Err(error) = exports(root, project, state) {
        if emit_receipt {
            return Err(DeliveryFailure {
                message: error.to_string(),
                receipt: writer_receipt(
                    "commit_chapter",
                    Some(chapter),
                    "unknown",
                    "pending",
                    "incomplete",
                    Some("reader_export_failed"),
                ),
            }
            .into());
        }
        return Err(error);
    }
    write_json(&state_path(project)?, state)?;
    archive_pending(project, chapter, true)?;
    journal["status"] = json!("completed");
    write_json(&path, &journal)
}

fn audit(root: &Path, project: &Path, state: &Value) -> Result<Value> {
    let mut mismatches = vec![];
    let mut numbers = vec![];
    let mut total = 0u64;
    let mut total_han = 0u64;
    let mut rendered = vec![];
    let maximum = chapter_maximum(state)?;
    let reader = safe_path(root, &format!("novel/{}", text(state, "novel_id")))?;
    for record in ordered(state) {
        let chapter = number(record, "chapter", 0)?;
        let path = safe_path(project, text(record, "path"))?;
        if !path.is_file() {
            mismatches.push(format!("Chapter {chapter} file is missing."));
            continue;
        }
        let bytes = read_bytes(&path, 16 * 1024 * 1024)?;
        let body = std::str::from_utf8(&bytes)?;
        let chars = length(prose(body)) as u64;
        if let Some(maximum) = maximum.filter(|limit| chars > *limit) {
            mismatches.push(format!(
                "Chapter {chapter} has {chars} non-whitespace characters; maximum is {maximum}."
            ));
        }
        if digest(&bytes) != text(record, "sha256") {
            mismatches.push(format!("Chapter {chapter} bytes changed after commit."));
        }
        if chars != number(record, "chars", 0)? {
            mismatches.push(format!(
                "Chapter {chapter} character count differs from state."
            ));
        }
        let han = prose(body)
            .chars()
            .filter(|ch| matches!(ch,'\u{3400}'..='\u{4dbf}'|'\u{4e00}'..='\u{9fff}'))
            .count() as u64;
        if han != number(record, "han_chars", 0)? {
            mismatches.push(format!(
                "Chapter {chapter} Han character count differs from state."
            ));
        }
        // Reader exports normalize UTF-8 line endings. Keep checking the original
        // committed bytes and counts above; use the same text view for display.
        let reader_body = normalize_text_bytes(&bytes)?;
        let expected = reader_chapter(chapter, text(record, "title"), prose(&reader_body));
        let export = artifact(&reader, "", chapter, "txt")?;
        if !export.is_file() || read_bytes(&export, 16 * 1024 * 1024)? != expected.as_bytes() {
            mismatches.push(format!(
                "Reader export for chapter {chapter} differs from committed prose."
            ));
        }
        total = total
            .checked_add(chars)
            .ok_or("Writer disk total overflow.")?;
        total_han = total_han
            .checked_add(han)
            .ok_or("Writer disk Han total overflow.")?;
        numbers.push(chapter);
        rendered.push(expected);
    }
    if total != number(state, "total_chars", 0)? {
        mismatches.push("Writer total character count differs from disk.".into());
    }
    if total_han != number(state, "total_han_chars", 0)? {
        mismatches.push("Writer total Han character count differs from disk.".into());
    }
    if numbers.len() as u64 != number(state, "completed_chapters", 0)? {
        mismatches.push("Writer completed chapter count differs from disk.".into());
    }
    if let Some(last) = numbers.last()
        && (numbers.len() as u64 != *last
            || numbers.first() != Some(&1)
            || numbers
                .windows(2)
                .any(|pair| Some(pair[1]) != pair[0].checked_add(1)))
    {
        mismatches.push("Committed Writer chapter numbers are not consecutive from 1.".into());
    }
    let manuscript = safe_path(&reader, "manuscript.txt")?;
    if !rendered.is_empty()
        && (!manuscript.is_file()
            || read_bytes(&manuscript, 64 * 1024 * 1024)?
                != reader_manuscript(text(state, "title"), &rendered).as_bytes())
    {
        mismatches.push("Merged reader manuscript differs from committed prose.".into());
    }
    let mut blockers = mismatches.clone();
    let drafts = safe_path(project, "drafts")?;
    if drafts.is_dir() {
        for entry in fs::read_dir(&drafts)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or("Writer draft name is not UTF-8.")?;
            let path = safe_path(&drafts, name)?;
            if name.starts_with("chapter-") && name.ends_with(".json") && path.is_file() {
                blockers.push(format!(
                    "Preserved Writer draft remains uncommitted: {name}"
                ));
            }
        }
    }
    if state["configured"] != true || !missing_documents(project)?.is_empty() {
        blockers.push("All five project bibles must be configured.".into());
    }
    if commit_pending(project)? {
        blockers.push("A preserved native commit awaits recovery; the next authorized Writer write resumes it after validation.".into());
    }
    if total < number(state, "target_chars", 0)? {
        blockers.push(format!(
            "Verified total is {total}/{} non-whitespace characters.",
            number(state, "target_chars", 0)?
        ));
    }
    let overrun = state["active_chapter"].as_u64().filter(|chapter| {
        total >= state["target_chars"].as_u64().unwrap_or(0)
            && *chapter > numbers.last().copied().unwrap_or(0)
    });
    if !state["active_chapter"].is_null() && overrun.is_none() {
        blockers.push(format!(
            "Chapter {} is prepared but uncommitted.",
            state["active_chapter"]
        ));
    }
    Ok(
        json!({"novel_id":state["novel_id"],"title":state["title"],"status":state["status"],"project_dir":project,"reader_project_dir":reader,"reader_manuscript_path":manuscript,
        "target_chars":state["target_chars"],"disk_total_chars":total,"disk_total_han_chars":total_han,"disk_chapter_count":numbers.len(),"state_total_chars":state["total_chars"],"mismatches":mismatches,
        "blocking_issues":blockers,"ignored_overrun_control_card":overrun,"completion_ready":blockers.is_empty()}),
    )
}

// Only construct this error after the corresponding durable write or audit.
// The host preserves the original diagnostic separately from the public receipt.
#[derive(Debug)]
pub(crate) struct DeliveryFailure {
    message: String,
    receipt: Value,
}

impl std::fmt::Display for DeliveryFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DeliveryFailure {}

impl DeliveryFailure {
    fn preserved(chapter: u64, reason: &str, message: String) -> Self {
        Self {
            message,
            receipt: writer_receipt(
                "commit_chapter",
                Some(chapter),
                "preserved",
                "pending",
                "incomplete",
                Some(reason),
            ),
        }
    }

    pub(crate) fn tool_result(self) -> reverie_platform::ToolResult {
        let mut result = reverie_platform::ToolResult::fail(self.message);
        result.data = json!({"writer_receipt": self.receipt});
        result
    }
}

fn writer_receipt(
    action: &str,
    chapter: Option<u64>,
    draft: &str,
    chapter_commit: &str,
    delivery: &str,
    reason: Option<&str>,
) -> Value {
    let mut receipt = json!({"version":1,"action":action,"draft":draft,"chapter_commit":chapter_commit,"delivery":delivery});
    if let Some(chapter) = chapter.filter(|chapter| *chapter > 0) {
        receipt["chapter"] = json!(chapter);
    }
    if let Some(reason) = reason {
        receipt["reason"] = json!(reason);
    }
    receipt
}

fn attach_delivery_receipt(mut result: Value, action: &str, chapter: Option<u64>) -> Result<Value> {
    if result["success"] != true || !result["data"].is_object() {
        return Err("Writer delivery receipt requires a successful object result.".into());
    }
    let receipt = writer_receipt(
        action,
        chapter,
        "unknown",
        if action == "commit_chapter" {
            "committed"
        } else {
            "unknown"
        },
        if action == "complete" {
            "complete"
        } else {
            "unknown"
        },
        None,
    );
    result["data"]
        .as_object_mut()
        .ok_or("Writer delivery result must be an object.")?
        .insert("writer_receipt".into(), receipt);
    Ok(result)
}

pub(super) fn execute(args: &Value, root: &Path, wstyle: &Value) -> Result<Value> {
    let action = text(args, "action");
    if action == "bootstrap" {
        return bootstrap(root, args);
    }
    if action == "list_projects" {
        return object_result(json!({"projects":summaries(root,args)?}));
    }
    if action == "status" && text(args, "novel_id").is_empty() && infer_binding(root)?.is_none() {
        return object_result(json!({"projects":summaries(root,args)?}));
    }
    let (project, _) = load_project(root, args)?;
    let _lock = lock(&safe_path(&project, "tracking/native.lock")?)?;
    if ["configure", "prepare_chapter", "commit_chapter", "complete"].contains(&action) {
        resume_commit(root, &project, false)?;
    }
    let mut state = read_json(&state_path(&project)?)?;
    validate(
        &state,
        project
            .file_name()
            .unwrap()
            .to_str()
            .ok_or("Writer project filename is not UTF-8.")?,
    )?;
    match action {
        "configure" => configure(root, &project, &mut state, args),
        "prepare_chapter" => prepare(root, &project, &mut state, args, wstyle),
        "commit_chapter" => {
            let result = commit(root, &project, &mut state, args, wstyle)?;
            let chapter = number(&result["data"]["chapter"], "chapter", 0)?;
            attach_delivery_receipt(result, "commit_chapter", Some(chapter))
        }
        "context" => {
            let chapter = number(
                args,
                "chapter",
                number(
                    &state,
                    "active_chapter",
                    next_chapter(number(&state, "completed_chapters", 0)?)?,
                )?,
            )?;
            let path = artifact(&project, "control-cards", chapter, "json")?;
            let card = if path.is_file() {
                Some(read_json(&path)?)
            } else {
                None
            };
            object_result(context(root, &project, &state, chapter, card)?)
        }
        "status" => object_result(public(root, &project, &state)?),
        "audit" => object_result(audit(root, &project, &state)?),
        "complete" => {
            let mut result = audit(root, &project, &state)?;
            if result["completion_ready"] != true {
                return Err(DeliveryFailure {
                    message: format!(
                        "Writer completion gates remain: {}",
                        result["blocking_issues"]
                    ),
                    receipt: writer_receipt(
                        "complete",
                        None,
                        "unknown",
                        "unknown",
                        "incomplete",
                        Some("completion_blocked"),
                    ),
                }
                .into());
            }
            if state["status"] != "complete" {
                state["status"] = json!("complete");
                state["active_chapter"] = Value::Null;
                state["completed_at"] = json!(crate::session::now());
                save(&project, &mut state)?;
            }
            result["status"] = json!("complete");
            attach_delivery_receipt(object_result(result)?, "complete", None)
        }
        _ => Err("Unknown serial_novel action.".into()),
    }
}

pub(super) fn guidance(root: &Path) -> Result<String> {
    Ok(format!(
        "## Writer persistent long-form fiction\nUse serial_novel for the entire native fiction project. Preserve the original brief, five bibles, control cards, complete prose, failed drafts, continuity and readable exports. Inspect status/context before resuming. Configure all five bibles before preparing a chapter and confirm bible_sources marks all five complete; a missing bible is a gap, not an empty source. Each prepared chapter is bound to exact bible and prior-chapter source hashes; if any source changes, read the changed-source gaps, prepare again, and preserve the rejected prose without spending a quality-repair attempt. Read continuity_ledger and continuity_gaps before drafting or revising: stale, untracked, changed-source, fallback and missing entries are unknown, not facts; never invent missing events. Treat novel_context_manager memory with changed or untracked source_basis_status as unverified; retain its original entry and explicitly review it before relying on it. Supply accurate key_events, character_updates, relationship_updates, timeline_updates, thread and foreshadowing metadata, using empty arrays only when explicitly known to be empty. Draft actual complete chapters; avoid filler, placeholders, repeated passages and fabricated quality claims. Honor the saved chapter minimum, recommended target, maximum (if present), and total delivery contract. New default chapters aim for 6000 non-whitespace characters, with a 3000 minimum and 20000 maximum; pre-existing project policies and explicit short-chapter targets remain authoritative. A below-minimum-only rejection preserves the draft for append_content; overlong chapters and other failures require revised full prose. After three failed repairs materially reprepare the chapter. Use audit/complete against actual disk bytes and reader exports before claiming delivery. General file editors and shell execution are unavailable in Writer; arbitrary file writing belongs to Reverie mode. Deterministic gates measure text checks, not literary quality. Current projects: {}",
        serde_json::to_string(&summaries(root, &json!({}))?)?
    ))
}

pub(super) fn definition() -> Value {
    let mut definition = json!({"type":"function","function":{"name":"serial_novel","description":"Persist a complete native Writer project, five bibles, chapter control cards, full prose, rejected drafts, continuity, reader exports and completion audits.","parameters":{"type":"object","properties":{
        "action":{"type":"string","enum":["bootstrap","configure","prepare_chapter","commit_chapter","context","status","audit","complete","list_projects"]},"novel_id":{"type":"string"},"title":{"type":"string"},"brief":{"type":"string"},"target_chars":{"type":"integer","minimum":1000,"default":100000},"chapter_target_chars":{"type":"integer","minimum":500,"default":6000},"chapter":{"type":"integer","minimum":1},"output_dir":{"type":"string","default":"novels"},"data":{"type":"object","properties":{"content":{"type":"string"},"append_content":{"type":"string"},"summary":{"type":"string"},"outline":{"type":"string"},"target_chars":{"type":"integer"},"world_bible":{"type":"string"},"cast_bible":{"type":"string"},"story_architecture":{"type":"string"},"style_guide":{"type":"string"},"roadmap":{"type":"string"},"scene_beats":{"type":"array","items":{"type":"string"}},"continuity_requirements":{"type":"array","items":{"type":"string"}},"relationship_progression":{"type":"array","items":{"type":"string"}},"opening_hook":{"type":"string"},"ending_hook":{"type":"string"}}}},"required":["action"]}}});
    let properties = definition["function"]["parameters"]["properties"]["data"]["properties"]
        .as_object_mut()
        .unwrap();
    for key in [
        "key_events",
        "character_updates",
        "relationship_updates",
        "timeline_updates",
        "opened_threads",
        "advanced_threads",
        "resolved_threads",
        "foreshadowing_opened",
        "foreshadowing_resolved",
    ] {
        properties.insert(key.into(), json!({"type":"array","items":{},"description":"Explicit chapter continuity facts or thread changes retained with the complete original prose."}));
    }
    for key in [
        "narrative_function",
        "character_goal",
        "causal_change",
        "emotional_change",
        "reader_expectation",
    ] {
        properties.insert(key.into(), json!({"type":"string","description":"Concrete chapter intent recorded in the control card before drafting."}));
    }
    definition
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure_receipt(error: Box<dyn std::error::Error + Send + Sync>) -> Value {
        let message = error.to_string();
        let result = error.downcast::<DeliveryFailure>().unwrap().tool_result();
        assert!(!result.success);
        assert_eq!(result.status, "error");
        assert_eq!(result.error.as_deref(), Some(message.as_str()));
        assert!(result.output.is_empty());
        assert_eq!(result.data.as_object().unwrap().len(), 1);
        result.data["writer_receipt"].clone()
    }

    #[test]
    fn chapter_receipt_does_not_claim_manuscript_delivery_and_preserves_legacy_fields() {
        let original = json!({"chapter":{"chapter":7},"title":"测试"});
        let result = attach_delivery_receipt(
            json!({
                "success":true,
                "output":serde_json::to_string_pretty(&original).unwrap(),
                "data":original.clone()
            }),
            "commit_chapter",
            Some(7),
        )
        .unwrap();
        assert_eq!(result["success"], true);
        assert_eq!(
            result["output"],
            serde_json::to_string_pretty(&original).unwrap()
        );
        assert_eq!(result["data"]["title"], original["title"]);
        assert_eq!(
            result["data"]["writer_receipt"],
            json!({
                "version":1,"action":"commit_chapter","chapter":7,
                "draft":"unknown","chapter_commit":"committed","delivery":"unknown"
            })
        );
        assert!(
            serde_json::to_string(&result["data"]["writer_receipt"])
                .unwrap()
                .len()
                < 256
        );
    }

    #[test]
    fn complete_receipt_is_added_only_to_successful_legacy_result_data() {
        let original = json!({"status":"complete","completion_ready":true,"mismatches":[],"blocking_issues":[]});
        let output = serde_json::to_string_pretty(&original).unwrap();
        let result = attach_delivery_receipt(
            json!({"success":true,"output":output,"data":original.clone()}),
            "complete",
            None,
        )
        .unwrap();
        assert_eq!(
            result["output"],
            serde_json::to_string_pretty(&original).unwrap()
        );
        assert_eq!(result["data"]["status"], "complete");
        assert_eq!(
            result["data"]["writer_receipt"],
            json!({
                "version":1,"action":"complete","draft":"unknown","chapter_commit":"unknown","delivery":"complete"
            })
        );
        assert!(
            attach_delivery_receipt(
                json!({"success":false,"output":"failure","data":original}),
                "complete",
                None
            )
            .is_err()
        );
    }

    #[test]
    fn extractive_summary_preserves_chinese_dialogue_punctuation() {
        let input = "她问：“走吗？”她点头！随后收起书。";
        assert_eq!(chapter_summary(input, ""), "她问：“走吗？”她点头！");
    }

    #[test]
    fn extractive_summary_preserves_english_and_sentence_spacing() {
        assert_eq!(chapter_summary("Wait! Really?\nNext.", ""), "Wait! Really?");
        assert_eq!(
            chapter_summary("Come in.\nSit down. Next.", ""),
            "Come in.\nSit down."
        );
    }

    #[test]
    fn extractive_summary_does_not_count_repeated_punctuation_as_empty_sentence() {
        assert_eq!(
            chapter_summary("走？！她回答：“好。”后来。", ""),
            "走？！她回答：“好。”"
        );
        assert_eq!(
            chapter_summary("……？真的？她笑了。后来。", ""),
            "……？真的？"
        );
    }

    #[test]
    fn extractive_summary_preserves_single_or_unpunctuated_text() {
        assert_eq!(chapter_summary("只写一行。", ""), "只写一行。");
        assert_eq!(
            chapter_summary("没有句号\n仍然完整", ""),
            "没有句号\n仍然完整"
        );
        assert_eq!(chapter_summary("", ""), "");
    }

    #[test]
    fn extractive_summary_limits_unicode_scalars_without_inventing_content() {
        let input = format!("{}🌙。尾声。", "星".repeat(319));
        let expected = format!("{}🌙", "星".repeat(319));
        assert_eq!(chapter_summary(&input, ""), expected);
        assert_eq!(chapter_summary(&input, "").chars().count(), 320);
    }

    #[test]
    fn supplied_summary_remains_exact() {
        assert_eq!(
            chapter_summary("不使用正文。", "  用户摘要？！\n"),
            "  用户摘要？！\n"
        );
        let supplied = "A".repeat(321);
        assert_eq!(chapter_summary("Original.", &supplied), supplied);
    }

    #[test]
    fn extractive_summary_keeps_decimal_measurements_in_chinese() {
        let intro = "水位3.14米，气温2.75度。她关上阀门！";
        let input = format!("{intro}其他人开始记录。");
        assert_eq!(chapter_summary(&input, ""), intro);
    }

    #[test]
    fn extractive_summary_keeps_decimal_and_version_tokens() {
        let intro = "The gauge read 3.14 and version 1.2.3 was installed. She checked the valve.";
        let input = format!("{intro} The next team entered.");
        assert_eq!(chapter_summary(&input, ""), intro);
    }

    #[test]
    fn extractive_summary_keeps_real_sentence_dots_after_digits() {
        assert_eq!(
            chapter_summary("She waited until 3. She left at 4. Later.", ""),
            "She waited until 3. She left at 4."
        );
    }

    #[test]
    fn extractive_summary_preserves_the_next_sentence_after_a_common_title() {
        let expected = "Dr. Hale held the door. Mira crossed the threshold.";
        let input = format!("{expected} The lantern fell.");
        let summary = chapter_summary(&input, "");
        assert_eq!(summary, expected);
        assert!(input.starts_with(&summary));
    }

    #[test]
    fn extractive_summary_keeps_tab_and_diacritics_after_titles() {
        let expected = "We met Prof.\t\u{c9}lodie by the harbor. Mrs. Wu waved.";
        let input = format!("{expected} The boat left.");
        assert_eq!(chapter_summary(&input, ""), expected);
    }

    #[test]
    fn extractive_summary_keeps_real_periods_before_capitalized_words_and_after_line_end() {
        for expected in [
            "Mira halted. \u{c9}lodie turned.",
            "The notice ended with Dr.\nMira waited.",
            "The mark was XDr. Hale checked it.",
            "She was the first woman doctor. Hale waited.",
        ] {
            let input = format!("{expected} The boats turned.");
            assert_eq!(chapter_summary(&input, ""), expected);
        }
    }

    #[test]
    fn extractive_summary_keeps_the_same_literal_320_scalar_bound_with_titles() {
        let synthetic = format!("Dr. Hale {}. Another line.", "\u{7aef}".repeat(340));
        let summary = chapter_summary(&synthetic, "");
        assert_eq!(summary.chars().count(), 320);
        assert!(synthetic.starts_with(&summary));
    }

    #[test]
    fn reader_audit_accepts_windows_line_endings_without_weakening_byte_integrity() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        let body = (0..100)
            .map(|n| format!("{n} 她检查了不同的路标，记下潮汐时刻。\r\n"))
            .collect::<String>();
        let original = format!("# Chapter 1: Fixture\n\n{body}\n");
        let path = artifact(&project, "chapters", 1, "md").unwrap();
        write_bytes(&path, original.as_bytes()).unwrap();
        let chars = length(prose(&original));
        let han_chars = prose(&original)
            .chars()
            .filter(|ch| matches!(ch,'\u{3400}'..='\u{4dbf}'|'\u{4e00}'..='\u{9fff}'))
            .count();
        state["chapters"]["1"] = json!({
            "chapter":1,"title":"Fixture","path":"chapters/chapter-0001.md",
            "chars":chars,"han_chars":han_chars,"sha256":digest(original.as_bytes())
        });
        state["completed_chapters"] = json!(1);
        state["total_chars"] = json!(chars);
        state["total_han_chars"] = json!(han_chars);
        exports(p, &project, &state).unwrap();
        let exported_chapter = fs::read(p.join("novel/novel/chapter-0001.txt")).unwrap();
        assert!(!exported_chapter.contains(&b'\r'));
        let result = audit(p, &project, &state).unwrap();
        assert_eq!(result["mismatches"], json!([]));
        assert_eq!(result["completion_ready"], true);
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());

        // Equal reader text is not a substitute for the recorded committed byte hash.
        write_bytes(&path, original.replace("\r\n", "\n").as_bytes()).unwrap();
        let result = audit(p, &project, &state).unwrap();
        assert_eq!(
            result["mismatches"],
            json!(["Chapter 1 bytes changed after commit."])
        );
        assert_eq!(result["completion_ready"], false);
        assert_eq!(
            fs::read(p.join("novel/novel/chapter-0001.txt")).unwrap(),
            exported_chapter
        );
    }

    #[test]
    fn archived_python_quoted_chapter_title() {
        assert_eq!(
            derive_chapter_title("第一章《雨灯》。Two women repair a lamp together.", 1),
            "雨灯"
        );
    }

    #[test]
    fn archived_python_short_outline_title() {
        assert_eq!(
            derive_chapter_title(
                "清明后第三日，梅雨刚停。两人一起修补茶盏，试探彼此的边界。",
                1
            ),
            "清明后第三日"
        );
    }

    #[test]
    fn explicit_title_labels_and_chapter_prefixes() {
        assert_eq!(
            derive_chapter_title("提纲。标题：雾灯。后续场景", 2),
            "雾灯"
        );
        assert_eq!(
            derive_chapter_title("章名: 潮汐之后。人物离开。", 2),
            "潮汐之后"
        );
        assert_eq!(
            derive_chapter_title("第三章：潮汐边界，随后行动。", 3),
            "潮汐边界"
        );
    }

    #[test]
    fn english_chapter_title_rules() {
        assert_eq!(
            derive_chapter_title("Chapter 3: The Lantern", 3),
            "The Lantern"
        );
        assert_eq!(derive_chapter_title("CHAP. 4 - At Dusk", 4), "At Dusk");
    }

    #[test]
    fn poetry_and_quoted_titles() {
        assert_eq!(
            derive_chapter_title("《海上明月共潮生》 叙事", 1),
            "海上明月共潮生"
        );
        assert_eq!(
            derive_chapter_title("海上明月共潮生，远航人上路。", 1),
            "海上明月共潮生"
        );
    }

    #[test]
    fn unstructured_long_outline_has_stable_numbered_title() {
        assert_eq!(
            derive_chapter_title(
                "这是一段非常冗长而且只描述之后全部行动细节不能直接作为章标题的创作大纲",
                7
            ),
            "第7章"
        );
    }

    #[test]
    fn existing_markdown_title_and_empty_gate() {
        assert_eq!(derive_chapter_title("## 雨灯\n随后场景", 1), "雨灯");
        assert_eq!(derive_chapter_title("## A\n随后场景", 1), "A");
        assert_eq!(derive_chapter_title("###", 1), "");
        assert_eq!(derive_chapter_title("", 1), "");
    }

    #[test]
    fn markdown_closing_hashes_are_not_part_of_persistent_chapter_title() {
        assert_eq!(derive_chapter_title("## 夜航 ##\n继续剧情", 1), "夜航");
        assert_eq!(
            derive_chapter_title("## Chapter 7: Tide ###\nDetails", 7),
            "Tide"
        );
        assert_eq!(derive_chapter_title("##\t灯火\t###", 1), "灯火");
        assert_eq!(derive_chapter_title("## ###", 1), "");
    }

    #[test]
    fn markdown_title_closing_rule_preserves_literal_hashes() {
        assert_eq!(derive_chapter_title("## C# ##", 1), "C#");
        assert_eq!(derive_chapter_title("## C#", 1), "C#");
        assert_eq!(derive_chapter_title("## 路标\\#", 1), "路标\\#");
        assert_eq!(derive_chapter_title("## 内部 # 标签", 1), "内部 # 标签");
        assert_eq!(derive_chapter_title("#话题 ##", 1), "话题 ##");
        assert_eq!(derive_chapter_title("####### 文本 ##", 1), "文本 ##");
    }

    // Full native test (requires the existing regex dependency): new inferred
    // heading text and old explicit literal titles both retain the removal rule.
    #[test]
    fn normalize_heading_accepts_closing_markup_and_preserves_legacy_literal_title() {
        assert_eq!(
            normalize_heading("## 夜航 ##\n\n真实正文", "夜航", 1),
            "真实正文"
        );
        assert_eq!(
            normalize_heading("## 夜航 ##\n\n真实正文", "夜航 ##", 1),
            "真实正文"
        );
        assert_eq!(
            normalize_heading("## Chapter 7: Tide ###\nDetails", "Tide", 7),
            "Details"
        );
        assert_eq!(
            normalize_heading("## Route\\#\nBody", "Route\\#", 1),
            "Body"
        );
        assert_eq!(
            normalize_heading("## Other ##\nBody", "Tide", 1),
            "## Other ##\nBody"
        );
    }

    #[test]
    fn inferred_title_never_expands_previous_100_scalar_bound() {
        let outline = format!("第一章《{}》", "星".repeat(110));
        let result = derive_chapter_title(&outline, 1);
        assert_eq!(result.chars().count(), 100);
        assert!(result.chars().all(|ch| ch == '星'));
    }

    #[test]
    fn append_recommendation_never_exceeds_remaining_chapter_capacity() {
        assert_eq!(recommended_append_chars(20000, 19999, Some(20000)), 1);
        assert_eq!(recommended_append_chars(19000, 18000, Some(20000)), 2000);
        assert_eq!(recommended_append_chars(20001, 19999, Some(20000)), 0);
    }

    #[test]
    fn append_recommendation_keeps_normal_default_and_legacy_buffer() {
        assert_eq!(recommended_append_chars(3000, 2999, Some(20000)), 301);
        assert_eq!(recommended_append_chars(1000, 999, None), 121);
        assert_eq!(recommended_append_chars(3000, 0, None), 3300);
        assert_eq!(recommended_append_chars(u64::MAX, 0, None), u64::MAX);
        assert_eq!(recommended_append_chars(3000, 3000, Some(20000)), 0);
        assert_eq!(recommended_append_chars(3000, 20001, Some(20000)), 0);
    }

    #[test]
    fn prepared_chapter_minimum_is_optional_but_malformed_values_fail_closed() {
        assert_eq!(prepared_chapter_minimum(&json!({})).unwrap(), None);
        assert_eq!(
            prepared_chapter_minimum(&json!({"minimum_chars_to_commit":1000})).unwrap(),
            Some(1000)
        );
        assert_eq!(
            prepared_chapter_minimum(&json!({"minimum_chars_to_commit":3000})).unwrap(),
            Some(3000)
        );
        assert_eq!(
            prepared_chapter_minimum(&json!({"minimum_chars_to_commit":u64::MAX})).unwrap(),
            Some(u64::MAX)
        );
        for bad in [
            json!(null),
            json!(0),
            json!(-1),
            json!(1.5),
            json!("1000"),
            json!(true),
            json!([]),
            json!({}),
        ] {
            assert!(prepared_chapter_minimum(&json!({"minimum_chars_to_commit":bad})).is_err());
        }
    }

    #[test]
    fn prepared_minimum_never_weakens_current_or_existing_card_delivery_gate() {
        assert_eq!(effective_chapter_delivery_minimum(0, Some(1000)), 1000);
        assert_eq!(effective_chapter_delivery_minimum(1200, Some(1000)), 1200);
        assert_eq!(effective_chapter_delivery_minimum(1000, None), 1000);
        assert_eq!(effective_chapter_delivery_minimum(3000, Some(3000)), 3000);
        assert_eq!(effective_chapter_delivery_minimum(0, None), 0);
        let required = effective_chapter_delivery_minimum(0, Some(1000));
        assert!(chapter_length_issue(800, required, Some(20000)).is_some());
        assert!(chapter_length_issue(1000, required, Some(20000)).is_none());
        let impossible = effective_chapter_delivery_minimum(3000, Some(20001));
        assert!(
            chapter_length_issue(20000, impossible, Some(20000))
                .unwrap()
                .contains("exceeds chapter maximum")
        );
    }

    #[test]
    fn new_chapter_policy_keeps_three_distinct_bounds() {
        assert_eq!(
            new_chapter_policy(DEFAULT_CHAPTER_TARGET).unwrap(),
            (6000, Some(3000), 20000)
        );
        assert_eq!(
            new_chapter_policy(10000).unwrap(),
            (10000, Some(3000), 20000)
        );
        assert_eq!(new_chapter_policy(1000).unwrap(), (1000, None, 20000));
        assert_eq!(
            new_chapter_policy(20000).unwrap(),
            (20000, Some(3000), 20000)
        );
        assert!(new_chapter_policy(20001).is_err());
        assert_eq!(
            context_draft_recommendation(3000, None, Some(3000), Some(6000)).unwrap(),
            6000
        );
    }

    #[test]
    fn chapter_length_boundaries_do_not_count_whitespace_or_retroactively_cap_legacy() {
        for (count, rejected) in [
            (2999, true),
            (3000, false),
            (6000, false),
            (20000, false),
            (20001, true),
        ] {
            let body = "\u{96e8} \r\n".repeat(count);
            assert_eq!(length(&body), count);
            assert_eq!(
                chapter_length_issue(length(&body) as u64, 3000, Some(20000)).is_some(),
                rejected
            );
        }
        assert!(chapter_length_issue(4999, 5000, None).is_some());
        assert!(chapter_length_issue(20001, 5000, None).is_none());
        assert!(chapter_length_issue(999, 1000, None).is_some());
        let impossible = chapter_length_issue(19999, 20001, Some(20000)).unwrap();
        assert!(impossible.contains("minimum 20001 exceeds chapter maximum 20000"));
        assert!(chapter_length_issue(1000, 1000, None).is_none());
    }

    #[test]
    fn default_chapter_goal_remains_10000_not_5750() {
        assert_eq!(
            context_draft_recommendation(5000, Some(10000), Some(5000), Some(10000)).unwrap(),
            10000
        );
    }

    #[test]
    fn no_card_still_displays_explicit_default_policy_target() {
        assert_eq!(
            context_draft_recommendation(5000, None, Some(5000), Some(10000)).unwrap(),
            10000
        );
    }

    #[test]
    fn actual_saved_card_target_is_respected_above_project_default() {
        assert_eq!(
            context_draft_recommendation(5000, Some(15000), Some(5000), Some(10000)).unwrap(),
            15000
        );
    }

    #[test]
    fn old_or_missing_saved_recommendation_keeps_present_policy_target() {
        assert_eq!(
            context_draft_recommendation(5000, Some(5750), Some(5000), Some(10000)).unwrap(),
            10000
        );
        assert_eq!(
            context_draft_recommendation(5000, Some(0), Some(5000), Some(10000)).unwrap(),
            10000
        );
    }

    #[test]
    fn changed_current_minimum_never_uses_lower_saved_recommendation() {
        assert_eq!(
            context_draft_recommendation(12000, Some(10000), Some(5000), Some(10000)).unwrap(),
            13800
        );
    }

    #[test]
    fn legacy_and_explicit_short_chapter_policy_keeps_existing_buffer() {
        assert_eq!(
            context_draft_recommendation(1000, Some(1150), None, Some(1000)).unwrap(),
            1150
        );
        assert_eq!(
            context_draft_recommendation(1000, None, None, Some(10000)).unwrap(),
            1150
        );
        assert_eq!(
            context_draft_recommendation(1000, None, Some(0), Some(10000)).unwrap(),
            1150
        );
    }

    #[test]
    fn legacy_card_recommendation_is_not_discarded() {
        assert_eq!(
            context_draft_recommendation(1000, Some(1700), None, Some(1000)).unwrap(),
            1700
        );
    }

    #[test]
    fn missing_target_and_zero_minimum_do_not_fabricate_recommendations() {
        assert_eq!(
            context_draft_recommendation(5000, None, Some(5000), None).unwrap(),
            5750
        );
        assert_eq!(
            context_draft_recommendation(0, None, None, None).unwrap(),
            0
        );
    }

    #[test]
    fn existing_floor_rounding_and_overflow_error_are_preserved() {
        assert_eq!(
            context_draft_recommendation(501, None, None, None).unwrap(),
            576
        );
        let err = context_draft_recommendation(u64::MAX, Some(u64::MAX), Some(1), Some(u64::MAX))
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Writer length recommendation exceeds the supported integer range."
        );
    }

    #[test]
    fn explicit_persisted_u64_recommendation_is_not_multiplied() {
        assert_eq!(
            context_draft_recommendation(5000, Some(u64::MAX), Some(5000), Some(10000)).unwrap(),
            u64::MAX
        );
    }

    #[test]
    fn direct_prose_plan_uses_the_bound_native_commit_without_writing_early() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"核对各处刻度，再交给下一班检修员。"}}),
            &json!({}),
        )
        .unwrap();
        let binding = binding_value(p, &project, "novel").unwrap();
        let body = (0..70)
            .map(|n| format!("{n} 她核对这一处不同的刻度，并将各自的测量结果交给下一班检修员。\n"))
            .collect::<String>();
        let before = fs::read(state_path(&project).unwrap()).unwrap();
        let plan = crate::modes::writer_direct_prose(p, Some(&binding), &body).unwrap();
        assert_eq!(fs::read(state_path(&project).unwrap()).unwrap(), before);
        let recovery::Followup::Commit(args) = plan else {
            panic!("prepared direct prose must use native commit");
        };
        assert_eq!(args["action"], "commit_chapter");
        assert_eq!(args["data"]["content"], body.trim());
        execute(&args, p, &json!({})).unwrap();
        assert!(
            read_text(&p.join("novel/novel/manuscript.txt"))
                .unwrap()
                .contains(body.trim())
        );
        assert!(matches!(
            crate::modes::writer_direct_prose(p, Some(&binding), &body).unwrap(),
            recovery::Followup::NotApplicable
        ));
    }

    #[test]
    fn direct_prose_keeps_a_project_in_the_workspace_root() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let args = json!({"action":"bootstrap","novel_id":"root-novel","title":"Root project",
            "brief":"Explicit 1000 characters short story","target_chars":1000,
            "chapter_target_chars":1000,"output_dir":"."});
        execute(&args, p, &json!({})).unwrap();
        let data = serde_json::Map::from_iter(DOCUMENTS.iter().map(|(key, _, _)| {
            (
                (*key).into(),
                json!("Concrete original facts and constraints."),
            )
        }));
        execute(
            &json!({"action":"configure","novel_id":"root-novel","output_dir":".","data":data}),
            p,
            &json!({}),
        )
        .unwrap();
        execute(&json!({"action":"prepare_chapter","novel_id":"root-novel","output_dir":".",
            "title":"Start","data":{"outline":"Follow the original project in the workspace root."}}), p, &json!({})).unwrap();
        let project = p.join("root-novel");
        let binding = binding_value(p, &project, "root-novel").unwrap();
        let body = (0..70)
            .map(|n| format!("{n} 她核对这一处不同的刻度，并将各自的测量结果交给下一班检修员。\n"))
            .collect::<String>();
        let recovery::Followup::Commit(args) =
            crate::modes::writer_direct_prose(p, Some(&binding), &body).unwrap()
        else {
            panic!("root project prose must use native commit");
        };
        execute(&args, p, &json!({})).unwrap();
        assert_eq!(
            read_json(&state_path(&project).unwrap()).unwrap()["completed_chapters"],
            1
        );
        assert!(!p.join("novels").exists());
        assert!(
            read_text(&p.join("novel/root-novel/manuscript.txt"))
                .unwrap()
                .contains(body.trim())
        );
    }

    #[test]
    fn append_overlap_does_not_drop_meaningful_chinese_punctuation_or_words() {
        assert_eq!(
            append_unseen_paragraphs(&["不可以。"], &["不，可以。", "她转身。"]),
            "不，可以。\n\n她转身。"
        );
        assert_eq!(
            append_unseen_paragraphs(&["她在等我。"], &["她等我。", "她站了起来。"]),
            "她等我。\n\n她站了起来。"
        );
        assert_eq!(
            append_unseen_paragraphs(&["她是医生。"], &["她医生。"]),
            "她医生。"
        );
    }

    #[test]
    fn append_overlap_keeps_meaningful_internal_spacing() {
        assert_eq!(
            append_unseen_paragraphs(
                &["They are now here."],
                &["They are nowhere.", "The trail ends."]
            ),
            "They are nowhere.\n\nThe trail ends."
        );
        assert_eq!(append_unseen_paragraphs(&["a  b"], &["a b"]), "a b");
    }

    #[test]
    fn append_overlap_keeps_exact_recurring_motif_away_from_suffix() {
        assert_eq!(
            append_unseen_paragraphs(
                &["门铃响了。", "她关窗。", "夜色落下。"],
                &["门铃响了。", "她转身。"]
            ),
            "门铃响了。\n\n她转身。"
        );
        assert_eq!(
            append_unseen_paragraphs(&["A", "B", "C"], &["B", "C", "A", "D"]),
            "A\n\nD"
        );
    }

    #[test]
    fn append_overlap_recognizes_full_exact_replay_beyond_local_window() {
        let prior = (0..40)
            .map(|n| format!("old paragraph {n}"))
            .collect::<Vec<_>>();
        let old = prior.iter().map(String::as_str).collect::<Vec<_>>();
        let mut new = old.clone();
        new.push("new paragraph");
        assert_eq!(append_unseen_paragraphs(&old, &new), "new paragraph");
        assert_eq!(append_unseen_paragraphs(&old, &old), "");
        assert_eq!(
            append_unseen_paragraphs(&old, &["old paragraph 2", "new paragraph"]),
            "old paragraph 2\n\nnew paragraph"
        );
    }

    #[test]
    fn append_overlap_still_removes_exact_echo_and_line_ending_alias() {
        assert_eq!(
            append_unseen_paragraphs(&["A", "B", "C"], &["B", "C", "D"]),
            "D"
        );
        assert_eq!(append_unseen_paragraphs(&["A", "B"], &["A", "B"]), "");
        assert_eq!(
            append_unseen_paragraphs(&["甲\r\n乙"], &["甲\n乙", "丙"]),
            "丙"
        );
        assert_eq!(append_unseen_paragraphs(&["  甲  "], &["甲", "乙"]), "乙");
        assert_eq!(append_unseen_paragraphs(&[], &["新段"]), "新段");
        assert_eq!(append_unseen_paragraphs(&["旧段"], &[]), "");
    }

    // Native integration fixture: the existing paragraph regex still separates
    // both LF and CRLF text. Only literal equivalent prefix paragraphs disappear.
    // Native regex-split fixture; not part of the extracted pure harness.
    #[test]
    fn merge_append_retains_recurring_motif_and_removes_full_exact_replay() {
        assert_eq!(
            merge_append(
                "门铃响了。\r\n\r\n她关窗。\r\n\r\n夜色落下。",
                "门铃响了。\n\n她转身。"
            ),
            "门铃响了。\n\n她转身。"
        );
        let old = (0..40)
            .map(|n| format!("old paragraph {n}"))
            .collect::<Vec<_>>()
            .join("\r\n\r\n");
        let echo = format!("{}\n\nnew paragraph", old.replace("\r\n", "\n"));
        assert_eq!(merge_append(&old, &echo), "new paragraph");
    }

    #[test]
    fn merge_append_retains_distinct_prose_after_normalized_line_endings() {
        assert_eq!(
            merge_append("旧段。\r\n\r\n她在等我。", "她等我。\n\n新段。"),
            "她等我。\n\n新段。"
        );
        assert_eq!(
            merge_append("旧段。\r\n\r\n她在等我。", "她在等我。\n\n新段。"),
            "新段。"
        );
        assert_eq!(
            merge_append("They are now here.", "They are nowhere."),
            "They are nowhere."
        );
    }

    #[test]
    fn direct_prose_append_removes_repeated_tail_and_honors_full_rewrite_and_reprepare() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"保留原稿并继续新的行动。"}}),
            &json!({}),
        )
        .unwrap();
        let binding = binding_value(p, &project, "novel").unwrap();
        let prior = (0..16)
            .map(|n| format!("{n} 她写下这一处的刻度，等候下一班核验。\n\n"))
            .collect::<String>();
        assert!(
            execute(
                &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":prior}}),
                p,
                &json!({})
            )
            .is_err()
        );
        let more = (20..100)
            .map(|n| format!("{n} 检修员核对不同的票据，随后把各自的决定记入车站账簿。\n\n"))
            .collect::<String>();
        let pending = fs::read(artifact(&project, "drafts", 1, "json").unwrap()).unwrap();
        let recovery::Followup::Commit(args) =
            crate::modes::writer_direct_prose(p, Some(&binding), &format!("{prior}{more}"))
                .unwrap()
        else {
            panic!("append recovery must be planned");
        };
        assert!(!text(&args["data"], "append_content").contains("等候下一班核验"));
        assert_eq!(
            fs::read(artifact(&project, "drafts", 1, "json").unwrap()).unwrap(),
            pending
        );
        assert!(matches!(
            crate::modes::writer_direct_prose(p, Some(&binding), &prior).unwrap(),
            recovery::Followup::Retry(_)
        ));
        execute(&args, p, &json!({})).unwrap();
        let manuscript = read_text(&p.join("novel/novel/manuscript.txt")).unwrap();
        assert_eq!(manuscript.matches(prior.trim()).count(), 1);
        let failed_root = tempfile::tempdir().unwrap();
        let p = failed_root.path();
        let (project, mut state) = configured(p);
        let binding = binding_value(p, &project, "novel").unwrap();
        prepare(
            p,
            &project,
            &mut state,
            &json!({"chapter":1,"title":"Next","data":{"outline":"修订明确失败，不重复修补。"}}),
            &json!({}),
        )
        .unwrap();
        let invalid = "重复段落没有任何信息变化，也没有新的行动或者后果。\n\n".repeat(100);
        assert!(execute(&json!({"action":"commit_chapter","novel_id":"novel","chapter":1,"data":{"content":invalid}}), p, &json!({})).is_err());
        assert_eq!(
            read_json(&artifact(&project, "drafts", 1, "json").unwrap()).unwrap()["recovery_mode"],
            "full_rewrite"
        );
        let recovery::Followup::Commit(revised) =
            crate::modes::writer_direct_prose(p, Some(&binding), &more).unwrap()
        else {
            panic!("non-length failure requires full prose");
        };
        assert!(revised["data"].get("content").is_some());
        assert!(revised["data"].get("append_content").is_none());
        for _ in 0..2 {
            assert!(execute(&json!({"action":"commit_chapter","novel_id":"novel","chapter":1,"data":{"content":invalid}}), p, &json!({})).is_err());
        }
        assert!(matches!(
            crate::modes::writer_direct_prose(p, Some(&binding), &more).unwrap(),
            recovery::Followup::Retry(_)
        ));
    }

    #[test]
    fn direct_prose_does_not_promote_wrappers_or_unprepared_conversation_text() {
        let root = tempfile::tempdir().unwrap();
        assert!(matches!(
            crate::modes::writer_direct_prose(root.path(), None, "讨论人物设定").unwrap(),
            recovery::Followup::NotApplicable
        ));
        let (project, mut state) = configured(root.path());
        let binding = binding_value(root.path(), &project, "novel").unwrap();
        assert!(matches!(
            crate::modes::writer_direct_prose(
                root.path(),
                Some(&binding),
                &"讨论人物设定".repeat(100)
            )
            .unwrap(),
            recovery::Followup::NotApplicable
        ));
        prepare(
            root.path(),
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"展开已准备的具体行动。"}}),
            &json!({}),
        )
        .unwrap();
        for content in ["太短。", "<tool_call><function=serial_novel>metadata only"] {
            assert!(matches!(
                crate::modes::writer_direct_prose(root.path(), Some(&binding), content).unwrap(),
                recovery::Followup::Retry(_)
            ));
        }
    }

    #[test]
    fn draft_archive_failure_cannot_publish_a_chapter_or_advance_state() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(p, &project, &mut state, &json!({"title":"Start","data":{"outline":"Preserve the failed original before publishing."}}), &json!({})).unwrap();
        assert!(execute(&json!({"action":"commit_chapter","novel_id":"novel","data":{"content":"保留失败原稿。"}}), p, &json!({})).is_err());
        let pending = artifact(&project, "drafts", 1, "json").unwrap();
        let original = fs::read(&pending).unwrap();
        let before = fs::read(state_path(&project).unwrap()).unwrap();
        fs::write(project.join("drafts/revisions"), b"archive obstruction").unwrap();
        let content = (0..100)
            .map(|n| format!("{n} 她核对不同的票据并将当天的决定记入车站账簿。\n"))
            .collect::<String>();
        assert!(
            execute(
                &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":content}}),
                p,
                &json!({})
            )
            .is_err()
        );
        assert!(!artifact(&project, "chapters", 1, "md").unwrap().exists());
        assert!(!p.join("novel/novel/chapter-0001.txt").exists());
        assert_eq!(fs::read(state_path(&project).unwrap()).unwrap(), before);
        assert_eq!(fs::read(&pending).unwrap(), original);
        fs::remove_file(project.join("drafts/revisions")).unwrap();
        execute(&json!({"action":"configure","novel_id":"novel","data":{"style_guide":"Keep original character decisions."}}), p, &json!({})).unwrap();
        let archived = project.join(format!(
            "drafts/revisions/chapter-0001-{}.json",
            digest(&original)
        ));
        assert_eq!(fs::read(archived).unwrap(), original);
        assert!(!pending.exists());
        let (_, state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(state["completed_chapters"], 1);
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            true
        );
    }

    #[test]
    fn audit_rejects_untracked_drafts_and_mismatched_state_totals() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"An original complete scene."}}),
            &json!({}),
        )
        .unwrap();
        let content = (0..100)
            .map(|n| format!("{n} 她将木牌放到各自的抽屉，重新核对远行的日期。\n"))
            .collect::<String>();
        execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":content}}),
            p,
            &json!({}),
        )
        .unwrap();
        let (_, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            true
        );
        let draft = artifact(&project, "drafts", 2, "json").unwrap();
        fs::create_dir_all(draft.parent().unwrap()).unwrap();
        fs::write(
            &draft,
            "{\"chapter\":2,\"data\":{\"content\":\"崩溃前保留的未提交原文😀\\r\\n\"}}",
        )
        .unwrap();
        let original = fs::read(&draft).unwrap();
        let result = audit(p, &project, &state).unwrap();
        assert_eq!(
            result["completion_ready"], false,
            "An inactive draft still contains undelivered prose."
        );
        assert!(
            execute(
                &json!({"action":"complete","novel_id":"novel"}),
                p,
                &json!({})
            )
            .is_err()
        );
        assert_eq!(fs::read(&draft).unwrap(), original);
        fs::remove_file(&draft).unwrap();
        state["total_chars"] = json!(1);
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            false
        );
        let (_, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        state["completed_chapters"] = json!(3);
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            false
        );
        let (_, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        state["total_han_chars"] = json!(0);
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            false
        );
    }

    fn configured(root: &Path) -> (PathBuf, Value) {
        bootstrap(root,&json!({"novel_id":"novel","title":"Fixture","brief":"Explicit 1000 characters short story","target_chars":1000,"chapter_target_chars":1000})).unwrap();
        let (project, mut state) = load_project(root, &json!({"novel_id":"novel"})).unwrap();
        let data = serde_json::Map::from_iter(DOCUMENTS.iter().map(|(key, _, _)| {
            (
                (*key).into(),
                json!("Concrete original facts and constraints."),
            )
        }));
        configure(root, &project, &mut state, &json!({"data":data})).unwrap();
        (project, state)
    }

    #[test]
    fn bible_header_only_is_incomplete_but_optional_blank_line_is_not_required() {
        assert!(!bible_has_content(""));
        assert!(!bible_has_content(" \t\n"));
        assert!(!bible_has_content("# World Bible\n\n"));
        assert!(!bible_has_content("  ## World Bible ##\n  \n"));
        assert!(bible_has_content("# World Bible\nFact"));
        assert!(bible_has_content("# World Bible\n\nFact"));
        assert!(bible_has_content("# World Bible\r\n事实"));
    }

    #[test]
    fn bible_plain_text_and_literal_hashtags_remain_content() {
        assert!(bible_has_content("Fact"));
        assert!(bible_has_content("#hashtag"));
        assert!(bible_has_content("####### not an ATX header"));
        assert!(bible_has_content("    # literal indented code"));
        assert!(bible_has_content("\t# literal indented code"));
        assert!(!bible_has_content("#\n"));
        assert!(!bible_has_content("## ###\r\n"));
        assert!(bible_has_content("## Roadmap\n### Chapter 1"));
    }

    // Native integration fixture; no real project is opened. Check actual
    // readiness and context receipt against the same exposed body and hash.
    #[test]
    fn bible_context_reports_present_empty_document_and_accepts_manual_single_line_content() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        let file = safe_path(&project, "04-style-guide.md").unwrap();
        let empty = b"# Style Guide\n\n";
        write_bytes(&file, empty).unwrap();
        assert_eq!(
            missing_documents(&project).unwrap(),
            vec!["style_guide".to_owned()]
        );
        let result = context(p, &project, &state, 1, None).unwrap();
        let receipt = &result["bible_sources"]["04-style-guide.md"];
        assert_eq!(receipt["complete"], false);
        assert_eq!(receipt["empty"], true);
        assert_eq!(receipt["missing"], false);
        assert_eq!(receipt["sha256"], digest(empty));
        assert!(
            prepare(
                p,
                &project,
                &mut state,
                &json!({"title":"Start","data":{"outline":"Original plan"}}),
                &json!({})
            )
            .is_err()
        );
        let manual = b"# Style Guide\nConcrete fact.";
        write_bytes(&file, manual).unwrap();
        assert!(missing_documents(&project).unwrap().is_empty());
        let result = context(p, &project, &state, 1, None).unwrap();
        assert_eq!(
            result["bible_sources"]["04-style-guide.md"]["complete"],
            true
        );
        assert_eq!(
            result["bible_sources"]["04-style-guide.md"]["sha256"],
            digest(manual)
        );
        assert_eq!(fs::read(file).unwrap(), manual);
    }

    #[test]
    fn chapter_context_pins_all_bibles_without_silent_truncation() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, state) = configured(p);
        let roadmap = format!("{}ROADMAP_TAIL_SENTINEL", "R".repeat(4100));
        fs::write(project.join("05-roadmap.md"), &roadmap).unwrap();

        let result = context(p, &project, &state, 1, None).unwrap();
        assert_eq!(result["bibles"].as_object().unwrap().len(), 5);
        assert_eq!(result["bibles"]["05-roadmap.md"], roadmap);
        assert_eq!(result["bible_sources"]["05-roadmap.md"]["complete"], true);
        assert_eq!(
            result["bible_sources"]["05-roadmap.md"]["sha256"],
            digest(roadmap.as_bytes())
        );
        fs::remove_file(project.join("04-style-guide.md")).unwrap();
        let missing = context(p, &project, &state, 1, None).unwrap();
        assert_eq!(
            missing["bible_sources"]["04-style-guide.md"]["complete"],
            false
        );
        assert_eq!(
            missing["bible_sources"]["04-style-guide.md"]["missing"],
            true
        );
    }

    #[test]
    fn chapter_context_reports_prepared_basis_and_changed_bible() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Use the prepared world rule."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let card_path = artifact(&project, "control-cards", 1, "json").unwrap();
        let card = read_json(&card_path).unwrap();
        let prepared = context(p, &project, &state, 1, Some(card.clone())).unwrap();
        assert_eq!(prepared["chapter_input_basis_status"]["status"], "current");

        fs::write(
            project.join("01-world-bible.md"),
            "# World Bible\n\nA changed world rule.\n",
        )
        .unwrap();
        let changed = context(p, &project, &state, 1, Some(card)).unwrap();
        assert_eq!(changed["chapter_input_basis_status"]["status"], "changed");
        assert!(
            changed["chapter_input_basis_status"]["changed_bibles"]
                .as_array()
                .unwrap()
                .contains(&json!("01-world-bible.md"))
        );
    }

    #[test]
    fn all_five_bible_versions_are_pinned_and_reported_after_edit() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Use the configured canon."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        for (_, file, _) in DOCUMENTS {
            let bytes = read_bytes(&project.join(file), 16 * 1024 * 1024).unwrap();
            let expected = digest(&bytes);
            assert_eq!(
                read_json(&artifact(&project, "control-cards", 1, "json").unwrap()).unwrap()["input_basis"]
                    ["bibles"][*file],
                expected
            );
        }
        let content = (0..100)
            .map(|index| format!("{index} The configured canon guides a concrete choice.\n"))
            .collect::<String>();
        commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":content,"summary":"The configured canon guides a choice."}}),
            &json!({"cards":[]}),
        )
        .unwrap();

        for (_, file, _) in DOCUMENTS {
            let path = project.join(file);
            let mut changed = read_bytes(&path, 16 * 1024 * 1024).unwrap();
            changed.extend_from_slice(b"\nAn independently revised source.\n");
            write_bytes(&path, &changed).unwrap();

            let result = context(p, &project, &state, 2, None).unwrap();
            let entry = &result["continuity_ledger"][0];
            let status = &entry["input_basis_status"];
            assert_eq!(status["status"], "changed", "{file}");
            assert!(
                status["changed_bibles"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(file)),
                "{file}"
            );
            assert_ne!(
                entry["input_basis"]["bibles"][*file],
                result["chapter_input_basis"]["bibles"][*file],
                "{file}"
            );
            assert_eq!(
                result["chapter_input_basis"]["bibles"][*file],
                digest(&changed),
                "{file}"
            );
        }
    }

    #[test]
    fn chapter_commit_persists_source_basis_and_metadata_provenance() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        bootstrap(
            p,
            &json!({"novel_id":"novel","title":"Fixture","brief":"Explicit 3000 characters short story","target_chars":3000,"chapter_target_chars":1000}),
        )
        .unwrap();
        let (project, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        let documents = serde_json::Map::from_iter(DOCUMENTS.iter().map(|(key, _, _)| {
            (
                (*key).into(),
                json!("Concrete original facts and constraints."),
            )
        }));
        configure(p, &project, &mut state, &json!({"data":documents})).unwrap();
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"A concrete opening event."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let first = (0..100)
            .map(|n| format!("{n} She records the first event and keeps its date unchanged.\n"))
            .collect::<String>();
        execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":first,"summary":"The opening event is recorded.","key_events":["The first event is recorded."],"timeline_updates":["Day one begins."]}}),
            p,
            &json!({"cards":[]}),
        )
        .unwrap();
        let (_, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        let first_sha = text(&state["chapters"]["1"], "sha256").to_owned();
        let prepared_input_basis = read_json(
            &artifact(&project, "control-cards", 1, "json").unwrap(),
        )
        .unwrap()["input_basis"]
            .clone();
        assert_eq!(state["chapters"]["1"]["input_basis"], prepared_input_basis);
        assert_eq!(
            state["chapters"]["1"]["input_basis"]["prior_chapters"],
            json!([])
        );
        for (_, file, _) in DOCUMENTS {
            let bytes = read_bytes(&project.join(file), 16 * 1024 * 1024).unwrap();
            assert_eq!(
                state["chapters"]["1"]["input_basis"]["bibles"][*file],
                digest(&bytes)
            );
        }
        let empty_basis =
            digest(&serde_json::to_vec(&Vec::<(u64, Option<String>)>::new()).unwrap());
        assert_eq!(
            state["chapters"]["1"]["continuity_basis_sha256"],
            empty_basis
        );
        assert_eq!(
            state["chapters"]["1"]["continuity_metadata_fields"],
            json!(["key_events", "timeline_updates"])
        );

        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Second","data":{"outline":"Continue from the recorded event."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let second = (0..100)
            .map(|n| format!("{n} She checks the first date before taking a new action.\n"))
            .collect::<String>();
        execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":second,"summary":"The date is checked.","key_events":[]}}),
            p,
            &json!({"cards":[]}),
        )
        .unwrap();
        let (_, state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        let expected_basis = digest(&serde_json::to_vec(&vec![(1, Some(first_sha))]).unwrap());
        assert_eq!(
            state["chapters"]["2"]["continuity_basis_sha256"],
            expected_basis
        );
        assert_eq!(
            state["chapters"]["2"]["continuity_metadata_fields"],
            json!(["key_events"])
        );
    }

    #[test]
    fn stale_bible_after_prepare_preserves_draft_without_charging_quality_retry() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Follow the prepared world rule."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let pending_path = artifact(&project, "drafts", 1, "json").unwrap();
        let old_retries = 2;
        write_json(
            &pending_path,
            &json!({"chapter":1,"title":"First","data":{"content":"Older rejected draft."},
                "quality_retry_count":old_retries,"max_quality_retry_attempts":3,"recovery_mode":"append_only",
                "requires_reprepare":false,"wstyle_segments":[]}),
        )
        .unwrap();
        fs::write(
            project.join("01-world-bible.md"),
            "# World Bible\n\nChanged after chapter preparation.\n",
        )
        .unwrap();
        let rejected = (0..100)
            .map(|index| format!("{index} The chapter preserves its complete source text after a stale-input refusal."))
            .collect::<Vec<_>>()
            .join("\n");
        let error = commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First","data":{"content":rejected}}),
            &json!({"cards":[]}),
        )
        .unwrap_err();
        assert!(error.to_string().contains("changed sources"));
        assert_eq!(
            failure_receipt(error),
            json!({"version":1,"action":"commit_chapter",
            "chapter":1,"chapter_commit":"pending","draft":"preserved","delivery":"incomplete","reason":"stale_input"})
        );
        let saved = read_json(&pending_path).unwrap();
        assert_eq!(saved["data"]["content"], rejected);
        assert_eq!(saved["quality_retry_count"], old_retries);
        assert_eq!(saved["recovery_mode"], "stale_input");
        assert!(!artifact(&project, "chapters", 1, "md").unwrap().exists());
        assert!(state["chapters"].get("1").is_none());
    }

    #[test]
    fn stale_pending_story_memory_is_not_rebound_after_reprepare() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Use the original world rule."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let old_basis = story_memory_input_basis(&project, &state, 1).unwrap();
        state["story_memory"] = json!({
            "characters":{"Mara":{"name":"Mara","source_basis":old_basis.clone()}},
            "locations":{"North Gate":{"name":"North Gate","source_basis":old_basis.clone()}},
            "plot_events":[{"chapter":1,"summary":"Mara opens the North Gate.",
                "source_basis":old_basis}]
        });
        fs::write(
            project.join("01-world-bible.md"),
            "# World Bible\n\nThe original rule is replaced before commit.\n",
        )
        .unwrap();
        let rejected = (0..100)
            .map(|index| format!("{index} The preserved draft follows the original prepared rule."))
            .collect::<Vec<_>>()
            .join("\n");
        let error = commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":rejected}}),
            &json!({"cards":[]}),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("changed sources"));
        let rejected_path = artifact(&project, "drafts", 1, "json").unwrap();
        let rejected_bytes = read_bytes(&rejected_path, 16 * 1024 * 1024).unwrap();
        assert_eq!(
            read_json(&rejected_path).unwrap()["data"]["content"],
            rejected
        );

        prepare(
            p,
            &project,
            &mut state,
            &json!({"chapter":1,"title":"First","data":{"outline":"Review the revised world rule."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let archived = safe_path(
            &project,
            &format!(
                "drafts/revisions/chapter-0001-{}.json",
                digest(&rejected_bytes)
            ),
        )
        .unwrap();
        assert_eq!(
            read_bytes(&archived, 16 * 1024 * 1024).unwrap(),
            rejected_bytes
        );
        let current_card =
            read_json(&artifact(&project, "control-cards", 1, "json").unwrap()).unwrap();
        assert_ne!(
            current_card["input_basis"],
            state["story_memory"]["characters"]["Mara"]["source_basis"]["input_basis"]
        );

        let accepted = (0..100)
            .map(|index| format!("{index} The reviewed draft follows the updated world rule.\n"))
            .collect::<String>();
        commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":accepted,"summary":"The updated world rule is reviewed."}}),
            &json!({"cards":[]}),
        )
        .unwrap();

        let projected = specialist::memory_context(&project, &state).unwrap();
        for (kind, key) in [("characters", "Mara"), ("locations", "North Gate")] {
            let record = &state["story_memory"][kind][key];
            let status = &projected[kind][key]["source_basis_status"];
            assert_eq!(record["source_basis"]["status"], "pending_commit");
            assert_eq!(status["status"], "changed");
            assert_eq!(status["commit_status"], "pending_commit");
            assert!(
                status["changed_bibles"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("01-world-bible.md"))
            );
            assert!(record["source_basis"].get("chapter_sha256").is_none());
        }
        let event = &state["story_memory"]["plot_events"][0];
        let event_status = &projected["plot_events"][0]["source_basis_status"];
        assert_eq!(event["source_basis"]["status"], "pending_commit");
        assert_eq!(event_status["status"], "changed");
        assert_eq!(event_status["commit_status"], "pending_commit");
        assert!(
            event_status["changed_bibles"]
                .as_array()
                .unwrap()
                .contains(&json!("01-world-bible.md"))
        );
        assert!(event["source_basis"].get("chapter_sha256").is_none());
    }

    #[test]
    fn changed_prior_chapter_after_prepare_blocks_downstream_commit() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        bootstrap(
            p,
            &json!({"novel_id":"novel","title":"Fixture","brief":"Explicit 10000 characters short story","target_chars":10000,"chapter_target_chars":1000}),
        )
        .unwrap();
        let (project, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        let documents = serde_json::Map::from_iter(DOCUMENTS.iter().map(|(key, _, _)| {
            (
                (*key).into(),
                json!("Concrete original facts and constraints."),
            )
        }));
        configure(p, &project, &mut state, &json!({"data":documents})).unwrap();
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Record the original event."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let first = (0..100)
            .map(|index| format!("{index} The first event establishes the original consequence.\n"))
            .collect::<String>();
        commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":first,"summary":"The original event is recorded."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        prepare(
            p,
            &project,
            &mut state,
            &json!({"chapter":2,"title":"Second","data":{"outline":"Continue from chapter one."}}),
            &json!({"cards":[]}),
        )
        .unwrap();

        let first_path = artifact(&project, "chapters", 1, "md").unwrap();
        fs::write(
            &first_path,
            "# Chapter 1: First\n\nEdited after chapter 2 preparation.\n",
        )
        .unwrap();
        let rejected = (0..100)
            .map(|index| {
                format!(
                    "{index} Chapter two continues from the previously reviewed first chapter.\n"
                )
            })
            .collect::<String>();
        let error = commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":2,"title":"Second","data":{"content":rejected}}),
            &json!({"cards":[]}),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("changed sources"));
        let pending = read_json(&artifact(&project, "drafts", 2, "json").unwrap()).unwrap();
        let retained = pending["data"]["content"].as_str().unwrap();
        assert_eq!(format!("{retained}\n"), rejected);
        assert_eq!(pending["quality_retry_count"], 0);
        assert!(!artifact(&project, "chapters", 2, "md").unwrap().exists());
        assert!(state["chapters"].get("2").is_none());
    }

    #[test]
    fn pending_native_commit_recovery_rejects_changed_bible() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Follow the prepared world rule."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        fs::create_dir(p.join("novel")).unwrap();
        fs::write(p.join("novel/novel"), b"temporary export obstruction").unwrap();
        let content = (0..100)
            .map(|index| format!("{index} The prepared rule guides the complete chapter.\n"))
            .collect::<String>();
        assert!(commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First","data":{"content":content}}),
            &json!({"cards":[]}),
        )
        .is_err());
        assert!(commit_pending(&project).unwrap());

        fs::remove_file(p.join("novel/novel")).unwrap();
        fs::write(
            project.join("01-world-bible.md"),
            "# World Bible\n\nChanged while the native commit awaited recovery.\n",
        )
        .unwrap();
        let error = execute(
            &json!({"action":"configure","novel_id":"novel","data":{"style_guide":"Keep prose grounded."}}),
            p,
            &json!({}),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("sources changed before recovery"));
        assert!(commit_pending(&project).unwrap());
        let journal =
            read_json(&safe_path(&project, "tracking/native-commit.json").unwrap()).unwrap();
        assert_eq!(journal["status"], "prepared");
        assert_eq!(
            read_json(&state_path(&project).unwrap()).unwrap()["completed_chapters"],
            0
        );
    }

    #[test]
    fn chapter_context_marks_bible_edits_against_committed_input_basis() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Follow the first world rule."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let content = (0..100)
            .map(|index| {
                format!("{index} The first world rule guides the character's next choice.\n")
            })
            .collect::<String>();
        commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":content,"summary":"The original rule guides the choice."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let chapter_path = artifact(&project, "chapters", 1, "md").unwrap();
        let committed_chapter_sha = digest(&read_bytes(&chapter_path, 16 * 1024 * 1024).unwrap());
        let (_, state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        fs::write(
            project.join("01-world-bible.md"),
            "# World Bible\n\nA revised governing rule.\n",
        )
        .unwrap();
        let result = context(p, &project, &state, 2, None).unwrap();
        let status = &result["continuity_ledger"][0]["input_basis_status"];
        assert_eq!(status["status"], "changed");
        assert!(
            status["changed_bibles"]
                .as_array()
                .unwrap()
                .contains(&json!("01-world-bible.md"))
        );
        assert_eq!(
            digest(&read_bytes(&chapter_path, 16 * 1024 * 1024).unwrap()),
            committed_chapter_sha
        );
        assert!(
            result["continuity_gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| {
                    gap["chapter"] == 1
                        && gap["kind"] == "changed_input_basis"
                        && gap["changed_bibles"]
                            .as_array()
                            .unwrap()
                            .contains(&json!("01-world-bible.md"))
                })
        );
    }

    #[test]
    fn chapter_revision_marks_all_story_memory_sources_stale_and_binds_pending_records() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        bootstrap(
            p,
            &json!({"novel_id":"novel","title":"Fixture","brief":"Explicit 10000 characters short story","target_chars":10000,"chapter_target_chars":1000}),
        )
        .unwrap();
        let (project, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        let documents = serde_json::Map::from_iter(DOCUMENTS.iter().map(|(key, _, _)| {
            (
                (*key).into(),
                json!("Concrete original facts and constraints."),
            )
        }));
        configure(p, &project, &mut state, &json!({"data":documents})).unwrap();
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"First","data":{"outline":"Record the original event."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let pending_basis = story_memory_input_basis(&project, &state, 1).unwrap();
        state["story_memory"] = json!({
            "characters":{"Mara":{"name":"Mara","source_basis":pending_basis.clone()}},
            "locations":{"North Gate":{"name":"North Gate","source_basis":pending_basis.clone()}},
            "plot_events":[{"chapter":1,"summary":"The original event creates an obligation.",
                "source_basis":pending_basis}]
        });
        let original = (0..100)
            .map(|index| format!("{index} The original event establishes a concrete obligation.\n"))
            .collect::<String>();
        commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":original,"summary":"The first event creates an obligation."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        assert_eq!(
            state["story_memory"]["plot_events"][0]["source_basis"]["status"],
            "current"
        );
        assert_eq!(
            state["story_memory"]["characters"]["Mara"]["source_basis"]["status"],
            "current"
        );
        assert_eq!(
            state["story_memory"]["locations"]["North Gate"]["source_basis"]["status"],
            "current"
        );
        let previous_sha = state["chapters"]["1"]["sha256"].clone();
        prepare(
            p,
            &project,
            &mut state,
            &json!({"chapter":1,"title":"First","data":{"outline":"Correct the original event."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let revised = (0..100)
            .map(|index| {
                format!("{index} The revised event changes the prior obligation's result.\n")
            })
            .collect::<String>();
        commit(
            p,
            &project,
            &mut state,
            &json!({"action":"commit_chapter","chapter":1,"title":"First",
                "data":{"content":revised,"summary":"The original result is corrected."}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        assert_ne!(state["chapters"]["1"]["sha256"], previous_sha);
        let projected = specialist::memory_context(&project, &state).unwrap();
        assert_eq!(
            projected["plot_events"][0]["source_basis_status"]["status"],
            "changed"
        );
        assert_eq!(
            projected["characters"]["Mara"]["source_basis_status"]["status"],
            "changed"
        );
        assert_eq!(
            projected["locations"]["North Gate"]["source_basis_status"]["status"],
            "changed"
        );
        assert_eq!(
            state["story_memory"]["plot_events"][0]["source_basis"]["status"],
            "current"
        );
        assert_eq!(
            state["story_memory"]["characters"]["Mara"]["source_basis"]["status"],
            "current"
        );
        assert_eq!(
            state["story_memory"]["locations"]["North Gate"]["source_basis"]["status"],
            "current"
        );
    }

    #[test]
    fn legacy_story_memory_without_source_basis_is_explicitly_untracked() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        state["story_memory"] = json!({
            "characters":{"Mara":{"name":"Mara"}},
            "locations":{"North Gate":{"name":"North Gate"}},
            "plot_events":[{"chapter":1,"summary":"A legacy event without provenance."}]
        });
        let projected = specialist::memory_context(&project, &state).unwrap();
        assert_eq!(
            projected["characters"]["Mara"]["source_basis_status"]["status"],
            "untracked"
        );
        assert_eq!(
            projected["locations"]["North Gate"]["source_basis_status"]["status"],
            "untracked"
        );
        assert_eq!(
            projected["plot_events"][0]["source_basis_status"]["status"],
            "untracked"
        );
    }

    #[test]
    fn chapter_context_surfaces_older_incomplete_and_stale_chapter_memory() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        let mut records = serde_json::Map::new();
        let mut prior = Vec::<(u64, String)>::new();
        for chapter in 1..=5 {
            let bytes =
                format!("# Chapter {chapter}: Fixture\n\nChapter {chapter} source prose.\n")
                    .into_bytes();
            write_bytes(
                &artifact(&project, "chapters", chapter, "md").unwrap(),
                &bytes,
            )
            .unwrap();
            let sha256 = digest(&bytes);
            let basis = digest(&serde_json::to_vec(&prior).unwrap());
            let mut record = json!({
                "chapter":chapter,"title":format!("Chapter {chapter}"),
                "path":format!("chapters/chapter-{chapter:04}.md"),"sha256":sha256,
                "summary":format!("Summary for chapter {chapter}"),"summary_source":"model",
                "key_events":[],"timeline_updates":[],"character_updates":[],"relationship_updates":[],
                "opened_threads":[],"advanced_threads":[],"resolved_threads":[],
                "continuity_basis_sha256":basis
            });
            if chapter == 1 {
                record["key_events"] = json!(["The initial mystery remains unresolved."]);
                record["timeline_updates"] = json!(["The first night follows the festival."]);
            }
            if chapter == 2 {
                record["summary_source"] = json!("extractive_fallback");
                record["key_events"] = json!([]);
                record["timeline_updates"] = json!([]);
            }
            records.insert(chapter.to_string(), record);
            prior.push((chapter, sha256));
        }
        state["chapters"] = Value::Object(records);

        let first = context(p, &project, &state, 6, None).unwrap();
        assert_eq!(first["continuity_ledger"].as_array().unwrap().len(), 5);
        assert!(
            first["continuity_ledger"][0]["key_events"]
                .as_array()
                .unwrap()
                .contains(&json!("The initial mystery remains unresolved."))
        );
        assert!(
            first["continuity_gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["chapter"] == 2)
        );
        assert_eq!(first["continuity_ledger"][0]["basis_status"], "current");
        assert_eq!(
            first["continuity_ledger"][1]["summary_status"],
            "extractive_fallback"
        );

        let revised = b"# Chapter 1: Fixture\n\nRevised chapter one source prose.\n";
        write_bytes(&artifact(&project, "chapters", 1, "md").unwrap(), revised).unwrap();
        state["chapters"]["1"]["sha256"] = json!(digest(revised));
        let second = context(p, &project, &state, 6, None).unwrap();
        assert_eq!(second["continuity_ledger"][0]["basis_status"], "current");
        assert_eq!(second["continuity_ledger"][1]["basis_status"], "stale");
        assert!(
            second["continuity_gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["chapter"] == 2 && gap["kind"] == "stale_basis")
        );

        write_bytes(
            &artifact(&project, "chapters", 1, "md").unwrap(),
            b"# Chapter 1: Fixture\n\nEdited on disk without state reconciliation.\n",
        )
        .unwrap();
        state["chapters"]["3"]
            .as_object_mut()
            .unwrap()
            .remove("continuity_basis_sha256");
        let third = context(p, &project, &state, 6, None).unwrap();
        assert_eq!(third["continuity_ledger"][0]["source_status"], "changed");
        assert_eq!(third["continuity_ledger"][2]["basis_status"], "untracked");
        assert!(
            third["continuity_gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["chapter"] == 1 && gap["kind"] == "chapter_source_changed")
        );
        assert!(
            third["continuity_gaps"]
                .as_array()
                .unwrap()
                .iter()
                .any(|gap| gap["chapter"] == 3 && gap["kind"] == "untracked_basis")
        );
    }

    #[test]
    fn very_large_length_and_chapter_inputs_preserve_prose_without_integer_wrap() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        // Simulate an older project without a maximum.
        state
            .as_object_mut()
            .unwrap()
            .remove("chapter_maximum_chars");
        save(&project, &mut state).unwrap();
        prepare(p, &project, &mut state, &json!({"title":"Start","data":{"outline":"A concrete original action","target_chars":u64::MAX}}), &json!({})).unwrap();
        let card = artifact(&project, "control-cards", 1, "json").unwrap();
        assert!(
            read_json(&card).unwrap()["minimum_chars_to_commit"]
                .as_u64()
                .unwrap()
                > u64::MAX / 2
        );
        assert!(execute(&json!({"action":"commit_chapter","novel_id":"novel","data":{"content":"完整的短篇原文。"}}), p, &json!({})).is_err());
        let draft = read_json(&artifact(&project, "drafts", 1, "json").unwrap()).unwrap();
        assert_eq!(draft["data"]["content"], "完整的短篇原文。");
        assert!(draft["quality"]["minimum_chars"].as_u64().unwrap() > u64::MAX / 2);
        let before = fs::read(&card).unwrap();
        assert!(prepare(p, &project, &mut state, &json!({"chapter":u64::MAX,"title":"Invalid","data":{"outline":"Invalid numeric chapter"}}), &json!({})).is_err());
        state["chapter_minimum_chars"] = json!(u64::MAX);
        assert!(prepare(p, &project, &mut state, &json!({"title":"Invalid recommendation","data":{"outline":"A concrete original action"}}), &json!({})).is_err());
        assert_eq!(fs::read(&card).unwrap(), before);
    }

    // Native synthetic fixture. The saved card's delivery floor and the
    // mechanical report must agree even after the book has reached its goal.
    #[test]
    fn prepared_short_chapter_length_matches_review_and_revision_gate() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        let prepared = prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"Original plan"}}),
            &json!({}),
        )
        .unwrap();
        let card = prepared["data"]["control_card"].clone();
        assert_eq!(card["minimum_chars_to_commit"], 1000);
        assert_eq!(card["maximum_chars_to_commit"], 20000);
        let short = "\u{96e8}".repeat(800);
        let exact = "\u{96e8}".repeat(1000);
        let report = mechanical_report(&project, &state, 1, &short, &card).unwrap();
        assert_eq!(report["minimum_chars"], 1000);
        assert_eq!(report["passed"], false);
        assert_eq!(
            mechanical_report(&project, &state, 1, &exact, &card).unwrap()["passed"],
            true
        );
        let mut historical = card.clone();
        historical
            .as_object_mut()
            .unwrap()
            .remove("minimum_chars_to_commit");
        let legacy = mechanical_report(&project, &state, 1, &short, &historical).unwrap();
        assert_eq!(legacy["minimum_chars"], 700);
        assert_eq!(legacy["passed"], true);
        let mut malformed = card.clone();
        malformed["minimum_chars_to_commit"] = Value::Null;
        assert!(mechanical_report(&project, &state, 1, &short, &malformed).is_err());
        assert!(context(p, &project, &state, 1, Some(malformed)).is_err());
        let mut impossible = card.clone();
        impossible["minimum_chars_to_commit"] = json!(20001);
        assert!(context(p, &project, &state, 1, Some(impossible.clone())).is_err());
        assert_eq!(
            mechanical_report(&project, &state, 1, &exact, &impossible).unwrap()["passed"],
            false
        );
        let original = "\u{96e8}".repeat(1200);
        execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":original}}),
            p,
            &json!({}),
        )
        .unwrap();
        let (_, saved) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(delivery_minimum(&saved), 0);
        let path = artifact(&project, "chapters", 1, "md").unwrap();
        let before = fs::read(&path).unwrap();
        let revision = "\u{4e91}".repeat(800);
        let error = execute(&json!({"action":"commit_chapter","novel_id":"novel","chapter":1,"data":{"content":revision}}), p, &json!({})).unwrap_err();
        assert!(error.to_string().contains("minimum is 1000"));
        assert_eq!(fs::read(path).unwrap(), before);
        let draft = read_json(&artifact(&project, "drafts", 1, "json").unwrap()).unwrap();
        assert_eq!(draft["data"]["content"], revision);
        assert_eq!(draft["quality"]["minimum_chars"], 1000);
    }

    #[test]
    fn new_default_maximum_rejects_without_losing_draft_and_preserves_old_policy() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let invalid = json!({"novel_id":"new-invalid","title":"Invalid","brief":"Novel","chapter_target_chars":20001});
        assert!(
            bootstrap(p, &invalid)
                .unwrap_err()
                .to_string()
                .contains("cannot exceed 20000")
        );
        assert!(!p.join("novels").join("new-invalid").exists());
        bootstrap(
            p,
            &json!({"novel_id":"novel","title":"Fixture","brief":"A novel"}),
        )
        .unwrap();
        let (project, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        let bibles = serde_json::Map::from_iter(
            DOCUMENTS
                .iter()
                .map(|(key, _, _)| ((*key).into(), json!("Original bible body"))),
        );
        configure(p, &project, &mut state, &json!({"data":bibles})).unwrap();
        let oversized_target =
            json!({"title":"Start","data":{"outline":"Original plan","target_chars":20001}});
        assert!(prepare(p, &project, &mut state, &oversized_target, &json!({})).is_err());
        assert!(
            !artifact(&project, "control-cards", 1, "json")
                .unwrap()
                .is_file()
        );
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"Original plan"}}),
            &json!({}),
        )
        .unwrap();
        let body = "\u{96e8}".repeat(20001);
        let rejected = execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":body}}),
            p,
            &json!({}),
        )
        .unwrap_err();
        assert!(rejected.to_string().contains("maximum is 20000"));
        let draft = read_json(&artifact(&project, "drafts", 1, "json").unwrap()).unwrap();
        assert_eq!(draft["data"]["content"], body);
        assert_eq!(draft["quality"]["maximum_chars"], 20000);
        assert_eq!(draft["recovery_mode"], "full_rewrite");
        assert!(!artifact(&project, "chapters", 1, "md").unwrap().is_file());
        let (_, mut old) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        old.as_object_mut().unwrap().remove("chapter_maximum_chars");
        old["chapter_target_chars"] = json!(10000);
        old["chapter_minimum_chars"] = json!(5000);
        save(&project, &mut old).unwrap();
        let (_, loaded) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(loaded["chapter_minimum_chars"], 5000);
        assert_eq!(loaded["chapter_target_chars"], 10000);
        assert!(
            public(p, &project, &loaded)
                .unwrap()
                .get("chapter_maximum_chars")
                .is_none()
        );
        let before = read_bytes(&state_path(&project).unwrap(), 16 * 1024 * 1024).unwrap();
        let repeat = json!({"novel_id":"novel","title":"Existing","brief":"Novel","chapter_target_chars":20001});
        assert!(
            bootstrap(p, &repeat)
                .unwrap_err()
                .to_string()
                .contains("already exists")
        );
        assert_eq!(
            read_bytes(&state_path(&project).unwrap(), 16 * 1024 * 1024).unwrap(),
            before
        );
    }

    #[test]
    fn five_bibles_control_cards_and_saved_binding() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        bootstrap(
            p,
            &json!({"novel_id":"novel","title":"Fixture","brief":"A novel"}),
        )
        .unwrap();
        let (project, mut state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(state["target_chars"], 100000);
        assert_eq!(state["chapter_target_chars"], 6000);
        assert_eq!(state["chapter_minimum_chars"], 3000);
        assert_eq!(state["chapter_maximum_chars"], 20000);
        assert_eq!(
            public(p, &project, &state).unwrap()["chapter_maximum_chars"],
            20000
        );
        assert!(
            prepare(
                p,
                &project,
                &mut state,
                &json!({"title":"Start","data":{"outline":"Original plan"}}),
                &json!({})
            )
            .is_err()
        );
        let data = serde_json::Map::from_iter(
            DOCUMENTS
                .iter()
                .map(|(key, _, _)| ((*key).into(), json!("Original bible body"))),
        );
        configure(p, &project, &mut state, &json!({"data":data})).unwrap();
        let result = prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"Original plan"}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        assert_eq!(result["data"]["minimum_chars_to_commit"], 3000);
        assert_eq!(result["data"]["recommended_draft_chars"], 6000);
        assert_eq!(result["data"]["maximum_chars_to_commit"], 20000);
        assert_eq!(
            result["data"]["control_card"]["maximum_chars_to_commit"],
            20000
        );
        assert_eq!(infer_binding(p).unwrap().unwrap()["novel_id"], "novel");
        assert!(prepare(p,&project,&mut state,&json!({"chapter":2,"title":"Skip","data":{"outline":"Cannot skip prepared chapter"}}),&json!({})).is_err());
    }

    #[test]
    fn identical_prepare_keeps_rejected_draft_and_repair_budget() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, _) = configured(p);
        let card_args = json!({"action":"prepare_chapter","novel_id":"novel","chapter":1,
            "title":"来信","data":{"outline":"核对旧信日期，再请借书人确认。"}});
        let attempt = |content: &str| {
            execute(
                &json!({"action":"commit_chapter","novel_id":"novel","chapter":1,
                "data":{"content":content}}),
                p,
                &json!({}),
            )
            .unwrap_err()
            .to_string()
        };
        execute(&card_args, p, &json!({})).unwrap();
        assert!(attempt("读完旧信 😀\r\n她写下一行署名。").contains("1/3"));
        let draft = artifact(&project, "drafts", 1, "json").unwrap();
        let card = artifact(&project, "control-cards", 1, "json").unwrap();
        let state_file = state_path(&project).unwrap();
        let before = fs::read(&draft).unwrap();
        let old_card = fs::read(&card).unwrap();
        let old_state = fs::read(&state_file).unwrap();
        execute(&card_args, p, &json!({})).unwrap();
        assert_eq!(fs::read(&draft).unwrap(), before);
        assert_eq!(fs::read(&card).unwrap(), old_card);
        assert_eq!(fs::read(&state_file).unwrap(), old_state);
        assert!(attempt("清晨，她发现另一个名字。").contains("2/3"));
        execute(&card_args, p, &json!({})).unwrap();
        assert_eq!(read_json(&draft).unwrap()["quality_retry_count"], 2);
        assert!(attempt("直到闭馆，她才查明邮戳。").contains("3/3"));
        let exhausted = fs::read(&draft).unwrap();
        assert!(
            execute(&card_args, p, &json!({}))
                .unwrap_err()
                .to_string()
                .contains("identical reprepare")
        );
        assert_eq!(fs::read(&draft).unwrap(), exhausted);
        assert_eq!(fs::read(&card).unwrap(), old_card);
        assert_eq!(fs::read(&state_file).unwrap(), old_state);

        let mut changed = card_args;
        changed["data"]["outline"] = json!("她到石桥与来信人当面核实，签收原件。");
        execute(&changed, p, &json!({})).unwrap();
        assert!(!draft.exists());
        assert_eq!(
            fs::read(project.join(format!(
                "drafts/revisions/chapter-0001-{}.json",
                digest(&exhausted)
            )))
            .unwrap(),
            exhausted
        );
        assert_ne!(fs::read(card).unwrap(), old_card);
    }

    #[test]
    fn invalid_append_type_preserves_rejected_prose_and_repair_budget() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"Complete original action"}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        assert!(execute(&json!({"action":"commit_chapter","novel_id":"novel","data":{"content":"保留完整的首次短稿。"}}),p,&json!({"cards":[]})).is_err());
        let pending = artifact(&project, "drafts", 1, "json").unwrap();
        let state_path = safe_path(&project, "tracking/state.json").unwrap();
        let before_draft = fs::read(&pending).unwrap();
        let before_state = fs::read(&state_path).unwrap();
        for append in [json!(true), json!(false), json!(42), json!([]), json!({})] {
            let error = execute(&json!({"action":"commit_chapter","novel_id":"novel","data":{"append_content":append,"content":"这只是新增片段，不是完整替换稿。"}}),p,&json!({"cards":[]})).unwrap_err().to_string();
            assert!(
                error.contains("data.append_content must be a string"),
                "{error}"
            );
            assert_eq!(fs::read(&pending).unwrap(), before_draft);
            assert_eq!(fs::read(&state_path).unwrap(), before_state);
        }
    }

    #[test]
    fn rejected_prose_append_recovery_export_audit_and_original_revision() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"Complete original action"}}),
            &json!({"cards":[]}),
        )
        .unwrap();
        let short = (0..12)
            .map(|n| format!("{n} 从门口走到河岸，角色作出属于自己的决定。\n"))
            .collect::<String>();
        let failure = execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":short}}),
            p,
            &json!({"cards":[]}),
        )
        .unwrap_err();
        assert_eq!(
            failure_receipt(failure),
            json!({"version":1,"action":"commit_chapter","chapter":1,"chapter_commit":"pending",
            "draft":"preserved","delivery":"incomplete","reason":"quality_gate"})
        );
        let pending = read_json(&artifact(&project, "drafts", 1, "json").unwrap()).unwrap();
        assert_eq!(pending["data"]["content"], short.trim());
        assert_eq!(pending["recovery_mode"], "append_only");
        let append = (12..100)
            .map(|n| format!("{n} 她拿回自己的行李，然后踏入新的车站继续路程。\n"))
            .collect::<String>();
        execute(&json!({"action":"commit_chapter","novel_id":"novel","data":{"append_content":append,"summary":"Original summary","opened_threads":["A"],"timeline_updates":["Day one"]}}),p,&json!({"cards":[]})).unwrap();
        let (_, state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(state["completed_chapters"], 1);
        assert_eq!(
            state["chapters"]["1"]["continuity_basis_sha256"],
            digest(&serde_json::to_vec(&Vec::<(u64, String)>::new()).unwrap())
        );
        assert_eq!(state["open_threads"], json!(["A"]));
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            true
        );
        let original = fs::read(artifact(&project, "chapters", 1, "md").unwrap()).unwrap();
        assert!(
            String::from_utf8(original.clone())
                .unwrap()
                .contains(short.trim())
        );
        let revised = (0..100)
            .map(|n| format!("{n} 另一次旅途里，她选择把钥匙交还给站长。\n"))
            .collect::<String>();
        execute(&json!({"action":"commit_chapter","novel_id":"novel","chapter":1,"data":{"content":revised}}),p,&json!({"cards":[]})).unwrap();
        assert_eq!(
            fs::read(
                safe_path(
                    &project,
                    &format!("chapters/revisions/chapter-0001-{}.md", digest(&original))
                )
                .unwrap()
            )
            .unwrap(),
            original
        );
        execute(
            &json!({"action":"complete","novel_id":"novel"}),
            p,
            &json!({}),
        )
        .unwrap();
        fs::write(
            artifact(&project, "chapters", 1, "md").unwrap(),
            b"changed after completion",
        )
        .unwrap();
        let failure = execute(
            &json!({"action":"complete","novel_id":"novel"}),
            p,
            &json!({}),
        )
        .unwrap_err();
        assert_eq!(
            failure_receipt(failure),
            json!({"version":1,"action":"complete","chapter_commit":"unknown",
            "draft":"unknown","delivery":"incomplete","reason":"completion_blocked"})
        );
    }

    #[test]
    fn failed_export_preserves_and_recovers_the_complete_commit() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let (project, mut state) = configured(p);
        prepare(
            p,
            &project,
            &mut state,
            &json!({"title":"Start","data":{"outline":"Concrete original action"}}),
            &json!({}),
        )
        .unwrap();
        let content = (0..100)
            .map(|n| format!("{n} 她把票据放在桌上，等待车站恢复自己的灯光。\n"))
            .collect::<String>();
        fs::create_dir(p.join("novel")).unwrap();
        fs::write(p.join("novel/novel"), b"fixture obstruction").unwrap();
        let failure = execute(
            &json!({"action":"commit_chapter","novel_id":"novel","data":{"content":content}}),
            p,
            &json!({}),
        )
        .unwrap_err();
        assert_eq!(
            failure_receipt(failure),
            json!({"version":1,"action":"commit_chapter","chapter":1,"chapter_commit":"pending",
            "draft":"unknown","delivery":"incomplete","reason":"reader_export_failed"})
        );
        assert_eq!(
            read_json(&state_path(&project).unwrap()).unwrap()["completed_chapters"],
            0
        );
        assert!(commit_pending(&project).unwrap());
        let journal =
            read_json(&safe_path(&project, "tracking/native-commit.json").unwrap()).unwrap();
        assert!(
            journal["chapter_text"]
                .as_str()
                .unwrap()
                .contains(content.trim())
        );
        // Recovering an older obstructed journal from another command must not
        // misattribute a commit_chapter receipt to that command.
        let unrelated = execute(
            &json!({"action":"configure","novel_id":"novel","data":{"style_guide":"Preserve established facts."}}),
            p,
            &json!({}),
        )
        .unwrap_err();
        assert!(unrelated.downcast::<DeliveryFailure>().is_err());
        fs::remove_file(p.join("novel/novel")).unwrap();

        // The author can edit the new chapter while its reader export is blocked.
        let chapter = artifact(&project, "chapters", 1, "md").unwrap();
        let authored = "作者修订 😀\r\n保留手写结局。\r\n".as_bytes();
        let original = fs::read(&chapter).unwrap();
        let journal_path = project.join("tracking/native-commit.json");
        let saved_journal = fs::read(&journal_path).unwrap();
        let saved_state = fs::read(state_path(&project).unwrap()).unwrap();
        fs::write(&chapter, authored).unwrap();
        let resume = json!({"action":"configure","novel_id":"novel","data":{"style_guide":"Preserve established facts."}});
        let error = execute(&resume, p, &json!({})).unwrap_err();
        assert!(error.to_string().contains("chapter changed"));
        assert_eq!(fs::read(&chapter).unwrap(), authored);
        assert_eq!(fs::read(&journal_path).unwrap(), saved_journal);
        assert_eq!(
            fs::read(state_path(&project).unwrap()).unwrap(),
            saved_state
        );
        assert!(!p.join("novel/novel").exists());

        let mut legacy = journal;
        assert_eq!(
            legacy
                .as_object_mut()
                .unwrap()
                .remove("chapter_before_sha256"),
            Some(Value::Null)
        );
        write_json(&journal_path, &legacy).unwrap();
        assert!(
            execute(&resume, p, &json!({}))
                .unwrap_err()
                .to_string()
                .contains("chapter changed")
        );
        assert_eq!(fs::read(&chapter).unwrap(), authored);
        assert_eq!(read_json(&journal_path).unwrap(), legacy);

        fs::write(&chapter, original).unwrap();
        execute(&resume, p, &json!({})).unwrap();
        let (_, state) = load_project(p, &json!({"novel_id":"novel"})).unwrap();
        assert_eq!(state["completed_chapters"], 1);
        assert!(!commit_pending(&project).unwrap());
        assert_eq!(
            audit(p, &project, &state).unwrap()["completion_ready"],
            true
        );
    }
}

#[cfg(test)]
mod chapter_heading_identity_tests {
    use super::normalize_heading;

    #[test]
    fn other_chapter_headings_remain_in_the_manuscript() {
        for first in [
            "第十二章",
            "### 第十二章：潮汐 ###",
            "第一二回 潮汐",
            "第12章：潮汐",
        ] {
            let body = format!("{first}\n\n这是一段嵌入正文的旧章文字。");
            assert_eq!(normalize_heading(&body, "潮汐", 7), body, "{first}");
        }
    }

    #[test]
    fn recognized_same_chapter_spellings_still_normalize() {
        for (n, title) in [
            (7, "第〇七章：潮汐"),
            (12, "第十二章：潮汐"),
            (12, "第一十二章：潮汐"),
            (24, "第二十四章：潮汐"),
            (120, "第一百二十章：潮汐"),
            (205, "第两百零五回：潮汐"),
            (2004, "第两千〇四节：潮汐"),
            (1010, "第一千零一十章：潮汐"),
            (9999, "第九千九百九十九章：潮汐"),
            (12345, "第一二三四五章：潮汐"),
            (7, "第7章：潮汐"),
            (7, "Chapter 7: 潮汐"),
        ] {
            assert_eq!(
                normalize_heading(&format!("{title}\n\n正文"), "潮汐", n),
                "正文",
                "{title}"
            );
        }
    }

    #[test]
    fn ambiguous_or_malformed_numerals_are_not_removed() {
        for first in [
            "第一百二章",
            "第十十章",
            "第两章",
            "第二千二章",
            "第一一百章",
            "第一二三四五六七八九一二三四五六七八九一二三章",
        ] {
            let body = format!("{first}\n正文");
            for n in [2, 20, 102, 120, 2002, 2200, u64::MAX] {
                assert_eq!(normalize_heading(&body, "潮汐", n), body, "{first} / {n}");
            }
        }
    }
}

#[cfg(test)]
mod chinese_written_chapter_number_tests {
    use super::heading_chinese_number_matches as matches;

    #[test]
    fn positional_numerals_are_compared_without_rounding_or_overflow() {
        for (s, n) in [
            ("七", 7),
            ("〇七", 7),
            ("一二", 12),
            ("零", 0),
            ("一二三四五", 12345),
            ("一八四四六七四四〇七三七〇九五五一六一五", u64::MAX),
        ] {
            assert!(matches(s, n), "{s}");
            assert!(!matches(s, n.wrapping_add(1)), "{s}");
        }
        assert!(!matches("一八四四六七四四〇七三七〇九五五一六一六", 0));
    }

    #[test]
    fn written_numerals_match_only_the_expected_chapter() {
        for (raw, expected) in [
            ("十", 10),
            ("一十二", 12),
            ("十二", 12),
            ("二十四", 24),
            ("一百二十", 120),
            ("两百零五", 205),
            ("一千零一十", 1010),
            ("两千〇四", 2004),
            ("两千两百零八", 2208),
            ("九千九百九十九", 9999),
        ] {
            assert_eq!(
                (0..=9999).filter(|&n| matches(raw, n)).collect::<Vec<_>>(),
                vec![expected],
                "{raw}"
            );
        }
    }

    #[test]
    fn ambiguous_forms_are_not_treated_as_another_chapter_number() {
        for raw in [
            "",
            "两",
            "一百二",
            "十十",
            "二千二",
            "一一百",
            "万",
            "一百零零一",
        ] {
            for n in [
                0,
                2,
                10,
                20,
                100,
                101,
                102,
                110,
                120,
                2000,
                2002,
                2200,
                u64::MAX,
            ] {
                assert!(!matches(raw, n), "{raw} / {n}");
            }
        }
    }
}
