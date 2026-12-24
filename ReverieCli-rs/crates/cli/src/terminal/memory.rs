use super::{PanelKind, Tui, input::Input};
use reverie_core::Result;
use reverie_protocol::Reply;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Default)]
pub(super) struct MemoryUiState {
    snapshot: Option<Value>,
    plan: Option<Value>,
}

pub(super) fn permits_pending_control(text: &str) -> bool {
    let mut args = text.split_whitespace();
    matches!(
        (args.next(), args.next(), args.next(), args.next()),
        (Some("/context"), Some("stop" | "cancel"), None, None)
            | (Some("/context"), Some("memory"), Some("help"), None)
    )
}

fn same_project(memory: &Value, project: &Path) -> bool {
    memory["project_root"].as_str().map(Path::new) == Some(project)
}

fn item_review(memory: &Value, project: &Path, id: &str, active_only: bool) -> Result<Value> {
    if !same_project(memory, project) || memory["native_available"] != true {
        return Err("Read the current project's native Memory store first.".into());
    }
    let revision = memory["snapshot"]["native_revision"]
        .as_u64()
        .ok_or("Read a valid native Memory revision first.")?;
    let mut matches = memory["snapshot"]["native_items"]
        .as_array()
        .ok_or("Read the native Memory snapshot again.")?
        .iter()
        .filter(|item| item["id"].as_str() == Some(id));
    let item = matches
        .next()
        .ok_or("The record is not in the inspected raw snapshot; read Memory again.")?;
    if id.trim().is_empty() || matches.next().is_some() {
        return Err("The native Memory id is missing or ambiguous; read Memory again.".into());
    }
    if active_only
        && (item["status"] != "active"
            || !item["content"].is_string()
            || !item["tags"]
                .as_array()
                .is_some_and(|tags| tags.iter().all(Value::is_string)))
    {
        return Err(
            "Only an active native record with readable content/tags can be corrected.".into(),
        );
    }
    Ok(
        json!({"projectRoot":project,"memoryId":id,"expectedNativeRevision":revision,"original":item}),
    )
}

fn correction_review(original: Value, text: &str) -> Result<Value> {
    let input: Value = serde_json::from_str(text)?;
    let fields = input
        .as_object()
        .ok_or("Supply a JSON object with content and tags only.")?;
    if fields.len() != 2
        || !fields.get("content").is_some_and(Value::is_string)
        || !fields
            .get("tags")
            .and_then(Value::as_array)
            .is_some_and(|tags| tags.iter().all(Value::is_string))
    {
        return Err(
            "Supply content as a string and tags as a string array; no other fields.".into(),
        );
    }
    Ok(json!({"action":"correctMemory","payload":{
        "projectRoot":original["projectRoot"],"memoryId":original["memoryId"],
        "expectedNativeRevision":original["expectedNativeRevision"],
        "content":input["content"],"tags":input["tags"]},"original":original["original"]}))
}

fn deletion_review(original: Value, hard: bool) -> Value {
    json!({"action":"deleteMemory","payload":{
        "projectRoot":original["projectRoot"],"memoryId":original["memoryId"],
        "expectedNativeRevision":original["expectedNativeRevision"],"hard":hard},
        "original":original["original"]})
}

fn legacy_review(memory: &Value, project: &Path) -> Result<Value> {
    if !same_project(memory, project)
        || memory["plan"]["can_import"] != true
        || memory
            .get("write_allowed")
            .is_some_and(|policy| policy != true)
    {
        return Err("Preview an importable owned legacy source for this project first.".into());
    }
    let digest = memory["plan"]["diagnostic"]["source_digest"]
        .as_str()
        .filter(|digest| !digest.is_empty())
        .ok_or("The native preview has no source digest; preview again.")?;
    Ok(
        json!({"action":"importLegacyMemory","payload":{"projectRoot":project,"sourceDigest":digest},"plan":memory["plan"]}),
    )
}

fn confirmation(
    review: &Value,
    cancelled: bool,
    selected: usize,
) -> Result<Option<(String, Value)>> {
    if cancelled || selected != 1 {
        return Ok(None);
    }
    let action = review["action"]
        .as_str()
        .filter(|action| {
            matches!(
                *action,
                "correctMemory" | "deleteMemory" | "importLegacyMemory"
            )
        })
        .ok_or("Missing reviewed Memory action.")?;
    let mut payload = review["payload"]
        .as_object()
        .ok_or("Missing reviewed Memory proposal.")?
        .clone();
    payload.insert("confirmed".into(), json!(true));
    Ok(Some((action.into(), Value::Object(payload))))
}

fn complete_memory_rows_count(rows: &Value) -> Option<usize> {
    let rows = rows.as_array()?;
    let mut ids = std::collections::BTreeSet::new();
    for item in rows {
        let id = item.as_object()?.get("id")?.as_str()?;
        if id.trim().is_empty() || !ids.insert(id) {
            return None;
        }
    }
    Some(rows.len())
}

/// A passive projection of the returned management snapshot only.
/// It must not reinterpret missing values as absence, or modify the reviewed payload.
fn memory_management_summary(memory: &Value) -> String {
    let mut lines = Vec::new();
    let snapshot = &memory["snapshot"];
    let revision = snapshot["native_revision"].as_u64();
    let native_rows = &snapshot["native_items"];
    let available = memory["native_available"].as_bool();
    let absent_links_ok = snapshot
        .get("linked_events")
        .is_none_or(|events| events.as_object().is_some_and(|events| events.is_empty()))
        && snapshot
            .get("retained_event_links")
            .is_none_or(|links| links.as_array().is_some_and(Vec::is_empty));
    match available {
        Some(true) => {
            if let (Some(revision), Some(count)) =
                (revision, complete_memory_rows_count(native_rows))
            {
                lines.push(format!(
                    "Native memory store available. Native revision: {revision}. Returned native records: {count}."
                ));
            } else {
                lines.push("Native memory store available; revision or returned native record list could not be confirmed.".into());
            }
            if native_rows.is_array()
                && snapshot["native_payloads_returned_as_stored"].as_bool() == Some(true)
                && snapshot["native_model_projection_applied"].as_bool() == Some(false)
            {
                lines.push("Native records are returned as stored, without model projection. Redactions already present in storage are not undone.".into());
            } else {
                lines.push("Could not confirm that native records were returned as stored without model projection. See the raw snapshot.".into());
            }
        }
        Some(false)
            if revision == Some(0)
                && native_rows.as_array().is_some_and(Vec::is_empty)
                && absent_links_ok =>
        {
            lines.push("The native memory store does not exist yet.".into());
        }
        _ => lines.push("Could not confirm whether the native memory store exists.".into()),
    }

    let legacy = &snapshot["legacy"];
    let diagnostic = &legacy["diagnostic"];
    let records = &legacy["records"];
    let owner = diagnostic["ownership"].as_str();
    let present = diagnostic["present"].as_bool();
    let issues = diagnostic["issues"].as_array();
    let no_issues = issues.is_some_and(Vec::is_empty);
    let known_issues = issues.is_some_and(|issues| {
        !issues.is_empty()
            && issues
                .iter()
                .all(|issue| issue.as_str().is_some_and(|text| !text.trim().is_empty()))
    });
    let count = complete_memory_rows_count(records).filter(|count| {
        u64::try_from(*count)
            .ok()
            .is_some_and(|n| diagnostic["record_count"].as_u64() == Some(n))
    });

    match (present, owner, count, no_issues) {
        (Some(false), Some("absent"), Some(0), true) =>
            lines.push("No legacy memory source was detected.".into()),
        (Some(true), Some("verified"), Some(0), true) =>
            lines.push("A legacy memory store was confirmed, but no records were returned.".into()),
        (Some(true), Some("verified"), Some(count), true) => {
            let noun = if count == 1 { "legacy record was" } else { "legacy records were" };
            lines.push(format!("A legacy memory store was confirmed; {count} {noun} returned."));
        }
        (Some(true), Some("unreadable"), _, _) => {
            if diagnostic["schema_version"].as_u64().is_some_and(|version| version != 2)
                && issues.is_some_and(|issues| issues.len() == 1
                    && issues[0].as_str() == Some("Only the verified frozen Python schema 2 can be inspected for import; original preserved."))
            {
                lines.push("This version does not support the detected legacy SQLite schema. See the raw diagnostics.".into());
            } else {
                lines.push("The legacy memory store exists but could not be read.".into());
            }
        }
        (Some(true), Some("conflict"), _, _) =>
            lines.push("Legacy memory ownership conflicts with the current project.".into()),
        (Some(true), Some("unknown"), _, _) if known_issues =>
            lines.push("A legacy memory store was detected, but its ownership or source could not be confirmed. See the raw diagnostics.".into()),
        _ => lines.push("Could not confirm the legacy-source read state. See the raw diagnostics.".into()),
    }

    if present == Some(true)
        && matches!(owner, Some("unknown" | "unreadable" | "conflict"))
        && ["database_path", "json_path"].iter().all(|key| diagnostic[*key].as_str().is_some_and(|value| !value.trim().is_empty()))
        && known_issues
        && issues.is_some_and(|issues| issues.iter().any(|issue| issue.as_str() == Some("Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.")))
    {
        lines.push("The core reports that both legacy SQLite and JSON exist, but no import source has been selected. The returned records and count do not show that the two stores were compared or merged.".into());
    }
    if available == Some(true) && revision.is_some() && diagnostic.is_object() && records.is_array()
    {
        lines.push("The native revision applies only to the native memory store. Legacy-source checks are separate from the native read transaction.".into());
    }
    lines.join("\n")
}

fn format_memory_reply_display(
    heading: &str,
    fields: &serde_json::Map<String, Value>,
    management_read: bool,
) -> serde_json::Result<String> {
    let raw = serde_json::to_string_pretty(fields)?;
    if management_read {
        let summary = memory_management_summary(fields.get("memory").unwrap_or(&Value::Null));
        Ok(format!("{heading}\n{summary}\n{raw}"))
    } else {
        Ok(format!("{heading}\n{raw}"))
    }
}

fn preview_json_owner_evidence(diagnostic: &Value, project: Option<&str>) -> bool {
    let Some(project) = project.filter(|path| !path.is_empty()) else {
        return false;
    };
    let Some(evidence) = diagnostic["owner_evidence"].as_array() else {
        return false;
    };
    let Some(owner) = evidence
        .first()
        .and_then(|entry| entry["workspace_id"].as_str())
    else {
        return false;
    };
    owner.len() == 16
        && owner.bytes().all(|byte| byte.is_ascii_hexdigit())
        && evidence.iter().all(|entry| {
            entry["workspace_id"].as_str() == Some(owner)
                && match entry["source"].as_str() {
                    Some("project_metadata.json") => {
                        entry["project_path"].as_str() == Some(project)
                    }
                    Some("memory.payload.metadata.workspace_id") => {
                        entry.get("project_path").is_none()
                    }
                    _ => false,
                }
        })
}

/// Explains only the already returned preview. Source compatibility, policy and
/// an eventual explicit import are distinct; this is never an approval decision.
fn memory_import_preview_summary(memory: &Value) -> String {
    let mut lines = vec!["This is a read-only preview; no records were imported.".to_owned()];
    let plan = &memory["plan"];
    let diagnostic = &plan["diagnostic"];
    let can_import = plan["can_import"].as_bool();
    let present = diagnostic["present"].as_bool();
    let owner = diagnostic["ownership"].as_str();
    let issues = diagnostic["issues"].as_array();
    let no_issues = issues.is_some_and(Vec::is_empty);
    let reported_count = diagnostic["record_count"].as_u64();
    let verified_count = reported_count.filter(|count| {
        present == Some(true)
            && owner == Some("verified")
            && no_issues
            && plan["would_import"].as_u64() == Some(*count)
    });
    let conflicts = plan["destination_conflicts"].as_array();
    let empty_conflicts = conflicts.is_some_and(Vec::is_empty);
    let non_automatic = plan["automatic_import"].as_bool() == Some(false);
    let absent = can_import == Some(false)
        && present == Some(false)
        && owner == Some("absent")
        && no_issues
        && reported_count == Some(0)
        && plan["would_import"].as_u64() == Some(0)
        && plan["would_preserve_history"].as_u64() == Some(0)
        && empty_conflicts
        && non_automatic;

    if absent {
        lines.push("No legacy memory source was detected.".into());
    } else if let Some(count) = verified_count {
        lines.push(format!(
            "Verified legacy record count reported by preview: {count}."
        ));
    } else {
        lines.push("Legacy record count could not be confirmed from this preview.".into());
    }

    // The frozen SQLite contract is explicit schema 2. Archived JSON has explicit
    // null schema/revision plus owner evidence, not omission of those fields.
    let sqlite = diagnostic["schema_version"].as_u64() == Some(2)
        && diagnostic["revision"].as_u64().is_some();
    let archived_json = diagnostic.get("schema_version") == Some(&Value::Null)
        && diagnostic.get("revision") == Some(&Value::Null)
        && preview_json_owner_evidence(diagnostic, memory["project_root"].as_str());
    let digest_valid = diagnostic["source_digest"].as_str().is_some_and(|digest| {
        digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    });
    let coherent_source = (sqlite || archived_json)
        && digest_valid
        && non_automatic
        && verified_count.is_some_and(|count| {
            plan["would_preserve_history"]
                .as_u64()
                .is_some_and(|history| history <= count)
        });
    let destination_conflict = can_import == Some(false)
        && coherent_source
        && memory["native_available"].as_bool() == Some(true)
        && conflicts.is_some_and(|conflicts| {
            !conflicts.is_empty()
                && verified_count.is_some_and(|count| {
                    u64::try_from(conflicts.len())
                        .ok()
                        .is_some_and(|n| n <= count)
                })
                && conflicts
                    .iter()
                    .all(|id| id.as_str().is_some_and(|id| !id.trim().is_empty()))
        });

    if can_import == Some(true) && coherent_source && empty_conflicts {
        lines.push("The native preview reports a compatible legacy source. This is not an authorization to import.".into());
    } else if destination_conflict {
        // The native check includes both stored records and tombstones; it does
        // not establish that an existing record still has a readable body.
        lines.push("The destination reports a conflicting memory ID (an existing record or a deletion marker).".into());
    } else if can_import == Some(false) && present == Some(true) {
        match owner {
            Some("unreadable") if diagnostic["schema_version"].as_u64().is_some_and(|v| v != 2)
                && issues.is_some_and(|issues| issues.len() == 1 && issues[0].as_str() == Some(
                    "Only the verified frozen Python schema 2 can be inspected for import; original preserved.")) =>
                lines.push("This version does not support the detected legacy SQLite schema. See the raw diagnostics.".into()),
            Some("unreadable") => lines.push("The legacy memory store exists but could not be read.".into()),
            Some("conflict") => lines.push("Legacy memory ownership conflicts with the current project.".into()),
            _ => lines.push("The native preview reports that the legacy source cannot currently be imported. See the raw diagnostics.".into()),
        }

        if matches!(owner, Some("unknown" | "unreadable" | "conflict"))
            && ["database_path","json_path"].iter().all(|key| diagnostic[*key].as_str().is_some_and(|path| !path.trim().is_empty()))
            && issues.is_some_and(|issues| issues.iter().all(|issue| issue.as_str().is_some_and(|text| !text.trim().is_empty()))
                && issues.iter().any(|issue| issue.as_str() == Some("Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.")))
        {
            lines.push("Both legacy SQLite and JSON exist; no import source has been selected. This preview does not show that the two stores were compared or merged.".into());
        }
    } else if !absent {
        lines.push("Legacy import compatibility could not be confirmed from this preview.".into());
    }

    lines.push(match memory["write_allowed"].as_bool() {
        Some(false) => "Write policy: denied for this scope.".into(),
        Some(true) => "Write policy: reported allowed at preview time; this is not an authorization to import.".into(),
        None => "Write policy was not confirmed by this preview.".into(),
    });
    lines.join("\n")
}

fn format_memory_import_preview_display(
    heading: &str,
    fields: &serde_json::Map<String, Value>,
) -> serde_json::Result<String> {
    let summary = memory_import_preview_summary(fields.get("memory").unwrap_or(&Value::Null));
    Ok(format!(
        "{heading}\n{summary}\n{}",
        serde_json::to_string_pretty(fields)?
    ))
}

impl Tui {
    fn memory_confirmation(&mut self, kind: &str, review: Value) -> Result<()> {
        self.screen.print(&format!(
            "Review the complete project, native revision, content/tags, deletion mode or import digest before confirming.\n{}\nStop is a request, not an undo. Import initialization or an unknown result can leave files; reread before an explicit retry. Hard deletion is not secure erase and preserves source events/original messages.",
            serde_json::to_string_pretty(&review)?
        ))?;
        self.panel(
            PanelKind::MemoryConfirmation,
            format!("Review Memory {kind}"),
            vec!["Cancel".into(), format!("Confirm reviewed {kind}")],
            review,
            false,
        );
        Ok(())
    }

    pub(super) fn memory_command(&mut self, args: &[String]) -> Result<()> {
        if args.len() == 1 && args[0] == "help" {
            return self.screen.print("/context memory [read]\n/context memory preview\n/context memory import (reviews the complete last native plan/digest)\n/context memory correct <inspected-id> (content/tags JSON, then confirmation)\n/context memory delete <inspected-id> [hard] (soft by default)\n/stop or /context stop requests cancellation; wait for the original result.\nRead again after any mutation/error; no automatic retry or bootstrap/backup cleanup.").map_err(Into::into);
        }
        if self.active.is_some() || self.background.is_some() || !self.queue.is_empty() {
            return Err(
                "Stop and settle conversation/background work before Memory management.".into(),
            );
        }
        let project = self.host.project_root()?;
        match args {
            [] => {
                self.start_control_request("getMemoryManagement", json!({"projectRoot":project}), "memory-read")?;
                self.memory_ui.snapshot = None;
                self.memory_ui.plan = None;
            }
            [action] if action == "read" => self.memory_command(&[])?,
            [action] if action == "preview" => {
                self.start_control_request("previewLegacyMemoryImport", json!({"projectRoot":project}), "memory-preview")?;
                self.memory_ui.plan = None;
            }
            [action] if action == "import" => {
                let review = legacy_review(
                    self.memory_ui.plan.as_ref().ok_or("Use /context memory preview first.")?,
                    &project,
                )?;
                self.memory_confirmation("import", review)?;
            }
            [action, id] if action == "correct" => {
                let reviewed = item_review(
                    self.memory_ui.snapshot.as_ref().ok_or("Use /context memory to inspect records first.")?,
                    &project, id, true,
                )?;
                let text = serde_json::to_string(&json!({"content":reviewed["original"]["content"],"tags":reviewed["original"]["tags"]}))?;
                self.screen.print(&format!("Edit the replacement content and reviewed tags as JSON. Escaped CRLF/Unicode are kept exactly; the native derived item still follows its normalization rules.\n{}",serde_json::to_string_pretty(&reviewed)?))?;
                self.panel(PanelKind::MemoryCorrectionInput, "Memory correction JSON".into(), vec!["Review replacement JSON".into()], reviewed, false);
                self.input = Input {cursor:text.len(),text};
            }
            [action, id, rest @ ..] if action == "delete" && (rest.is_empty() || rest.len() == 1 && rest[0] == "hard") => {
                let reviewed = item_review(
                    self.memory_ui.snapshot.as_ref().ok_or("Use /context memory to inspect records first.")?,
                    &project, id, false,
                )?;
                self.memory_confirmation("deletion", deletion_review(reviewed, !rest.is_empty()))?;
            }
            _ => return Err("Use /context memory help for the exact read/preview/correct/delete/import commands.".into()),
        }
        Ok(())
    }

    pub(super) fn submit_memory_panel(&mut self, cancelled: bool) -> Result<()> {
        let panel = self.panel.as_ref().ok_or("No Memory proposal is open.")?;
        if matches!(panel.kind, PanelKind::MemoryCorrectionInput) && !cancelled {
            let review = correction_review(panel.source.clone(), &self.input.text)?;
            let panel = self.panel.take().unwrap();
            self.input = panel.draft;
            return self.memory_confirmation("correction", review);
        }
        let request = confirmation(&panel.source, cancelled, panel.selected)?;
        let panel = self.panel.take().unwrap();
        self.input = panel.draft;
        if let Some((action, payload)) = request {
            if self.active.is_some() || !self.queue.is_empty() {
                return Err("Stop and settle conversation work before a Memory mutation.".into());
            }
            self.start_control_request(&action, payload, "memory-mutation")?;
            self.memory_ui.snapshot = None;
            self.memory_ui.plan = None;
        }
        Ok(())
    }

    pub(super) fn print_memory_reply(
        &mut self,
        reply: &Reply,
        control: Option<&Value>,
    ) -> Result<()> {
        if reply.kind == "error" {
            self.memory_ui.snapshot = None;
            self.memory_ui.plan = None;
            self.screen.print(&format!("Memory management error\n{}\nReread the actual state before an explicit retry; cancellation or an error is not proof of no side effects.",serde_json::to_string_pretty(&reply.fields)?))?;
            return Ok(());
        }
        let memory = &reply.fields["memory"];
        if !control.is_some_and(|control| {
            reply.fields["operation_id"] == control["operationId"]
                && memory["project_root"] == control["projectRoot"]
        }) {
            self.memory_ui.snapshot = None;
            self.memory_ui.plan = None;
            self.screen.print(&format!("Memory result does not match the original project/operation; cached review discarded.\n{}",serde_json::to_string_pretty(&reply.fields)?))?;
            return Ok(());
        }
        let heading = match reply.kind.as_str() {
            "memory.management" => {
                self.memory_ui.snapshot = Some(memory.clone());
                "Project MemoryOS raw stored management"
            }
            "memory.import-plan" => {
                self.memory_ui.plan = Some(memory.clone());
                "Legacy Memory import plan"
            }
            "memory.mutation" => {
                "Memory management operation returned; inspect the native receipt and read again. No automatic retry."
            }
            _ => "Unexpected Memory result; inspect the raw receipt before another operation.",
        };
        let display = if reply.kind == "memory.import-plan" {
            format_memory_import_preview_display(heading, &reply.fields)?
        } else {
            format_memory_reply_display(heading, &reply.fields, reply.kind == "memory.management")?
        };
        self.screen.print(&display)?;
        Ok(())
    }
}

#[cfg(test)]
mod memory_management_display_tests {
    use super::format_memory_reply_display;
    use serde_json::{Value, json};

    fn fields(memory: Value) -> serde_json::Map<String, Value> {
        json!({"operation_id":"synthetic-read","memory":memory})
            .as_object()
            .unwrap()
            .clone()
    }

    fn actual(memory: Value) -> String {
        let fields = fields(memory);
        let text =
            format_memory_reply_display("Project MemoryOS raw stored management", &fields, true)
                .unwrap();
        let raw = serde_json::to_string_pretty(&fields).unwrap();
        assert!(text.starts_with("Project MemoryOS raw stored management\n"));
        assert!(text.ends_with(&raw));
        // The entire complete raw JSON, including arbitrary fields and CRLF/Unicode,
        // must be preserved as its original serialization.
        let prefix_len = text.len() - raw.len();
        assert_eq!(
            serde_json::from_str::<Value>(&text[prefix_len..]).unwrap(),
            json!(fields)
        );
        text[..prefix_len].to_owned()
    }

    fn legacy(present: bool, ownership: &str, records: Value, count: u64) -> Value {
        json!({"diagnostic":{"present":present,"ownership":ownership,"record_count":count,
            "issues":[],"database_path":"C:/synthetic/memory.sqlite3","json_path":"C:/synthetic/memory_items.json"},
            "records":records})
    }

    fn message(available: Value, revision: Value, items: Value, legacy: Value) -> Value {
        json!({"project_root":"C:/synthetic","native_available":available,"snapshot":{
            "native_revision":revision,"native_items":items,"legacy":legacy,
            "native_payloads_returned_as_stored":true,"native_model_projection_applied":false,
            "arbitrary":{"extra":"raw\r\n中😀"}}})
    }

    #[test]
    fn stored_native_count_exact_revision_legacy_count_and_separate_transaction() {
        let text = actual(message(
            json!(true),
            json!(u64::MAX),
            json!([{"id":"a","content":"raw\r\n中😀"},{"id":"b","status":"deleted"}]),
            legacy(true, "verified", json!([{"id":"old"}]), 1),
        ));
        assert!(text.contains("Native memory store available. Native revision: 18446744073709551615. Returned native records: 2."));
        assert!(text.contains("Native records are returned as stored, without model projection. Redactions already present in storage are not undone."));
        assert!(
            text.contains("A legacy memory store was confirmed; 1 legacy record was returned.")
        );
        assert!(text.contains("The native revision applies only to the native memory store. Legacy-source checks are separate from the native read transaction."));
    }

    #[test]
    fn explicitly_absent_native_and_legacy_are_distinct_from_empty() {
        let text = actual(message(
            json!(false),
            json!(0),
            json!([]),
            legacy(false, "absent", json!([]), 0),
        ));
        assert!(text.contains("The native memory store does not exist yet."));
        assert!(text.contains("No legacy memory source was detected."));
        assert!(!text.contains("Returned native records: 0."));
        assert!(!text.contains("without model projection"));
    }

    #[test]
    fn verified_empty_native_and_legacy_have_confirmed_zero_counts() {
        let text = actual(message(
            json!(true),
            json!(0),
            json!([]),
            legacy(true, "verified", json!([]), 0),
        ));
        assert!(text.contains("Native revision: 0. Returned native records: 0."));
        assert!(
            text.contains("A legacy memory store was confirmed, but no records were returned.")
        );
        assert!(!text.contains("No legacy memory source was detected."));
    }

    #[test]
    fn contradictory_native_availability_cannot_claim_absence() {
        for (revision, items) in [
            (json!(8), json!([])),
            (json!(0), json!([{"id":"native"}])),
            (json!(0), Value::Null),
        ] {
            let text = actual(message(json!(false), revision, items, Value::Null));
            assert!(text.contains("Could not confirm whether the native memory store exists."));
            assert!(!text.contains("The native memory store does not exist yet."));
            assert!(!text.contains("Redactions already"));
        }
    }

    #[test]
    fn malformed_or_duplicate_rows_do_not_claim_a_native_count() {
        for rows in [
            json!([{"id":"a"},{"id":"a"}]),
            json!([{"id":" "}]),
            json!([null]),
            Value::Null,
        ] {
            let text = actual(message(json!(true), json!(4), rows, Value::Null));
            assert!(text.contains("Native memory store available; revision or returned native record list could not be confirmed."));
            assert!(!text.contains("Returned native records:"));
        }
        let text = actual(message(
            json!(true),
            json!("4"),
            json!([{"id":"a"}]),
            Value::Null,
        ));
        assert!(!text.contains("Returned native records:"));
    }

    #[test]
    fn missing_or_contradictory_flags_are_not_confirmed_as_stored() {
        for (a, b) in [
            (Value::Null, json!(false)),
            (json!(true), json!(true)),
            (json!("true"), json!(false)),
        ] {
            let mut m = message(json!(true), json!(4), json!([]), Value::Null);
            m["snapshot"]["native_payloads_returned_as_stored"] = a;
            m["snapshot"]["native_model_projection_applied"] = b;
            let text = actual(m);
            assert!(text.contains("Could not confirm that native records were returned as stored without model projection."));
            assert!(!text.contains("Redactions already present"));
            assert!(!text.contains("Legacy-source checks are separate"));
        }
    }

    #[test]
    fn inconsistent_legacy_counts_or_ids_do_not_claim_empty_or_count() {
        for old in [
            legacy(true, "verified", json!([{"id":"a"}]), 0),
            legacy(true, "verified", json!([{"id":"a"},{"id":"a"}]), 2),
            legacy(false, "absent", json!([{"id":"a"}]), 1),
            legacy(true, "verified", Value::Null, 0),
        ] {
            let text = actual(message(json!(true), json!(3), json!([]), old));
            assert!(text.contains(
                "Could not confirm the legacy-source read state. See the raw diagnostics."
            ));
            assert!(!text.contains("A legacy memory store was confirmed"));
            assert!(!text.contains("No legacy memory source was detected."));
        }
    }

    #[test]
    fn native_independent_source_errors_and_exact_dual_issue_keep_both_messages() {
        for (owner, expected) in [
            (
                "unreadable",
                "The legacy memory store exists but could not be read.",
            ),
            (
                "conflict",
                "Legacy memory ownership conflicts with the current project.",
            ),
            (
                "unknown",
                "A legacy memory store was detected, but its ownership or source could not be confirmed.",
            ),
        ] {
            let mut old = legacy(true, owner, json!([{"id":"old"}]), 1);
            old["diagnostic"]["issues"] = json!([
                "Both legacy SQLite and JSON exist; import source precedence requires an explicit decision.",
                "Other synthetic issue"
            ]);
            let text = actual(message(json!(false), json!(0), json!([]), old));
            assert!(text.contains(expected));
            assert!(text.contains("The core reports that both legacy SQLite and JSON exist, but no import source has been selected. The returned records and count do not show that the two stores were compared or merged."));
            assert!(!text.contains("A legacy memory store was confirmed;"));
        }
    }

    #[test]
    fn absent_native_store_cannot_be_confirmed_with_contradictory_link_evidence() {
        for (key, value) in [
            ("linked_events", json!({"event":{"id":"event"}})),
            ("retained_event_links", json!([{"event_id":"event"}])),
            ("linked_events", Value::Null),
        ] {
            let mut m = message(json!(false), json!(0), json!([]), Value::Null);
            m["snapshot"][key] = value;
            let text = actual(m);
            assert!(text.contains("Could not confirm whether the native memory store exists."));
            assert!(!text.contains("The native memory store does not exist yet."));
        }
    }

    #[test]
    fn unsupported_legacy_sqlite_summary_requires_the_actual_native_schema_diagnostic() {
        let mut old = legacy(true, "unreadable", json!([]), 0);
        old["diagnostic"]["schema_version"] = json!(77);
        old["diagnostic"]["issues"] = json!([
            "Only the verified frozen Python schema 2 can be inspected for import; original preserved."
        ]);
        let text = actual(message(json!(false), json!(0), json!([]), old.clone()));
        assert!(text.contains("This version does not support the detected legacy SQLite schema."));
        old["diagnostic"]["issues"] = json!(["Synthetic independent read failure"]);
        let text = actual(message(json!(false), json!(0), json!([]), old));
        assert!(text.contains("The legacy memory store exists but could not be read."));
        assert!(!text.contains("does not support the detected"));
    }

    #[test]
    fn dual_source_paths_or_approximate_issue_are_not_enough() {
        let mut old = legacy(true, "unknown", json!([]), 0);
        old["diagnostic"]["issues"] = json!([
            "Both legacy SQLite and JSON exist; import source precedence requires an explicit decision. extra"
        ]);
        let text = actual(message(json!(true), json!(3), json!([]), old));
        assert!(!text.contains("both legacy SQLite and JSON exist"));
    }

    #[test]
    fn non_management_displays_keep_original_raw_only_format() {
        let fields = fields(json!({"native_available":true,"changed":false}));
        let raw = serde_json::to_string_pretty(&fields).unwrap();
        let text =
            format_memory_reply_display("Memory management operation returned", &fields, false)
                .unwrap();
        assert_eq!(text, format!("Memory management operation returned\n{raw}"));
    }
}

#[cfg(test)]
mod memory_import_preview_display_tests {
    use super::format_memory_import_preview_display;
    use serde_json::{Value, json};

    const ROOT: &str = "C:/synthetic-preview";
    const COMPATIBLE: &str = "The native preview reports a compatible legacy source. This is not an authorization to import.";
    const UNCONFIRMED: &str =
        "Legacy import compatibility could not be confirmed from this preview.";
    const CONFLICT: &str = "The destination reports a conflicting memory ID (an existing record or a deletion marker).";
    const DUAL: &str = "Both legacy SQLite and JSON exist; no import source has been selected. This preview does not show that the two stores were compared or merged.";
    const NO_COUNT: &str = "Legacy record count could not be confirmed from this preview.";
    const DENIED: &str = "Write policy: denied for this scope.";
    const ALLOWED: &str =
        "Write policy: reported allowed at preview time; this is not an authorization to import.";
    const UNKNOWN_POLICY: &str = "Write policy was not confirmed by this preview.";
    const READ_ONLY: &str = "This is a read-only preview; no records were imported.";

    fn source(count: u64) -> Value {
        json!({"present":true,"ownership":"verified","record_count":count,
            "schema_version":2,"revision":7,"source_digest":"a".repeat(64),
            "database_path":"C:/synthetic-preview/memory.sqlite3",
            "json_path":"C:/synthetic-preview/memory_items.json",
            "issues":[],"owner_evidence":[{"source":"project_metadata.json","workspace_id":"a123456789abcdef","project_path":ROOT}]})
    }

    fn preview(count: u64, allowed: Value) -> Value {
        json!({"project_root":ROOT,"native_available":true,"write_allowed":allowed,"plan":{
            "can_import":true,"automatic_import":false,"would_import":count,"would_preserve_history":0,
            "destination_conflicts":[],"diagnostic":source(count),"extra":"raw\r\n中😀"}})
    }

    fn actual(memory: Value) -> String {
        let fields = json!({"operation_id":"synthetic-preview","memory":memory})
            .as_object()
            .unwrap()
            .clone();
        let raw = serde_json::to_string_pretty(&fields).unwrap();
        let text =
            format_memory_import_preview_display("Legacy Memory import plan", &fields).unwrap();
        assert!(text.starts_with("Legacy Memory import plan\n"));
        assert!(text.ends_with(&raw));
        let prefix_len = text.len() - raw.len();
        assert_eq!(
            serde_json::from_str::<Value>(&text[prefix_len..]).unwrap(),
            json!(fields)
        );
        text[..prefix_len].to_owned()
    }

    #[test]
    fn compatible_source_and_read_only_policy_are_independent() {
        let text = actual(preview(3, json!(false)));
        assert!(text.contains(COMPATIBLE));
        assert!(text.contains("Verified legacy record count reported by preview: 3."));
        assert!(text.contains(DENIED));
        assert!(text.contains(READ_ONLY));
        assert!(!text.contains(ALLOWED));
    }

    #[test]
    fn verified_zero_is_real_and_allowed_policy_is_not_authorization() {
        let text = actual(preview(0, json!(true)));
        assert!(text.contains(COMPATIBLE));
        assert!(text.contains("Verified legacy record count reported by preview: 0."));
        assert!(text.contains(ALLOWED));
        assert!(text.contains(READ_ONLY));
        assert!(!text.contains(DENIED));
    }

    #[test]
    fn explicit_absent_source_is_not_an_empty_compatible_source() {
        let mut m = preview(0, json!(false));
        m["native_available"] = json!(false);
        m["plan"]["can_import"] = json!(false);
        m["plan"]["diagnostic"] =
            json!({"present":false,"ownership":"absent","record_count":0,"issues":[]});
        let text = actual(m);
        assert!(text.contains("No legacy memory source was detected."));
        assert!(!text.contains(COMPATIBLE));
        assert!(!text.contains(NO_COUNT));
        assert!(text.contains(DENIED));
    }

    #[test]
    fn malformed_or_inconsistent_counts_cannot_support_a_compatibility_claim() {
        for count in [Value::Null, json!("3"), json!(2), json!(-1)] {
            let mut m = preview(3, json!(true));
            m["plan"]["diagnostic"]["record_count"] = count;
            let text = actual(m);
            assert!(text.contains(NO_COUNT));
            assert!(text.contains(UNCONFIRMED));
            assert!(!text.contains(COMPATIBLE));
        }
    }

    #[test]
    fn invalid_digest_history_or_automatic_flag_do_not_claim_compatible() {
        let mut candidates = Vec::new();
        let mut m = preview(1, json!(true));
        m["plan"]["diagnostic"]["source_digest"] = json!("not-a-digest");
        candidates.push(m);
        let mut m = preview(1, json!(true));
        m["plan"]["would_preserve_history"] = json!(2);
        candidates.push(m);
        let mut m = preview(1, json!(true));
        m["plan"]["automatic_import"] = json!(true);
        candidates.push(m);
        for m in candidates {
            let text = actual(m);
            assert!(text.contains(UNCONFIRMED));
            assert!(!text.contains(COMPATIBLE));
        }
    }

    #[test]
    fn sqlite_destination_conflict_is_an_id_marker_not_proof_of_retained_body() {
        let mut m = preview(1, json!(true));
        m["plan"]["can_import"] = json!(false);
        m["plan"]["destination_conflicts"] = json!(["synthetic-id"]);
        let text = actual(m.clone());
        assert!(text.contains(CONFLICT));
        assert!(text.contains("Verified legacy record count reported by preview: 1."));
        assert!(text.contains(ALLOWED));
        assert!(!text.contains(COMPATIBLE));
        m["native_available"] = json!(false);
        assert!(!actual(m.clone()).contains(CONFLICT));
        m["native_available"] = json!(true);
        m["plan"]["destination_conflicts"] = json!(["x", "y"]);
        assert!(!actual(m).contains(CONFLICT));
    }

    #[test]
    fn json_conflict_requires_explicit_json_shape_and_complete_owner_evidence() {
        let mut m = preview(1, json!(false));
        m["plan"]["can_import"] = json!(false);
        m["plan"]["destination_conflicts"] = json!(["synthetic-id"]);
        m["plan"]["diagnostic"]["schema_version"] = Value::Null;
        m["plan"]["diagnostic"]["revision"] = Value::Null;
        assert!(actual(m.clone()).contains(CONFLICT));
        m["plan"]["diagnostic"]["owner_evidence"][0]["project_path"] = json!("C:/other");
        assert!(!actual(m.clone()).contains(CONFLICT));
        m["plan"]["diagnostic"]["owner_evidence"] = json!([]);
        assert!(!actual(m).contains(CONFLICT));
    }

    #[test]
    fn exact_dual_source_issue_explains_blocker_and_not_combined_count() {
        let mut m = preview(1, json!(false));
        m["plan"]["can_import"] = json!(false);
        m["plan"]["diagnostic"]["ownership"] = json!("unknown");
        m["plan"]["diagnostic"]["issues"] = json!([
            "Both legacy SQLite and JSON exist; import source precedence requires an explicit decision."
        ]);
        let text = actual(m.clone());
        assert!(text.contains(DUAL));
        assert!(text.contains(NO_COUNT));
        m["plan"]["diagnostic"]["json_path"] = json!("");
        assert!(!actual(m).contains(DUAL));
    }

    #[test]
    fn unsupported_sqlite_needs_matching_native_issue() {
        let mut m = preview(0, json!(false));
        m["plan"]["can_import"] = json!(false);
        m["plan"]["diagnostic"]["ownership"] = json!("unreadable");
        m["plan"]["diagnostic"]["schema_version"] = json!(77);
        m["plan"]["diagnostic"]["issues"] = json!([
            "Only the verified frozen Python schema 2 can be inspected for import; original preserved."
        ]);
        let text = actual(m.clone());
        assert!(text.contains("This version does not support the detected legacy SQLite schema."));
        assert!(text.contains(NO_COUNT));
        m["plan"]["diagnostic"]["issues"] = json!(["Synthetic independent read failure"]);
        let text = actual(m);
        assert!(!text.contains("does not support the detected"));
        assert!(text.contains("The legacy memory store exists but could not be read."));
    }

    #[test]
    fn ownership_conflict_hides_unreliable_counts_and_unknown_write_policy_stays_unknown() {
        let mut m = preview(1, json!("true"));
        m["plan"]["can_import"] = json!(false);
        m["plan"]["diagnostic"]["ownership"] = json!("conflict");
        let text = actual(m);
        assert!(text.contains("Legacy memory ownership conflicts with the current project."));
        assert!(text.contains(NO_COUNT));
        assert!(text.contains(UNKNOWN_POLICY));
        assert!(!text.contains(ALLOWED));
        assert!(!text.contains(DENIED));
    }

    #[test]
    fn incomplete_plan_is_not_a_confirmed_absence_or_compatibility_result() {
        let text = actual(
            json!({"project_root":ROOT,"native_available":false,"plan":{"diagnostic":null}}),
        );
        assert!(text.contains(UNCONFIRMED));
        assert!(text.contains(NO_COUNT));
        assert!(text.contains(UNKNOWN_POLICY));
        assert!(!text.contains(COMPATIBLE));
        assert!(!text.contains("No legacy memory source was detected."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn memory(status: &str) -> Value {
        json!({"project_root":"workspace","native_available":true,"snapshot":{
            "native_revision":7,"native_items":[{"id":"memory-1","status":status,
            "content":"  original\r\n中😀  ","tags":["original"],"version":2,
            "evidence":[{"original":"unchanged"}],"source_event_ids":["event-1"]}]}})
    }

    #[test]
    fn pending_mutation_allows_only_exact_context_control_or_memory_help() {
        for text in [
            "/context stop",
            "/context cancel",
            "  /context\tstop  ",
            "/context memory help",
        ] {
            assert!(permits_pending_control(text), "{text}");
        }
        for text in [
            "/context",
            "/context stop extra",
            "/context cancel extra",
            "/context memory",
            "/context memory read",
            "/context memory delete memory-1 hard",
            "/context memory help extra",
            "/context index",
            "/contextual stop",
        ] {
            assert!(!permits_pending_control(text), "{text}");
        }
    }

    #[test]
    fn review_rejects_duplicate_and_blank_ids_but_keeps_unique_siblings() {
        let project = Path::new("workspace");
        let mut reply = memory("active");
        let item = reply["snapshot"]["native_items"][0].clone();
        reply["snapshot"]["native_items"] = json!([item,item,{"id":" "},{"id":"unique"}]);
        for id in [" ", "memory-1"] {
            assert!(item_review(&reply, project, id, false).is_err());
            assert!(item_review(&reply, project, id, true).is_err());
        }
        assert!(item_review(&reply, project, "unique", false).is_ok());
    }

    #[test]
    fn review_does_not_offer_import_against_an_explicitly_denied_or_unknown_policy() {
        let project = Path::new("workspace");
        let mut reply = json!({"project_root":"workspace","plan":{"can_import":true,"diagnostic":{"source_digest":"a".repeat(64)}}});
        assert!(legacy_review(&reply, project).is_ok());
        for policy in [json!(false), json!(null), json!("true")] {
            reply["write_allowed"] = policy;
            assert!(legacy_review(&reply, project).is_err());
        }
        reply["write_allowed"] = json!(true);
        assert!(legacy_review(&reply, project).is_ok());
    }

    #[test]
    fn item_review_keeps_raw_record_and_observed_revision() {
        let raw = memory("active");
        let reviewed = item_review(&raw, Path::new("workspace"), "memory-1", true).unwrap();
        assert_eq!(reviewed["projectRoot"], "workspace");
        assert_eq!(reviewed["memoryId"], "memory-1");
        assert_eq!(reviewed["expectedNativeRevision"], 7);
        assert_eq!(reviewed["original"], raw["snapshot"]["native_items"][0]);
        assert!(reviewed.get("confirmed").is_none());
    }

    #[test]
    fn correction_input_preserves_exact_content_and_reviewed_tags() {
        let original =
            item_review(&memory("active"), Path::new("workspace"), "memory-1", true).unwrap();
        let content = "  \u{feff}replacement\r\n中😀合法0~  ";
        let text =
            serde_json::to_string(&json!({"content":content,"tags":["original","new"]})).unwrap();
        let reviewed = correction_review(original.clone(), &text).unwrap();
        assert_eq!(reviewed["action"], "correctMemory");
        assert_eq!(reviewed["payload"]["content"], content);
        assert_eq!(reviewed["payload"]["tags"], json!(["original", "new"]));
        assert_eq!(reviewed["payload"]["expectedNativeRevision"], 7);
        assert_eq!(reviewed["original"], original["original"]);
        assert!(reviewed["payload"].get("confirmed").is_none());
    }

    #[test]
    fn malformed_or_authority_like_input_never_reaches_confirmation() {
        let original =
            item_review(&memory("active"), Path::new("workspace"), "memory-1", true).unwrap();
        for text in [
            "not JSON",
            "[]",
            r#"{"content":"new","tags":[true]}"#,
            r#"{"content":true,"tags":[]}"#,
            r#"{"content":"new","tags":[],"confirmed":true}"#,
            r#"{"content":"new","tags":[],"force":true}"#,
            r#"{"content":"new","tags":[],"actor":"user"}"#,
        ] {
            assert!(correction_review(original.clone(), text).is_err(), "{text}");
        }
    }

    #[test]
    fn inactive_items_allow_reviewed_deletion_but_not_correction() {
        for status in ["deleted", "superseded"] {
            let raw = memory(status);
            assert!(item_review(&raw, Path::new("workspace"), "memory-1", true).is_err());
            let original = item_review(&raw, Path::new("workspace"), "memory-1", false).unwrap();
            for hard in [false, true] {
                let reviewed = deletion_review(original.clone(), hard);
                assert_eq!(reviewed["action"], "deleteMemory");
                assert_eq!(reviewed["payload"]["hard"], hard);
                assert_eq!(reviewed["original"]["status"], status);
                assert_eq!(reviewed["payload"]["expectedNativeRevision"], 7);
            }
        }
    }

    #[test]
    fn wrong_project_missing_native_or_missing_item_cannot_be_reviewed() {
        let raw = memory("active");
        assert!(item_review(&raw, Path::new("other"), "memory-1", true).is_err());
        assert!(item_review(&raw, Path::new("workspace"), "missing", true).is_err());
        let mut missing = raw.clone();
        missing["native_available"] = json!(false);
        assert!(item_review(&missing, Path::new("workspace"), "memory-1", true).is_err());
        let mut invalid = raw;
        invalid["snapshot"]["native_revision"] = Value::Null;
        assert!(item_review(&invalid, Path::new("workspace"), "memory-1", true).is_err());
    }

    #[test]
    fn import_review_binds_the_actual_complete_plan_and_digest() {
        let digest = "a".repeat(64);
        let preview = json!({"project_root":"workspace","plan":{
            "can_import":true,"automatic_import":false,"diagnostic":{
                "ownership":"verified","source_digest":digest,"issues":[]},
            "destination_conflicts":[],"would_import":1}});
        let reviewed = legacy_review(&preview, Path::new("workspace")).unwrap();
        assert_eq!(reviewed["action"], "importLegacyMemory");
        assert_eq!(reviewed["payload"]["sourceDigest"], digest);
        assert_eq!(reviewed["plan"], preview["plan"]);
        assert!(reviewed["payload"].get("backupPath").is_none());
        assert!(legacy_review(&preview, Path::new("other")).is_err());
        let mut blocked = preview;
        blocked["plan"]["can_import"] = json!(false);
        assert!(legacy_review(&blocked, Path::new("workspace")).is_err());
    }

    #[test]
    fn only_an_explicit_non_cancel_selection_adds_confirmation() {
        let item =
            item_review(&memory("active"), Path::new("workspace"), "memory-1", false).unwrap();
        let reviewed = deletion_review(item, true);
        for (cancelled, selection) in [(true, 0), (true, 1), (false, 0)] {
            assert!(
                confirmation(&reviewed, cancelled, selection)
                    .unwrap()
                    .is_none()
            );
        }
        let (action, payload) = confirmation(&reviewed, false, 1).unwrap().unwrap();
        assert_eq!(action, "deleteMemory");
        assert_eq!(payload["confirmed"], true);
        assert_eq!(payload["hard"], true);
        assert_eq!(payload["expectedNativeRevision"], 7);
        assert!(payload.get("operationId").is_none());
        assert!(reviewed["payload"].get("confirmed").is_none());
    }
}
