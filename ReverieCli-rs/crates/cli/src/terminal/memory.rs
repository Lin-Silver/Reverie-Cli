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
    let item = memory["snapshot"]["native_items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"].as_str() == Some(id)))
        .ok_or("The record is not in the inspected raw snapshot; read Memory again.")?;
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
    if !same_project(memory, project) || memory["plan"]["can_import"] != true {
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
        self.screen.print(&format!(
            "{heading}\n{}",
            serde_json::to_string_pretty(&reply.fields)?
        ))?;
        Ok(())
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
