use super::*;

pub(crate) enum Followup {
    NotApplicable,
    Commit(Value),
    Retry(String),
}

pub(in crate::modes) fn plan(
    root: &Path,
    binding: Option<&Value>,
    content: &str,
) -> Result<Followup> {
    let Some((project, state)) = wstyle::binding(root, binding)? else {
        return Ok(Followup::NotApplicable);
    };
    validate(&state, text(&state, "novel_id"))?;
    let Some(chapter) = state["active_chapter"]
        .as_u64()
        .filter(|chapter| *chapter > 0)
    else {
        return Ok(Followup::NotApplicable);
    };
    if state["status"] == "complete" {
        return Ok(Followup::NotApplicable);
    }
    let card_path = artifact(&project, "control-cards", chapter, "json")?;
    if !card_path.is_file() {
        return Ok(Followup::NotApplicable);
    }
    let card = read_json(&card_path)?;
    quality::validate_control(&card)?;
    let pending_path = artifact(&project, "drafts", chapter, "json")?;
    let pending = pending_path
        .is_file()
        .then(|| read_json(&pending_path))
        .transpose()?;
    if pending
        .as_ref()
        .is_some_and(|draft| draft["requires_reprepare"] == true)
    {
        return Ok(Followup::Retry("Three native Writer repair attempts were exhausted. Materially revise the control card before drafting again; the preserved original cannot be replaced by another identical repair.".into()));
    }
    let raw = content.trim();
    if raw.is_empty()
        || serde_json::from_str::<Value>(raw).is_ok()
        || raw.starts_with("```")
        || Regex::new(r"(?i)<tool_call>\s*(?:<function=|[A-Za-z0-9_.-]+\s*<arg_key>)")?
            .is_match(raw)
    {
        return Ok(Followup::Retry("The prepared chapter needs complete plain prose, not metadata, JSON, or a textual tool wrapper. No chapter was committed from that reply; continue the same native Writer workflow.".into()));
    }
    let mut body = normalize_heading(raw, text(&card, "title"), chapter);
    let append_only = pending
        .as_ref()
        .is_some_and(|draft| draft["recovery_mode"] == "append_only");
    if append_only {
        body = merge_append(text(&pending.as_ref().unwrap()["data"], "content"), &body);
    }
    // Frozen Python's direct-prose detection floors are distinct from commit minima.
    let floor = if append_only { 80 } else { 500 };
    if length(&body) < floor {
        return Ok(Followup::Retry(if append_only {
            "The reply repeats the saved tail or is too short to submit. Continue only the first unseen scene beat after the preserved draft; the client will use data.append_content and rerun every native gate.".into()
        } else {
            "The prepared chapter reply is too short to submit as direct prose. Expand its actual actions and consequences, preserving the control card; the client will submit the full prose through the native gates.".into()
        }));
    }
    let key = if append_only {
        "append_content"
    } else {
        "content"
    };
    let data = serde_json::Map::from_iter([(key.into(), json!(body))]);
    let output_dir = project
        .parent()
        .ok_or("Writer project has no output directory.")?
        .strip_prefix(root)?;
    let output_dir = if output_dir.as_os_str().is_empty() {
        ".".into()
    } else {
        output_dir.to_string_lossy().replace('\\', "/")
    };
    Ok(Followup::Commit(
        json!({"action":"commit_chapter","novel_id":state["novel_id"],
        "chapter":chapter,"output_dir":output_dir,"data":data}),
    ))
}
