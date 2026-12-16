use super::*;
use std::collections::BTreeMap;

mod analysis;

pub(in crate::modes) fn definitions() -> Vec<Value> {
    let mut definitions = vec![
        json!({"type":"function","function":{"name":"novel_context_manager","description":"Manage explicit characters, locations and plot facts in the native Writer project. start_chapter and finalize_chapter use the same five-bible, control-card and commit gates as serial_novel; no arbitrary files or tools are available.","parameters":{"type":"object","properties":{"action":{"type":"string","enum":["start_chapter","get_context","add_character","add_location","add_plot_event","get_memory_stats","finalize_chapter"]},"novel_id":{"type":"string"},"chapter":{"type":"integer","minimum":1},"data":{"type":"object"}},"required":["action","novel_id"]}}}),
        json!({"type":"function","function":{"name":"consistency_checker","description":"Inspect explicit prose and optional native novel facts for text repetitions and evidence-based continuity clues. These deterministic checks do not certify semantic consistency or score literary quality.","parameters":{"type":"object","properties":{"action":{"type":"string","enum":["check_full","check_repetitions","check_contradictions","check_timeline","check_character","check_context"]},"content":{"type":"string"},"chapter":{"type":"integer","minimum":1},"novel_id":{"type":"string"},"options":{"type":"object"}},"required":["action","content"]}}}),
        json!({"type":"function","function":{"name":"plot_analyzer","description":"Describe tone keyword matches, repeated phrases, dialogue surface patterns and supplied chapter flow or arc. Preserve exact evidence and uncertainty; no total literary or character consistency score is produced.","parameters":{"type":"object","properties":{"action":{"type":"string","enum":["analyze_tone","detect_repetitions","check_character_voice","analyze_flow","summarize_arc"]},"content":{"type":"string"},"character":{"type":"string"},"dialogues":{"type":"array","items":{"type":"string"}},"chapters":{"type":"array","items":{"type":"array","prefixItems":[{"type":"integer","minimum":1},{"type":"string"}],"minItems":2,"maxItems":2}}},"required":["action"]}}}),
    ];
    for definition in &mut definitions[..2] {
        definition["function"]["parameters"]["properties"]["output_dir"] = json!({
            "type":"string","default":"novels",
            "description":"Native Writer project output root within the workspace, matching serial_novel."
        });
    }
    definitions
}

pub(super) fn memory(state: &Value) -> Result<Value> {
    let mut result = match state.get("story_memory") {
        None => json!({}),
        Some(value) if value.is_object() => value.clone(),
        _ => {
            return Err(
                "Writer story_memory must be an object; original state was preserved.".into(),
            );
        }
    };
    for key in ["characters", "locations"] {
        if result.get(key).is_none() {
            result[key] = json!({});
        }
        if !result[key].is_object()
            || result[key]
                .as_object()
                .unwrap()
                .values()
                .any(|item| !item.is_object())
        {
            return Err(format!("Writer story_memory.{key} must contain named records; original state was preserved.").into());
        }
    }
    if result.get("plot_events").is_none() {
        result["plot_events"] = json!([]);
    }
    if !result["plot_events"].is_array()
        || result["plot_events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| !item.is_object())
    {
        return Err(
            "Writer story_memory.plot_events must contain records; original state was preserved."
                .into(),
        );
    }
    Ok(result)
}

pub(super) fn memory_context(project: &Path, state: &Value) -> Result<Value> {
    let mut result = memory(state)?;
    for kind in ["characters", "locations"] {
        let records = result[kind].as_object_mut().unwrap();
        for record in records.values_mut() {
            record["source_basis_status"] =
                super::story_memory_source_status(project, state, &record["source_basis"])?;
        }
    }
    let events = result["plot_events"].as_array_mut().unwrap();
    for event in events {
        event["source_basis_status"] =
            super::story_memory_source_status(project, state, &event["source_basis"])?;
    }
    Ok(result)
}

pub(in crate::modes) fn execute(
    name: &str,
    args: &Value,
    root: &Path,
    wstyle: &Value,
) -> Result<Value> {
    match name {
        "consistency_checker" | "story_consistency" => analysis::consistency(args, root),
        "plot_analyzer" | "story_analyzer" => analysis::plot(args),
        _ => context_manager(args, root, wstyle),
    }
}

fn context_manager(args: &Value, root: &Path, wstyle: &Value) -> Result<Value> {
    let action = text(args, "action");
    if ["start_chapter", "finalize_chapter"].contains(&action) {
        let mut native = args.clone();
        native["action"] = json!(if action == "start_chapter" {
            "prepare_chapter"
        } else {
            "commit_chapter"
        });
        return super::execute(&native, root, wstyle);
    }
    let (project, _) = load_project(root, args)?;
    let _lock = lock(&safe_path(&project, "tracking/native.lock")?)?;
    let mut state = read_json(&state_path(&project)?)?;
    validate(
        &state,
        project
            .file_name()
            .unwrap()
            .to_str()
            .ok_or("Writer project identity is not UTF-8.")?,
    )?;
    let chapter = number(
        args,
        "chapter",
        state["active_chapter"].as_u64().unwrap_or(1),
    )?;
    if chapter == 0 {
        return Err("Writer chapter must be positive.".into());
    }
    let mut story = memory(&state)?;
    match action {
        "get_context" => {
            let card = artifact(&project, "control-cards", chapter, "json")?;
            let card = card.is_file().then(|| read_json(&card)).transpose()?;
            let mut result = context(root, &project, &state, chapter, card)?;
            let projected_story = memory_context(&project, &state)?;
            let visible = |key: &str| {
                projected_story[key]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter(|record| {
                        record["first_appearance_chapter"].as_u64().unwrap_or(1) <= chapter
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            };
            result["active_characters"] = json!(visible("characters"));
            result["active_locations"] = json!(visible("locations"));
            result["plot_events"] = json!(
                projected_story["plot_events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|record| record["chapter"].as_u64().unwrap_or(1) <= chapter)
                    .collect::<Vec<_>>()
            );
            object_result(result)
        }
        "get_memory_stats" => object_result(json!({
            "novel":{"id":state["novel_id"],"title":state["title"],"created_at":state["created_at"]},
            "content":{"total_chapters":state["completed_chapters"],"total_chars":state["total_chars"],"total_han_chars":state["total_han_chars"],"tokens":null},
            "memory":{"total_characters":story["characters"].as_object().unwrap().len(),"total_locations":story["locations"].as_object().unwrap().len(),"total_plot_events":story["plot_events"].as_array().unwrap().len(),"total_themes":story["themes"].as_object().map_or(0, |values| values.len())},
            "project":public(root, &project, &state)?
        })),
        "add_character" | "add_location" | "add_plot_event" => {
            if state["status"] == "complete" {
                return Err("Writer project is complete; explicit story-memory edits require an active project.".into());
            }
            if commit_pending(&project)? {
                return Err(
                    "A native Writer commit awaits recovery; resume it before editing story facts."
                        .into(),
                );
            }
            let data = data(args)?;
            if action == "add_plot_event" {
                if text(&data, "summary").is_empty() {
                    return Err("A Writer plot event requires a summary.".into());
                }
                let mut event = data.clone();
                for key in ["action", "novel_id", "output_dir"] {
                    event.as_object_mut().unwrap().remove(key);
                }
                event["chapter"] = json!(chapter);
                event["source"] = json!("novel_context_manager");
                event["source_basis"] = super::story_memory_input_basis(&project, &state, chapter)?;
                event["recorded_at"] = json!(crate::session::now());
                let events = story["plot_events"].as_array_mut().unwrap();
                // An identical retry records the same explicit fact once.
                let mut identity = event.clone();
                identity.as_object_mut().unwrap().remove("recorded_at");
                identity.as_object_mut().unwrap().remove("source_basis");
                if !events.iter().any(|prior| {
                    let mut prior = prior.clone();
                    prior.as_object_mut().unwrap().remove("recorded_at");
                    prior.as_object_mut().unwrap().remove("source_basis");
                    prior == identity
                }) {
                    events.push(event);
                    events.sort_by_key(|item| item["chapter"].as_u64().unwrap_or(0));
                }
            } else {
                let name = text(&data, "name");
                if name.is_empty() {
                    return Err("A Writer character or location requires its explicit name.".into());
                }
                let key = if action == "add_character" {
                    "characters"
                } else {
                    "locations"
                };
                let previous = story[key].get(name);
                let mut record = previous
                    .cloned()
                    .unwrap_or_else(|| json!({"name":name,"first_appearance_chapter":chapter}));
                for (field, value) in data.as_object().unwrap() {
                    if !["action", "novel_id", "output_dir", "chapter"].contains(&field.as_str()) {
                        record[field] = value.clone();
                    }
                }
                record["last_appearance_chapter"] = json!(chapter);
                record["source"] = json!("novel_context_manager");
                record["source_basis"] =
                    super::story_memory_input_basis(&project, &state, chapter)?;
                record["updated_at"] = json!(crate::session::now());
                story[key][name] = record;
            }
            state["story_memory"] = story;
            save(&project, &mut state)?;
            object_result(
                json!({"project":public(root, &project, &state)?,"story_memory":state["story_memory"],"chapter":chapter}),
            )
        }
        _ => Err("Unknown novel_context_manager action.".into()),
    }
}
