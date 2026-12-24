use super::*;
use uuid::Uuid;

const STATE: &str = "artifacts/atlas/atlas_state.json";

#[derive(Clone)]
pub(crate) struct ConfirmationRequest {
    /// Displayed by Host's user-owned structured question.
    pub(crate) question: String,
    /// Only `confirm_contract` can produce an approval.
    pub(crate) option_ids: Vec<String>,
    /// Binds the exact proposed contract and document baseline.
    pub(crate) contract_digest: String,
    /// Rejects an answer when Atlas state advanced while the question was open.
    pub(crate) expected_revision: u64,
    workspace: PathBuf,
}

pub(crate) struct ConfirmationApproval {
    question_id: String,
    run_id: String,
    session_id: String,
    selected_option_id: String,
    contract_digest: String,
    expected_revision: u64,
    workspace: PathBuf,
}

impl ConfirmationRequest {
    pub(crate) fn approve(
        self,
        question_id: String,
        run_id: String,
        session_id: String,
        selected_option_id: String,
    ) -> Result<ConfirmationApproval> {
        if question_id.trim().is_empty()
            || run_id.trim().is_empty()
            || session_id.trim().is_empty()
            || selected_option_id != "confirm_contract"
        {
            return Err(
                "Atlas confirmation requires the explicit contract option from its bound question."
                    .into(),
            );
        }
        Ok(ConfirmationApproval {
            question_id,
            run_id,
            session_id,
            selected_option_id,
            contract_digest: self.contract_digest,
            expected_revision: self.expected_revision,
            workspace: self.workspace,
        })
    }
}

fn defaults() -> Value {
    json!({"objective":"","delivery_mode":"full_delivery","complexity_tier":"tier3","contract_summary":"","user_requested_implementation":true,"contract_confirmed":false,"contract_confirmation":null,"confirmation_notes":"","master_document_path":"artifacts/Master Document.md","appendix_paths":[],"success_criteria":[],"constraints":[],"document_manifest":[],"slices":[],"verifications":[],"blockers":[],"checkpoints":[],"created_at":crate::session::now(),"updated_at":crate::session::now(),"last_action":"","final_report_path":"artifacts/atlas/final_delivery_report.md","native_revision":0})
}

const SLICE_STATUSES: &[&str] = &[
    "planned",
    "in_progress",
    "completed",
    "blocked",
    "cancelled",
];
const SLICE_LISTS: &[&str] = &[
    "document_paths",
    "implementation_targets",
    "verification_plan",
    "verification_results",
    "delivered_changes",
    "open_questions",
    "dependencies",
];

fn valid_contract_kind(state: &Value) -> bool {
    matches!(
        state["delivery_mode"].as_str(),
        Some("research_only" | "documentation_only" | "full_delivery" | "session_continuation")
    ) && matches!(
        state["complexity_tier"].as_str(),
        Some("tier1" | "tier2" | "tier3" | "tier4")
    )
}

// Older ledgers may omit fields. Only absent fields get defaults: malformed
// values must not turn into an empty plan, a closed blocker or revision zero.
fn valid_lists(item: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|key| {
        item.get(*key).is_none_or(|value| {
            value.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|s| s.as_str().is_some_and(|s| !s.trim().is_empty()))
            })
        })
    })
}

fn validate_records(state: &Value, key: &str, valid: impl Fn(&Value) -> bool) -> Result<()> {
    let records = state[key]
        .as_array()
        .ok_or_else(|| format!("Invalid Atlas {key}; original state was preserved."))?;
    for (index, item) in records.iter().enumerate() {
        if !item.is_object() || !valid(item) {
            return Err(
                format!("Invalid Atlas {key}[{index}]; original state was preserved.").into(),
            );
        }
    }
    Ok(())
}

fn load(root: &Path) -> Result<Value> {
    let path = safe_path(root, STATE)?;
    let mut state = defaults();
    if !path.is_file() {
        return Ok(state);
    }
    let mut saved = read_json(&path)?;
    state
        .as_object_mut()
        .unwrap()
        .append(saved.as_object_mut().unwrap());
    if !state["native_revision"].is_u64()
        || !state["user_requested_implementation"].is_boolean()
        || !state["contract_confirmed"].is_boolean()
        || !valid_contract_kind(&state)
        || !valid_lists(
            &state,
            &["appendix_paths", "success_criteria", "constraints"],
        )
    {
        return Err("Invalid Atlas contract or revision; original state was preserved.".into());
    }
    validate_records(&state, "slices", |item| {
        !text(item, "slice_id").is_empty()
            && !text(item, "title").is_empty()
            && item["status"]
                .as_str()
                .is_some_and(|s| SLICE_STATUSES.contains(&s))
            && valid_lists(item, SLICE_LISTS)
    })?;
    validate_records(&state, "blockers", |item| {
        !text(item, "blocker_id").is_empty()
            && matches!(item["status"].as_str(), Some("open" | "resolved"))
            && valid_lists(item, &["impacted_slices", "unblockers"])
    })?;
    validate_records(&state, "verifications", |item| {
        !text(item, "slice_id").is_empty()
            && !text(item, "summary").is_empty()
            && item["passed"].is_boolean()
            && valid_lists(item, &["evidence_paths"])
            && item.get("evidence_hashes").is_none_or(|hashes| {
                hashes
                    .as_object()
                    .is_some_and(|map| map.values().all(Value::is_string))
            })
    })?;
    validate_records(&state, "checkpoints", |item| {
        item["summary"].is_string() && valid_lists(item, &["open_risks", "updated_docs"])
    })?;
    validate_records(&state, "document_manifest", |item| {
        !text(item, "path").is_empty() && item["exists"].is_boolean()
    })?;
    Ok(state)
}

pub(super) fn guidance(root: &Path, configuration: &Value) -> Result<String> {
    let state = load(root)?;
    Ok(format!(
        "## Reverie-Atlas document-driven execution\nResearch before broad implementation. Inspect artifacts/atlas/resume_index.md and the persisted Atlas state when resuming. Maintain a master document, requirements/design/tasks and subsystem appendices with evidence, interfaces, dependencies, constraints, failures and verification. Record the user's actual confirmation using userInput; a model assertion is not authorization. Implement the next documented slice completely after scope is confirmed, update the ledger and documents after actual tests, and persist until the user's requested delivery is complete. Use atlas_delivery_orchestrator for contract, slices, verification, blockers, checkpoints and closure. Verification entries describe reported results; never fabricate their commands or evidence. Current Atlas configuration: {}\nCurrent persisted delivery state: {}",
        serde_json::to_string(&configuration["atlas_mode"])?,
        serde_json::to_string(&state)?
    ))
}

pub(super) fn definition() -> Value {
    let mut properties = serde_json::Map::from_iter([(
        "action".into(),
        json!({"type":"string","enum":["bootstrap_delivery","register_contract","plan_slices","record_slice","record_verification","record_blocker","resolve_blocker","sync_documents","checkpoint_delivery","assess_completion","prepare_final_report"]}),
    )]);
    for key in [
        "objective",
        "contract_summary",
        "delivery_mode",
        "complexity_tier",
        "master_document_path",
        "confirmation_notes",
        "slice_id",
        "title",
        "status",
        "document_anchor",
        "notes",
        "kind",
        "summary",
        "command",
        "blocker_id",
        "detail",
        "severity",
        "focus",
        "next_action",
        "report_path",
    ] {
        properties.insert(key.into(), json!({"type":"string"}));
    }
    for key in [
        "appendix_paths",
        "appendix_titles",
        "success_criteria",
        "constraints",
        "slice_titles",
        "document_paths",
        "implementation_targets",
        "verification_plan",
        "verification_results",
        "delivered_changes",
        "open_questions",
        "dependencies",
        "evidence_paths",
        "impacted_slices",
        "unblockers",
        "open_risks",
        "updated_docs",
    ] {
        properties.insert(
            key.into(),
            json!({"type":"array","items":{"type":"string"}}),
        );
    }
    for key in [
        "user_requested_implementation",
        "create_placeholders",
        "replace_existing_slices",
        "passed",
        "strict",
    ] {
        properties.insert(key.into(), json!({"type":"boolean"}));
    }
    json!({"type":"function","function":{"name":"atlas_delivery_orchestrator","description":"Persist the Atlas contract, document baseline, implementation slices, reported verification, blockers and handoff. Assess actual document identity before closure; incomplete work cannot be silently marked complete.","parameters":{"type":"object","properties":properties,"required":["action"]}}})
}

fn slice_id(state: &Value, args: &Value) -> Result<String> {
    let id = text(args, "slice_id");
    state["slices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            if id.is_empty() {
                item["title"] == text(args, "title")
            } else {
                item["slice_id"] == id
            }
        })
        .and_then(|item| item["slice_id"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| "Atlas slice was not found; plan it first.".into())
}

fn snapshots(root: &Path, state: &Value) -> Result<Vec<Value>> {
    let mut paths = vec![text(state, "master_document_path").to_owned()];
    paths.extend(strings(state, "appendix_paths")?);
    paths.into_iter().map(|relative| {
        let path = safe_path(root, &relative)?;
        if !path.is_file() { return Ok(json!({"path":relative,"exists":false,"nonempty":false})); }
        let bytes = read_bytes(&path, 16*1024*1024)?;
        let body = std::str::from_utf8(&bytes)?.trim_start_matches('\u{feff}');
        let nonempty = body.lines().any(|line| !line.trim().is_empty() && !line.trim().starts_with('#'));
        Ok(json!({"path":relative,"exists":true,"nonempty":nonempty,"sha256":digest(&bytes),"bytes":bytes.len(),"headings":body.lines().filter(|line|line.starts_with('#')).collect::<Vec<_>>()}))
    }).collect()
}

fn contract_fields(state: &Value) -> Value {
    json!({
        "objective":state["objective"],
        "contract_summary":state["contract_summary"],
        "delivery_mode":state["delivery_mode"],
        "complexity_tier":state["complexity_tier"],
        "master_document_path":state["master_document_path"],
        "appendix_paths":state["appendix_paths"],
        "success_criteria":state["success_criteria"],
        "constraints":state["constraints"],
        "user_requested_implementation":state["user_requested_implementation"]
    })
}

fn contract_fields_digest(state: &Value) -> Result<String> {
    Ok(digest(&serde_json::to_vec(&contract_fields(state))?))
}

fn contract_digest(
    root: &Path,
    state: &Value,
    create_placeholders: bool,
) -> Result<(String, Vec<Value>)> {
    let mut documents = snapshots(root, state)?;
    if create_placeholders {
        let placeholder = b"# Document\n\n";
        for document in &mut documents {
            if document["exists"] != true {
                document["exists"] = json!(true);
                document["nonempty"] = json!(false);
                document["sha256"] = json!(digest(placeholder));
                document["bytes"] = json!(placeholder.len());
                document["headings"] = json!(["# Document"]);
            }
        }
    }
    let canonical = json!({
        "contract":contract_fields(state),
        "document_baseline":documents,
        "create_placeholders":create_placeholders
    });
    Ok((digest(&serde_json::to_vec(&canonical)?), documents))
}

fn apply_contract(root: &Path, state: &mut Value, args: &Value) -> Result<()> {
    for key in [
        "objective",
        "contract_summary",
        "delivery_mode",
        "complexity_tier",
        "master_document_path",
        "confirmation_notes",
    ] {
        if args.get(key).is_some() {
            state[key] = json!(text(args, key));
        }
    }
    if text(state, "objective").is_empty() {
        return Err("Atlas objective is required.".into());
    }
    if !valid_contract_kind(state) {
        return Err("Invalid Atlas delivery mode or complexity tier.".into());
    }
    if let Some(value) = args.get("user_requested_implementation") {
        if !value.is_boolean() {
            return Err("Atlas user_requested_implementation must be an explicit boolean.".into());
        }
        state["user_requested_implementation"] = value.clone();
    }
    for key in ["appendix_paths", "success_criteria", "constraints"] {
        if args.get(key).is_some() {
            state[key] = json!(strings(args, key)?);
        }
    }
    if args.get("appendix_titles").is_some() && args.get("appendix_paths").is_none() {
        state["appendix_paths"] = json!(
            strings(args, "appendix_titles")?
                .iter()
                .enumerate()
                .map(|(i, title)| format!(
                    "artifacts/Appendix {} - {}.md",
                    i + 1,
                    title.replace(['/', '\\', ':'], "_")
                ))
                .collect::<Vec<_>>()
        );
    }
    safe_path(root, text(state, "master_document_path"))?;
    for path in strings(state, "appendix_paths")? {
        safe_path(root, &path)?;
    }
    Ok(())
}

pub(crate) fn confirmation_request(root: &Path, args: &Value) -> Result<ConfirmationRequest> {
    if text(args, "action") != "register_contract" {
        return Err("Atlas confirmation can only be requested for register_contract.".into());
    }
    let state = load(root)?;
    let expected_revision = state["native_revision"].as_u64().unwrap();
    let mut candidate = state;
    apply_contract(root, &mut candidate, args)?;
    let create_placeholders = args["create_placeholders"] == true;
    let (contract_digest, documents) = contract_digest(root, &candidate, create_placeholders)?;
    let question = format!(
        "Confirm this Atlas delivery contract? Objective: {}. Summary: {}. Delivery: {}. Complexity: {}. Implementation requested: {}. Master document: {}. Appendices: {}. Success criteria: {}. Constraints: {}. Document baseline: {}. Create missing placeholders: {}. Confirmation records the scope and document baseline; it does not grant tool permissions.",
        text(&candidate, "objective"),
        text(&candidate, "contract_summary"),
        text(&candidate, "delivery_mode"),
        text(&candidate, "complexity_tier"),
        candidate["user_requested_implementation"],
        text(&candidate, "master_document_path"),
        serde_json::to_string(&candidate["appendix_paths"])?,
        serde_json::to_string(&candidate["success_criteria"])?,
        serde_json::to_string(&candidate["constraints"])?,
        serde_json::to_string(&documents)?,
        create_placeholders,
    );
    Ok(ConfirmationRequest {
        question,
        option_ids: vec![
            "confirm_contract".into(),
            "revise_contract".into(),
            "cancel".into(),
        ],
        contract_digest,
        expected_revision,
        workspace: root.canonicalize()?,
    })
}

fn dependency<'a>(state: &'a Value, reference: &str) -> Result<&'a Value> {
    state["slices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slice| text(slice, "slice_id") == reference || text(slice, "title") == reference)
        .ok_or_else(|| {
            format!("Atlas dependency or impacted slice was not found: {reference}").into()
        })
}

fn ancestors<'a>(
    state: &'a Value,
    slice: &'a Value,
    visiting: &mut Vec<String>,
) -> Result<Vec<&'a Value>> {
    let id = text(slice, "slice_id");
    if visiting.iter().any(|prior| prior == id) {
        return Err(format!("Atlas slice dependency cycle includes {id}.").into());
    }
    visiting.push(id.into());
    let mut result = Vec::new();
    for reference in strings(slice, "dependencies")? {
        let parent = dependency(state, &reference)?;
        result.push(parent);
        result.extend(ancestors(state, parent, visiting)?);
    }
    visiting.pop();
    Ok(result)
}

fn validate_plan(root: &Path, state: &Value) -> Result<()> {
    for slice in state["slices"].as_array().unwrap() {
        ancestors(state, slice, &mut vec![])?;
        for path in strings(slice, "document_paths")? {
            safe_path(root, &path)?;
        }
    }
    for blocker in state["blockers"].as_array().unwrap() {
        for reference in strings(blocker, "impacted_slices")? {
            dependency(state, &reference)?;
        }
    }
    Ok(())
}

fn dependency_issues(state: &Value, slice: &Value) -> Result<Vec<String>> {
    let upstream = ancestors(state, slice, &mut vec![])?;
    let mut issues = upstream
        .iter()
        .filter(|parent| parent["status"] != "completed")
        .map(|parent| {
            format!(
                "Dependency {} is {}.",
                text(parent, "slice_id"),
                text(parent, "status")
            )
        })
        .collect::<Vec<_>>();
    for blocker in state["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|blocker| blocker["status"] == "open")
    {
        let impacted = strings(blocker, "impacted_slices")?;
        if impacted.is_empty()
            || impacted.iter().any(|reference| {
                std::iter::once(slice)
                    .chain(upstream.iter().copied())
                    .any(|parent| {
                        text(parent, "slice_id") == reference || text(parent, "title") == reference
                    })
            })
        {
            issues.push(format!(
                "Open blocker {} affects this slice or a dependency.",
                text(blocker, "blocker_id")
            ));
        }
    }
    issues.sort();
    issues.dedup();
    Ok(issues)
}

fn criteria_coverage(state: &Value) -> Result<Vec<Value>> {
    let mut evidence = vec![
        text(state, "objective").to_owned(),
        text(state, "contract_summary").to_owned(),
    ];
    for slice in state["slices"].as_array().unwrap() {
        if slice["status"] == "completed" {
            evidence.push(text(slice, "title").to_owned());
        }
        evidence.extend(strings(slice, "delivered_changes")?);
    }
    evidence.extend(
        state["verifications"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| text(item, "summary").to_owned()),
    );
    let completed = caseless::default_case_fold_str(&evidence.join(" "));
    Ok(strings(state, "success_criteria")?.into_iter().map(|criterion| {
        let folded = caseless::default_case_fold_str(&criterion);
        let matched = folded.split(|ch: char| !ch.is_alphanumeric() && ch != '_')
            .filter(|word| word.chars().count() > 3 && completed.contains(word)).collect::<Vec<_>>();
        json!({"criterion":criterion,"covered":!matched.is_empty() || completed.contains(&folded),"matched_words":matched})
    }).collect())
}

fn valid_confirmation(state: &Value) -> Result<bool> {
    let confirmation = &state["contract_confirmation"];
    Ok(state["contract_confirmed"] == true
        && confirmation.is_object()
        && !text(confirmation, "question_id").is_empty()
        && !text(confirmation, "run_id").is_empty()
        && !text(confirmation, "session_id").is_empty()
        && text(confirmation, "selected_option_id") == "confirm_contract"
        && !text(confirmation, "contract_digest").is_empty()
        && text(confirmation, "contract_fields_digest") == contract_fields_digest(state)?)
}

fn assess(root: &Path, state: &Value) -> Result<Value> {
    let documents = snapshots(root, state)?;
    let mut missing = Vec::new();
    if let Err(error) = validate_plan(root, state) {
        missing.push(error.to_string());
    } else {
        for slice in state["slices"].as_array().unwrap() {
            if ["in_progress", "completed"].contains(&text(slice, "status")) {
                for issue in dependency_issues(state, slice)? {
                    missing.push(format!("{}: {issue}", text(slice, "slice_id")));
                }
            }
            if slice["status"] == "cancelled" && text(slice, "notes").is_empty() {
                missing.push(format!(
                    "Cancelled slice {} needs its explicit justification.",
                    text(slice, "slice_id")
                ));
            }
        }
    }
    if text(state, "objective").is_empty() {
        missing.push("Atlas objective is missing.".to_owned());
    }
    if state["user_requested_implementation"] == true
        && state["delivery_mode"] == "full_delivery"
        && !valid_confirmation(state)?
    {
        missing.push("The user has not confirmed the document baseline.".into());
    }
    if documents.iter().any(|item| item["nonempty"] != true) {
        missing.push("Required documents are missing or contain only headings.".into());
    }
    let open = state["slices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| !["completed", "cancelled"].contains(&text(item, "status")))
        .cloned()
        .collect::<Vec<_>>();
    if state["user_requested_implementation"] == true {
        if !open.is_empty() {
            missing.push("Implementation slices remain unfinished.".into());
        }
        if !state["slices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["status"] == "completed")
        {
            missing.push("No implementation slice was completed.".into());
        }
        if state["verifications"].as_array().unwrap().is_empty() {
            missing.push("No reported verification was recorded.".into());
        }
    }
    if state["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["status"] == "open")
    {
        missing.push("Open blockers remain.".into());
    }
    if state["verifications"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["passed"] != true)
    {
        missing.push("Failed verification records remain.".into());
    }
    if state["success_criteria"].as_array().unwrap().is_empty() {
        missing.push("Success criteria are missing.".into());
    }
    let coverage = criteria_coverage(state)?;
    for criterion in coverage.iter().filter(|item| item["covered"] != true) {
        missing.push(format!(
            "Success criterion not covered: {}",
            text(criterion, "criterion")
        ));
    }
    if state["user_requested_implementation"] == true {
        for slice in state["slices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["status"] == "completed")
        {
            let verified = state["verifications"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["slice_id"] == slice["slice_id"] && item["passed"] == true);
            if !verified {
                missing.push(format!(
                    "Completed slice {} has no passing verification record.",
                    text(slice, "slice_id")
                ));
            }
            if strings(slice, "delivered_changes")?.is_empty() {
                missing.push(format!(
                    "Completed slice {} has no documented delivered changes.",
                    text(slice, "slice_id")
                ));
            }
        }
    }
    for verification in state["verifications"].as_array().unwrap() {
        if let Some(evidence) = verification["evidence_hashes"].as_object() {
            for (relative, identity) in evidence {
                let path = safe_path(root, relative)?;
                if !path.is_file()
                    || digest(&read_bytes(&path, 16 * 1024 * 1024)?)
                        != identity.as_str().unwrap_or("")
                {
                    missing.push(format!(
                        "Verification evidence changed or disappeared: {relative}"
                    ));
                }
            }
        }
    }
    Ok(
        json!({"ready":missing.is_empty(),"objective":state["objective"],"delivery_mode":state["delivery_mode"],"open_slices":open,"missing_conditions":missing,"document_manifest":documents,"criteria_coverage":coverage,"coverage_provenance":"text coverage heuristic over recorded contract and delivery content","verification_provenance":"reported workflow results, not independently rerun by this assessment"}),
    )
}

fn report_destination(root: &Path, state: &Value, requested: &str) -> Result<PathBuf> {
    let target: PathBuf = safe_path(root, requested)?.components().collect();
    let canonical_target = fs::canonicalize(&target).ok();
    let mut protected = [
        text(state, "master_document_path"),
        STATE,
        "artifacts/atlas/native.lock",
        "artifacts/atlas/delivery_tracker.md",
        "artifacts/task.md",
        "artifacts/atlas/resume_index.md",
        "artifacts/atlas/delivery_charter.md",
        "artifacts/atlas/document_manifest.json",
        "artifacts/atlas/document_manifest.md",
        "artifacts/atlas/handoff_summary.md",
    ]
    .map(str::to_owned)
    .to_vec();
    protected.extend(strings(state, "appendix_paths")?);
    for entry in state["verifications"].as_array().unwrap() {
        protected.extend(strings(entry, "evidence_paths")?);
        if let Some(hashes) = entry["evidence_hashes"].as_object() {
            protected.extend(hashes.keys().cloned());
        }
    }
    for relative in protected {
        let input: PathBuf = safe_path(root, &relative)?.components().collect();
        let names_match = target == input;
        #[cfg(windows)]
        let names_match = names_match
            || target.to_string_lossy().to_lowercase() == input.to_string_lossy().to_lowercase();
        let existing_alias = canonical_target.as_ref().is_some_and(|canonical| {
            fs::canonicalize(&input).is_ok_and(|resolved| resolved == *canonical)
        });
        if names_match || existing_alias {
            return Err(format!(
                "Atlas report destination conflicts with a protected document, evidence or workspace file: {relative}. Choose a separate report path."
            ).into());
        }
    }
    Ok(target)
}

fn render(root: &Path, state: &Value) -> Result<()> {
    let mut tracker = format!(
        "# Atlas Delivery Tracker\n\n{}\n\n",
        text(state, "objective")
    );
    for slice in state["slices"].as_array().unwrap() {
        tracker.push_str(&format!(
            "- [{}] {} — {} ({})\n",
            if slice["status"] == "completed" {
                "x"
            } else {
                " "
            },
            text(slice, "slice_id"),
            text(slice, "title"),
            text(slice, "status")
        ));
    }
    write_bytes(
        &safe_path(root, "artifacts/atlas/delivery_tracker.md")?,
        tracker.as_bytes(),
    )?;
    write_bytes(&safe_path(root, "artifacts/task.md")?, tracker.as_bytes())?;
    let resume = format!(
        "# Atlas Resume Index\n\nStart with [persisted delivery state](atlas_state.json), [tracker](delivery_tracker.md), [document manifest](document_manifest.json), and [handoff](handoff_summary.md).\n\nObjective: {}\nLast action: {}\n",
        text(state, "objective"),
        text(state, "last_action")
    );
    write_bytes(
        &safe_path(root, "artifacts/atlas/resume_index.md")?,
        resume.as_bytes(),
    )?;
    write_bytes(
        &safe_path(root, "artifacts/atlas/delivery_charter.md")?,
        format!(
            "# Atlas Delivery Charter\n\n{}\n\n{}\n\n## Success criteria\n{}\n",
            text(state, "objective"),
            text(state, "contract_summary"),
            strings(state, "success_criteria")?
                .iter()
                .map(|criterion| format!("- {criterion}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
        .as_bytes(),
    )?;
    Ok(())
}

pub(super) fn execute(args: &Value, root: &Path) -> Result<Value> {
    execute_inner(args, root, None, &|| false)
}

pub(crate) fn execute_confirmed(
    args: &Value,
    root: &Path,
    approval: &ConfirmationApproval,
    run_id: &str,
    session_id: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<Value> {
    if cancelled() {
        return Err("Atlas contract confirmation was cancelled before commit.".into());
    }
    if approval.run_id != run_id || approval.session_id != session_id {
        return Err("Atlas confirmation belongs to a different run or session.".into());
    }
    if approval.workspace != root.canonicalize()? {
        return Err("Atlas confirmation belongs to a different workspace.".into());
    }
    execute_inner(args, root, Some(approval), cancelled)
}

fn execute_inner(
    args: &Value,
    root: &Path,
    approval: Option<&ConfirmationApproval>,
    cancelled: &impl Fn() -> bool,
) -> Result<Value> {
    let action = text(args, "action");
    if approval.is_some() && action != "register_contract" {
        return Err("Atlas confirmation can only commit register_contract.".into());
    }
    if action == "assess_completion" {
        return object_result(assess(root, &load(root)?)?);
    }
    let _lock = lock(&safe_path(root, "artifacts/atlas/native.lock")?)?;
    if cancelled() {
        return Err("Atlas contract confirmation was cancelled before commit.".into());
    }
    let mut state = load(root)?;
    let starting_revision = state["native_revision"].as_u64().unwrap();
    // Reject overflow before an action writes a report, checkpoint or placeholder.
    let next_revision = starting_revision
        .checked_add(1)
        .ok_or("Atlas revision overflow.")?;
    match action {
        "bootstrap_delivery" | "register_contract" => {
            apply_contract(root, &mut state, args)?;
            if !valid_confirmation(&state)? {
                state["contract_confirmed"] = json!(false);
                state["contract_confirmation"] = Value::Null;
            }
            if let Some(approval) = approval {
                if approval.selected_option_id != "confirm_contract"
                    || approval.expected_revision != starting_revision
                {
                    return Err("Atlas confirmation option or state revision is stale.".into());
                }
                let create_placeholders = args["create_placeholders"] == true;
                let (actual_digest, document_baseline) =
                    contract_digest(root, &state, create_placeholders)?;
                if actual_digest != approval.contract_digest {
                    return Err("Atlas contract or document baseline changed while confirmation was pending.".into());
                }
                state["contract_confirmed"] = json!(true);
                state["contract_confirmation"] = json!({
                    "question_id":approval.question_id,
                    "run_id":approval.run_id,
                    "session_id":approval.session_id,
                    "selected_option_id":approval.selected_option_id,
                    "contract_digest":actual_digest,
                    "contract_fields_digest":contract_fields_digest(&state)?,
                    "document_baseline":document_baseline,
                    "confirmed_at":crate::session::now()
                });
            }
            if args["create_placeholders"] == true {
                for document in snapshots(root, &state)? {
                    if document["exists"] != true {
                        if cancelled() {
                            return Err(
                                "Atlas contract confirmation was cancelled before commit.".into()
                            );
                        }
                        write_bytes(
                            &safe_path(root, text(&document, "path"))?,
                            b"# Document\n\n",
                        )?;
                    }
                }
            }
        }
        "plan_slices" => {
            let titles = strings(args, "slice_titles")?;
            if titles.is_empty() {
                return Err("Atlas slice_titles are required.".into());
            }
            if args["replace_existing_slices"] == true
                && state["slices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["status"] != "planned")
            {
                return Err(
                    "Cannot replace an Atlas plan that already contains execution state.".into(),
                );
            }
            if args["replace_existing_slices"] == true {
                state["slices"] = json!([]);
            }
            for title in titles {
                if state["slices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["title"] == title)
                {
                    continue;
                }
                let number = state["slices"].as_array().unwrap().len() + 1;
                state["slices"].as_array_mut().unwrap().push(json!({"slice_id":format!("slice-{number:03}"),"title":title,"status":"planned","document_paths":[],"implementation_targets":[],"verification_plan":[],"verification_results":[],"delivered_changes":[],"open_questions":[],"dependencies":[],"created_at":crate::session::now(),"updated_at":crate::session::now()}));
            }
        }
        "record_slice" => {
            let id = slice_id(&state, args)?;
            let slice = state["slices"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|item| item["slice_id"] == id)
                .unwrap();
            if args.get("status").is_some() {
                let status = text(args, "status");
                if !SLICE_STATUSES.contains(&status) {
                    return Err("Invalid Atlas slice status.".into());
                }
                slice["status"] = json!(status);
            }
            for key in ["document_anchor", "notes"] {
                if args.get(key).is_some() {
                    slice[key] = json!(text(args, key));
                }
            }
            for &key in SLICE_LISTS {
                if args.get(key).is_some() {
                    slice[key] = json!(strings(args, key)?);
                }
            }
            slice["updated_at"] = json!(crate::session::now());
            validate_plan(root, &state)?;
            let slice = dependency(&state, &id)?;
            if ["in_progress", "completed"].contains(&text(slice, "status")) {
                let issues = dependency_issues(&state, slice)?;
                if !issues.is_empty() {
                    return Err(format!("Atlas slice {id} is blocked: {}", issues.join(" ")).into());
                }
            }
        }
        "record_verification" => {
            let id = slice_id(&state, args)?;
            if text(args, "summary").is_empty() || !args["passed"].is_boolean() {
                return Err("Verification requires summary and an explicit passed boolean.".into());
            }
            let mut evidence = serde_json::Map::new();
            for relative in strings(args, "evidence_paths")? {
                let bytes = read_bytes(&safe_path(root, &relative)?, 16 * 1024 * 1024)?;
                evidence.insert(relative, json!(digest(&bytes)));
            }
            state["verifications"].as_array_mut().unwrap().push(json!({"verification_id":Uuid::new_v4().simple().to_string(),"slice_id":id,"kind":text(args,"kind"),"summary":text(args,"summary"),"command":text(args,"command"),"passed":args["passed"],"evidence_paths":strings(args,"evidence_paths")?,"evidence_hashes":evidence,"recorded_at":crate::session::now()}));
        }
        "record_blocker" => {
            if text(args, "title").is_empty() {
                return Err("Atlas blocker title is required.".into());
            }
            let severity = match text(args, "severity").to_ascii_lowercase().as_str() {
                "low" => "low",
                "medium" => "medium",
                "high" => "high",
                "critical" => "critical",
                _ => "medium",
            };
            state["blockers"].as_array_mut().unwrap().push(json!({"blocker_id":format!("blocker-{}",Uuid::new_v4().simple()),"title":text(args,"title"),"detail":text(args,"detail"),"severity":severity,"status":"open","impacted_slices":strings(args,"impacted_slices")?,"unblockers":strings(args,"unblockers")?,"created_at":crate::session::now()}));
            validate_plan(root, &state)?;
        }
        "resolve_blocker" => {
            let blocker = state["blockers"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|item| item["blocker_id"] == text(args, "blocker_id"))
                .ok_or("Atlas blocker was not found.")?;
            blocker["status"] = json!("resolved");
            blocker["notes"] = json!(text(args, "notes"));
            blocker["resolved_at"] = json!(crate::session::now());
        }
        "sync_documents" => {
            state["document_manifest"] = json!(snapshots(root, &state)?);
            write_json(
                &safe_path(root, "artifacts/atlas/document_manifest.json")?,
                &state["document_manifest"],
            )?;
            write_bytes(
                &safe_path(root, "artifacts/atlas/document_manifest.md")?,
                format!(
                    "# Atlas Document Manifest\n\n{}\n",
                    serde_json::to_string_pretty(&state["document_manifest"])?
                )
                .as_bytes(),
            )?;
        }
        "checkpoint_delivery" => {
            let packet = json!({"focus":text(args,"focus"),"summary":text(args,"summary"),"next_action":text(args,"next_action"),"open_risks":strings(args,"open_risks")?,"updated_docs":strings(args,"updated_docs")?,"recorded_at":crate::session::now()});
            state["checkpoints"]
                .as_array_mut()
                .unwrap()
                .push(packet.clone());
            write_bytes(
                &safe_path(root, "artifacts/atlas/handoff_summary.md")?,
                format!(
                    "# Atlas Handoff\n\n{}\n",
                    serde_json::to_string_pretty(&packet)?
                )
                .as_bytes(),
            )?;
        }
        "prepare_final_report" => {
            let report = if text(args, "report_path").is_empty() {
                text(&state, "final_report_path")
            } else {
                text(args, "report_path")
            };
            let destination = report_destination(root, &state, report)?;
            let assessment = assess(root, &state)?;
            if args["strict"] != false && assessment["ready"] != true {
                return Err(format!(
                    "Atlas completion gates remain: {}",
                    assessment["missing_conditions"]
                )
                .into());
            }
            write_bytes(
                &destination,
                format!(
                    "# Atlas Delivery Report\n\n{}\n\n{}\n",
                    text(&state, "objective"),
                    serde_json::to_string_pretty(&assessment)?
                )
                .as_bytes(),
            )?;
            state["final_report_path"] = json!(report);
            state["last_assessment"] = assessment;
        }
        _ => return Err("Unknown Atlas action.".into()),
    }
    state["updated_at"] = json!(crate::session::now());
    state["last_action"] = json!(action);
    state["native_revision"] = json!(next_revision);
    if cancelled() {
        return Err("Atlas contract confirmation was cancelled before commit.".into());
    }
    render(root, &state)?;
    write_json(&safe_path(root, STATE)?, &state)?;
    object_result(json!({"state":state,"state_path":STATE}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_persisted_atlas_records_fail_without_rewriting_originals() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let master = p.join("artifacts/Master Document.md");
        write_bytes(&master, "# 原始研究 😀\r\n\r\n  保留资料  \r\n".as_bytes()).unwrap();
        let original = fs::read(&master).unwrap();
        for state in [
            json!({"slices":[null]}),
            json!({"slices":[{"slice_id":"slice-001","title":"First","status":"unknown"}]}),
            json!({"slices":[{"slice_id":"slice-001","title":"First","status":"planned","dependencies":[false]}]}),
            json!({"blockers":[{"blocker_id":"b1","status":"unknown"}]}),
            json!({"verifications":[false]}),
            json!({"checkpoints":["lost"]}),
            json!({"document_manifest":{}}),
            json!({"native_revision":-1}),
            json!({"native_revision":"3"}),
        ] {
            let bytes = serde_json::to_vec_pretty(&state).unwrap();
            write_bytes(&p.join(STATE), &bytes).unwrap();
            assert!(guidance(p, &json!({})).is_err(), "{state}");
            assert!(
                execute(
                    &json!({"action":"checkpoint_delivery","summary":"Resume"}),
                    p
                )
                .is_err(),
                "{state}"
            );
            assert_eq!(fs::read(p.join(STATE)).unwrap(), bytes);
            assert_eq!(fs::read(&master).unwrap(), original);
        }
    }

    #[test]
    fn exhausted_revision_cannot_replace_a_saved_handoff() {
        let root = tempfile::tempdir().unwrap();
        let handoff = root.path().join("artifacts/atlas/handoff_summary.md");
        let state = json!({"native_revision":u64::MAX});
        write_json(&root.path().join(STATE), &state).unwrap();
        write_bytes(&handoff, b"original handoff").unwrap();
        let result = execute(
            &json!({"action":"checkpoint_delivery","summary":"replacement"}),
            root.path(),
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("revision overflow")
        );
        assert_eq!(fs::read(handoff).unwrap(), b"original handoff");
        assert_eq!(read_json(&root.path().join(STATE)).unwrap(), state);
    }

    #[test]
    fn legacy_partial_atlas_state_keeps_unknown_fields_and_defaults() {
        let root = tempfile::tempdir().unwrap();
        let state = json!({
            "objective":"旧交付 😀",
            "slices":[{"slice_id":"slice-001","title":"原计划","status":"planned"}],
            "verifications":[{"slice_id":"slice-001","verification_id":"v1","summary":"旧记录","passed":true,"evidence_paths":["一.txt"]}],
            "document_manifest":[{"path":"一.txt","exists":true,"role":"appendix","sections":[]}],
            "checkpoints":[{"checkpoint_id":"c1","summary":"原进度","open_risks":[]}],
            "legacy_metadata":{"原件":true}
        });
        let bytes = serde_json::to_vec(&state).unwrap();
        write_bytes(&root.path().join(STATE), &bytes).unwrap();
        let loaded = load(root.path()).unwrap();
        assert_eq!(loaded["native_revision"], 0);
        assert_eq!(loaded["slices"], state["slices"]);
        assert_eq!(fs::read(root.path().join(STATE)).unwrap(), bytes);
        execute(
            &json!({"action":"checkpoint_delivery","summary":"Explicit legacy resume"}),
            root.path(),
        )
        .unwrap();
        let resumed = load(root.path()).unwrap();
        assert_eq!(resumed["native_revision"], 1);
        assert_eq!(resumed["legacy_metadata"], state["legacy_metadata"]);
        assert_eq!(resumed["slices"], state["slices"]);
        assert_eq!(resumed["verifications"], state["verifications"]);
        assert_eq!(resumed["document_manifest"], state["document_manifest"]);
        assert_eq!(resumed["checkpoints"][0], state["checkpoints"][0]);
    }

    #[test]
    fn slice_dependencies_and_open_blockers_prevent_premature_execution() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        execute(
            &json!({"action":"bootstrap_delivery","objective":"Verified dependency delivery"}),
            p,
        )
        .unwrap();
        execute(
            &json!({"action":"plan_slices","slice_titles":["Research","Implement","Verify"]}),
            p,
        )
        .unwrap();
        execute(
            &json!({"action":"record_slice","slice_id":"slice-002","dependencies":["slice-001"]}),
            p,
        )
        .unwrap();
        execute(
            &json!({"action":"record_slice","slice_id":"slice-003","dependencies":["Implement"]}),
            p,
        )
        .unwrap();
        let before = fs::read(safe_path(p, STATE).unwrap()).unwrap();
        assert!(
            execute(
                &json!({"action":"record_slice","slice_id":"slice-002","status":"completed"}),
                p
            )
            .is_err()
        );
        assert_eq!(fs::read(safe_path(p, STATE).unwrap()).unwrap(), before);
        execute(
            &json!({"action":"record_slice","slice_id":"slice-001","status":"completed"}),
            p,
        )
        .unwrap();
        execute(
            &json!({"action":"record_slice","slice_id":"slice-002","status":"completed"}),
            p,
        )
        .unwrap();
        let blocked = execute(&json!({"action":"record_blocker","title":"Source unavailable","impacted_slices":["slice-001"]}), p).unwrap();
        let blocker_id = blocked["data"]["state"]["blockers"][0]["blocker_id"].clone();
        assert!(
            execute(
                &json!({"action":"record_slice","slice_id":"slice-003","status":"in_progress"}),
                p
            )
            .is_err()
        );
        execute(&json!({"action":"resolve_blocker","blocker_id":blocker_id,"notes":"Original source restored and inspected."}), p).unwrap();
        execute(
            &json!({"action":"record_slice","slice_id":"slice-003","status":"in_progress"}),
            p,
        )
        .unwrap();
    }

    #[test]
    fn invalid_dependency_graph_and_escaped_document_paths_preserve_state() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        execute(
            &json!({"action":"bootstrap_delivery","objective":"Validate dependency identities"}),
            p,
        )
        .unwrap();
        execute(
            &json!({"action":"plan_slices","slice_titles":["First","Second"]}),
            p,
        )
        .unwrap();
        for args in [
            json!({"action":"record_slice","slice_id":"slice-001","dependencies":["missing"]}),
            json!({"action":"record_slice","slice_id":"slice-001","dependencies":["First"]}),
            json!({"action":"record_slice","slice_id":"slice-001","document_paths":["../escape.md"]}),
            json!({"action":"record_blocker","title":"Unknown target","impacted_slices":["missing"]}),
        ] {
            let before = fs::read(safe_path(p, STATE).unwrap()).unwrap();
            assert!(execute(&args, p).is_err(), "{args}");
            assert_eq!(fs::read(safe_path(p, STATE).unwrap()).unwrap(), before);
        }
        execute(
            &json!({"action":"record_slice","slice_id":"slice-002","dependencies":["slice-001"]}),
            p,
        )
        .unwrap();
        let before = fs::read(safe_path(p, STATE).unwrap()).unwrap();
        assert!(execute(&json!({"action":"record_slice","slice_id":"slice-001","dependencies":["slice-002"]}), p).is_err());
        assert_eq!(fs::read(safe_path(p, STATE).unwrap()).unwrap(), before);
    }

    #[test]
    fn atlas_validates_blocker_severity_and_per_slice_completion_evidence() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        write_bytes(
            &safe_path(p, "artifacts/Master Document.md").unwrap(),
            b"# Scope\n\nConfirmed shared implementation evidence.\n",
        )
        .unwrap();
        execute(&json!({"action":"bootstrap_delivery","objective":"Implement two verified slices","contract_summary":"shared implementation evidence","delivery_mode":"documentation_only","user_requested_implementation":true,"contract_confirmed":true,"success_criteria":["shared implementation evidence"]}),p).unwrap();
        execute(
            &json!({"action":"plan_slices","slice_titles":["First","Second"]}),
            p,
        )
        .unwrap();
        execute(&json!({"action":"record_slice","slice_id":"slice-001","status":"completed","delivered_changes":["shared implementation evidence"]}),p).unwrap();
        execute(&json!({"action":"record_slice","slice_id":"slice-002","status":"completed","delivered_changes":["shared implementation evidence"]}),p).unwrap();
        write_bytes(
            &safe_path(p, "proof.txt").unwrap(),
            b"Verified first slice only\n",
        )
        .unwrap();
        execute(&json!({"action":"record_verification","slice_id":"slice-001","summary":"First slice verified","passed":true,"evidence_paths":["proof.txt"]}),p).unwrap();
        let assessment = assess(p, &load(p).unwrap()).unwrap();
        assert_eq!(
            assessment["ready"], false,
            "A passing result for one slice cannot certify every completed slice."
        );
        assert!(
            assessment["missing_conditions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item.as_str().unwrap().contains("slice-002"))
        );
        execute(&json!({"action":"record_verification","slice_id":"slice-002","summary":"Second slice verified","passed":true,"evidence_paths":["proof.txt"]}),p).unwrap();
        assert_eq!(assess(p, &load(p).unwrap()).unwrap()["ready"], true);
        let result=execute(&json!({"action":"record_blocker","title":"Invalid severity","severity":"catastrophic"}),p).unwrap();
        assert_eq!(result["data"]["state"]["blockers"][0]["severity"], "medium");
    }

    #[test]
    fn model_filled_contract_confirmation_does_not_record_user_confirmation() {
        let root = tempfile::tempdir().unwrap();
        execute(
            &json!({
                "action":"register_contract",
                "objective":"Documented scope",
                "contract_summary":"Explicit requirement and delivery boundary",
                "delivery_mode":"full_delivery",
                "complexity_tier":"tier2",
                "contract_confirmed":true
            }),
            root.path(),
        )
        .unwrap();

        assert_eq!(load(root.path()).unwrap()["contract_confirmed"], false);
    }

    #[test]
    fn atlas_confirmation_request_is_a_read_only_plan() {
        let root = tempfile::tempdir().unwrap();
        let args = json!({
            "action":"register_contract",
            "objective":"A documented task",
            "contract_summary":"Bounded scope",
            "delivery_mode":"documentation_only",
            "complexity_tier":"tier1"
        });
        let request = confirmation_request(root.path(), &args).unwrap();
        assert!(!root.path().join("artifacts").exists());
        assert!(request.expected_revision == 0);
        assert!(request.question.contains("Bounded scope"));
        assert!(request.question.contains("tier1"));
    }

    #[test]
    fn unchanged_contract_keeps_its_existing_user_confirmation() {
        let root = tempfile::tempdir().unwrap();
        let args = json!({"action":"register_contract","objective":"Keep the approved scope","contract_summary":"Reviewed delivery"});
        let approval = confirmation_request(root.path(), &args)
            .unwrap()
            .approve(
                "question".into(),
                "run".into(),
                "session".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        execute_confirmed(&args, root.path(), &approval, "run", "session", &|| false).unwrap();
        let provenance = load(root.path()).unwrap()["contract_confirmation"].clone();
        execute(&args, root.path()).unwrap();
        let state = load(root.path()).unwrap();
        assert!(valid_confirmation(&state).unwrap());
        assert_eq!(state["contract_confirmation"], provenance);
        execute(
            &json!({"action":"register_contract","contract_summary":"A different scope"}),
            root.path(),
        )
        .unwrap();
        let state = load(root.path()).unwrap();
        assert!(!valid_confirmation(&state).unwrap());
        assert_eq!(state["contract_confirmation"], Value::Null);
    }

    #[test]
    fn confirmation_cancelled_while_waiting_for_state_lock_preserves_originals() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        };
        let root = tempfile::tempdir().unwrap();
        execute(
            &json!({"action":"bootstrap_delivery","objective":"Original scope"}),
            root.path(),
        )
        .unwrap();
        let before = fs::read(root.path().join(STATE)).unwrap();
        let args = json!({"action":"register_contract","objective":"Proposed scope","master_document_path":"pending.md","create_placeholders":true});
        let approval = confirmation_request(root.path(), &args)
            .unwrap()
            .approve(
                "question".into(),
                "run".into(),
                "session".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        let guard = lock(&root.path().join("artifacts/atlas/native.lock")).unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let worker_root = root.path().to_path_buf();
        let (sender, receiver) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            execute_confirmed(&args, &worker_root, &approval, "run", "session", &|| {
                let value = worker_cancelled.load(Ordering::SeqCst);
                sender.send(()).unwrap();
                value
            })
        });
        receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        cancelled.store(true, Ordering::SeqCst);
        drop(guard);
        assert!(worker.join().unwrap().is_err());
        assert_eq!(fs::read(root.path().join(STATE)).unwrap(), before);
        assert!(!root.path().join("pending.md").exists());
    }

    #[test]
    fn pending_confirmation_cannot_be_submitted_in_another_workspace() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let args = json!({"action":"register_contract","objective":"Bound to this workspace"});
        let approval = confirmation_request(root.path(), &args)
            .unwrap()
            .approve(
                "question".into(),
                "run".into(),
                "session".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        assert!(
            execute_confirmed(&args, other.path(), &approval, "run", "session", &|| false).is_err()
        );
        assert!(!other.path().join(STATE).exists());
    }

    #[test]
    fn only_a_fresh_explicit_host_bound_option_records_contract_confirmation() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        fs::create_dir_all(p.join("artifacts")).unwrap();
        fs::write(
            p.join("artifacts/Master Document.md"),
            "# Contract\n\nOriginal baseline.\n",
        )
        .unwrap();
        let args = json!({
            "action":"register_contract",
            "objective":"Bounded Atlas task",
            "contract_summary":"Research, document and verify this defined scope.",
            "delivery_mode":"full_delivery",
            "complexity_tier":"tier2",
            "master_document_path":"artifacts/Master Document.md",
            "appendix_paths":[],
            "success_criteria":["Verified outcome"],
            "constraints":["Preserve unrelated files"],
            "user_requested_implementation":true,
            "contract_confirmed":true
        });
        let request = confirmation_request(p, &args).unwrap();
        assert_eq!(
            request.option_ids,
            ["confirm_contract", "revise_contract", "cancel"]
        );
        assert!(request.question.contains("does not grant tool permissions"));
        assert!(
            request
                .clone()
                .approve(
                    "question-1".into(),
                    "run-1".into(),
                    "session-1".into(),
                    "custom answer".into(),
                )
                .is_err()
        );
        let approval = request
            .approve(
                "question-2".into(),
                "run-1".into(),
                "session-1".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        execute_confirmed(&args, p, &approval, "run-1", "session-1", &|| false).unwrap();
        let state = load(p).unwrap();
        assert_eq!(state["contract_confirmed"], true);
        assert_eq!(state["contract_confirmation"]["question_id"], "question-2");
        assert_eq!(
            state["contract_confirmation"]["selected_option_id"],
            "confirm_contract"
        );
        assert!(valid_confirmation(&state).unwrap());

        let before = fs::read(safe_path(p, STATE).unwrap()).unwrap();
        fs::write(
            p.join("artifacts/Master Document.md"),
            "# Contract\n\nChanged while a confirmation was pending.\n",
        )
        .unwrap();
        let request = confirmation_request(p, &args).unwrap();
        let approval = request
            .approve(
                "question-3".into(),
                "run-2".into(),
                "session-2".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        let updated = json!({"action":"register_contract","objective":"Bounded Atlas task","contract_summary":"Changed contract"});
        assert!(
            execute_confirmed(&updated, p, &approval, "run-2", "session-2", &|| false).is_err()
        );
        assert_eq!(fs::read(safe_path(p, STATE).unwrap()).unwrap(), before);

        let request = confirmation_request(p, &args).unwrap();
        let approval = request
            .approve(
                "question-4".into(),
                "run-3".into(),
                "session-3".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        assert!(
            execute_confirmed(&args, p, &approval, "other-run", "session-3", &|| false).is_err()
        );
        assert!(execute_confirmed(&args, p, &approval, "run-3", "session-3", &|| true).is_err());

        let stale_root = tempfile::tempdir().unwrap();
        let stale_args = json!({
            "action":"register_contract",
            "objective":"Revision-bound request",
            "delivery_mode":"documentation_only",
            "complexity_tier":"tier1"
        });
        let stale_request = confirmation_request(stale_root.path(), &stale_args).unwrap();
        let stale_approval = stale_request
            .approve(
                "question-revision".into(),
                "run-revision".into(),
                "session-revision".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        execute(
            &json!({"action":"bootstrap_delivery","objective":"Another state change","delivery_mode":"documentation_only"}),
            stale_root.path(),
        )
        .unwrap();
        let before = fs::read(safe_path(stale_root.path(), STATE).unwrap()).unwrap();
        assert!(
            execute_confirmed(
                &stale_args,
                stale_root.path(),
                &stale_approval,
                "run-revision",
                "session-revision",
                &|| false
            )
            .is_err()
        );
        assert_eq!(
            fs::read(safe_path(stale_root.path(), STATE).unwrap()).unwrap(),
            before
        );
    }

    #[test]
    fn completion_checks_criterion_coverage_and_explicit_implementation_intent() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        fs::create_dir(p.join("artifacts")).unwrap();
        fs::write(
            p.join("artifacts/Master Document.md"),
            "# Contract\n\nInspect exact original documents.\n",
        )
        .unwrap();
        execute(&json!({"action":"bootstrap_delivery","objective":"Audit original documents","delivery_mode":"documentation_only","user_requested_implementation":false,"success_criteria":["Independent unrelated capability", "Straße"]}), p).unwrap();
        let incomplete = assess(p, &load(p).unwrap()).unwrap();
        assert_eq!(incomplete["ready"], false);
        assert!(
            incomplete["criteria_coverage"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["covered"] == false)
        );
        execute(&json!({"action":"register_contract","contract_summary":"Independent unrelated capability recorded with STRASSE"}), p).unwrap();
        let complete = assess(p, &load(p).unwrap()).unwrap();
        assert_eq!(complete["ready"], true);
        assert_eq!(
            complete["criteria_coverage"][1]["matched_words"],
            json!(["strasse"])
        );
        execute(
            &json!({"action":"register_contract","user_requested_implementation":true}),
            p,
        )
        .unwrap();
        let incomplete = assess(p, &load(p).unwrap()).unwrap();
        assert_eq!(incomplete["ready"], false);
        assert!(
            incomplete["missing_conditions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item.as_str().unwrap().contains("No implementation slice"))
        );
    }

    #[test]
    fn atlas_report_does_not_replace_registered_originals_or_its_state() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        let master = "sources/图书馆.md";
        let appendix = "sources/附录.md";
        let evidence = "sources/读回.txt";
        let sources = [
            (master, "\u{feff}# 台账\r\n\r\n封存原文 😀\r\n"),
            (appendix, "# 附录\r\n\r\n已有原件\r\n"),
            (evidence, "独立记录\r\n"),
        ];
        for (path, original) in sources {
            write_bytes(&p.join(path), original.as_bytes()).unwrap();
        }
        execute(
            &json!({"action":"bootstrap_delivery","objective":"Preserve archived records",
            "delivery_mode":"research_only","user_requested_implementation":false,
            "master_document_path":master,"appendix_paths":[appendix],
            "success_criteria":["Preserve archived records"]}),
            p,
        )
        .unwrap();
        execute(
            &json!({"action":"plan_slices","slice_titles":["Inspect originals"]}),
            p,
        )
        .unwrap();
        execute(&json!({"action":"record_verification","slice_id":"slice-001","summary":"Preserve archived records","passed":true,"evidence_paths":[evidence]}), p).unwrap();
        let saved = fs::read(p.join(STATE)).unwrap();
        let mut conflicts = vec![
            master.to_owned(),
            appendix.into(),
            evidence.into(),
            STATE.into(),
            "artifacts/atlas/delivery_tracker.md".into(),
            "sources/./图书馆.md".into(),
        ];
        conflicts.push(p.join(master).to_str().unwrap().to_owned());
        #[cfg(windows)]
        conflicts.push(r"SOURCES\图书馆.MD".into());
        for (index, path) in conflicts.iter().enumerate() {
            let error = execute(
                &json!({"action":"prepare_final_report","strict":index % 2 == 0,
                "report_path":path}),
                p,
            )
            .unwrap_err();
            assert!(error.to_string().contains("protected"), "{error}");
            assert_eq!(fs::read(p.join(STATE)).unwrap(), saved);
            for (path, original) in sources {
                assert_eq!(fs::read(p.join(path)).unwrap(), original.as_bytes());
            }
        }
        let export = json!({"action":"prepare_final_report","report_path":"delivery/resume.md"});
        execute(&export, p).unwrap();
        let report = fs::read(p.join("delivery/resume.md")).unwrap();
        execute(&export, p).unwrap();
        assert_eq!(fs::read(p.join("delivery/resume.md")).unwrap(), report);
        for (path, original) in sources {
            assert_eq!(fs::read(p.join(path)).unwrap(), original.as_bytes());
        }
    }

    #[test]
    fn atlas_resumes_and_rejects_missing_or_changed_evidence() {
        let root = tempfile::tempdir().unwrap();
        let p = root.path();
        execute(&json!({"action":"bootstrap_delivery","objective":"Implement a bounded feature","success_criteria":["Real verification"],"user_requested_implementation":true,"create_placeholders":true}),p).unwrap();
        let register = json!({"action":"register_contract","objective":"Implement a bounded feature","contract_summary":"Implement and verify the bounded feature.","delivery_mode":"full_delivery","complexity_tier":"tier2","success_criteria":["Real verification"],"user_requested_implementation":true});
        let request = confirmation_request(p, &register).unwrap();
        let approval = request
            .approve(
                "question-atlas-resume".into(),
                "run-atlas-resume".into(),
                "session-atlas-resume".into(),
                "confirm_contract".into(),
            )
            .unwrap();
        execute_confirmed(
            &register,
            p,
            &approval,
            "run-atlas-resume",
            "session-atlas-resume",
            &|| false,
        )
        .unwrap();
        execute(
            &json!({"action":"plan_slices","slice_titles":["Implementation"]}),
            p,
        )
        .unwrap();
        assert!(
            !assess(p, &load(p).unwrap()).unwrap()["ready"]
                .as_bool()
                .unwrap()
        );
        write_bytes(
            &safe_path(p, "artifacts/Master Document.md").unwrap(),
            b"# Design\n\nActual document body\n",
        )
        .unwrap();
        write_bytes(
            &safe_path(p, "artifacts/proof.json").unwrap(),
            b"{\"passed\":true}\n",
        )
        .unwrap();
        execute(&json!({"action":"record_slice","slice_id":"slice-001","status":"completed","delivered_changes":["Implemented feature"]}),p).unwrap();
        execute(&json!({"action":"record_verification","slice_id":"slice-001","summary":"Checked real behavior","passed":true,"evidence_paths":["artifacts/proof.json"]}),p).unwrap();
        assert_eq!(assess(p, &load(p).unwrap()).unwrap()["ready"], true);
        write_bytes(&safe_path(p, "artifacts/proof.json").unwrap(), b"changed").unwrap();
        assert_eq!(assess(p, &load(p).unwrap()).unwrap()["ready"], false);
        assert!(execute(&json!({"action":"prepare_final_report"}), p).is_err());
        let state_path = safe_path(p, STATE).unwrap();
        fs::write(&state_path, b"invalid").unwrap();
        assert!(load(p).is_err());
        assert_eq!(fs::read(state_path).unwrap(), b"invalid");
    }
}
