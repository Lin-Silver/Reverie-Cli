use super::{PanelKind, Tui, display_text};
use reverie_core::Result;
use reverie_protocol::Reply;
use serde_json::{Value, json};

fn completed(result: &Value) -> bool {
    result["success"] == true && result["status"] == "completed"
}

impl Tui {
    pub(super) async fn recovery_command(&mut self, args: &[String]) -> Result<()> {
        if self.session.is_empty() {
            return Err("Select a conversation first.".into());
        }
        if self.active.is_some() || self.background.is_some() || !self.queue.is_empty() {
            return Err("Stop and settle conversation and background work before checkpoint inspection or recovery.".into());
        }
        let mut payload = json!({"projectRoot":self.host.project_root()?,"sessionId":self.session});
        let inspection = self.request("getRecovery", payload.clone()).await?["recovery"].clone();
        if args[0] == "/checkpoints" && args.len() == 1 {
            if inspection["legacy"]["recoverable"] == false {
                self.screen.print("Legacy checkpoints are read-only. Their file history cannot be verified for rollback.")?;
                if inspection["legacy"]["truncated"] == true {
                    self.screen
                        .print("Only part of the legacy history was inspected or returned.")?;
                }
            }
            self.screen.print(&display_text(&format!(
                "Native disk checkpoint inspection\n{}\nOnly tracked create_file/str_replace_editor writes are recoverable. Message rewind and untracked external effects are separate. Lists are bounded; summary counts cover the owner-filtered ledger.",
                serde_json::to_string_pretty(&inspection)?
            )))?;
            return Ok(());
        }
        let [command, checkpoint] = args else {
            return Err("Use /checkpoints or /rollback <inspected-checkpoint-id>.".into());
        };
        if command != "/rollback" {
            return Err("Use /checkpoints or /rollback <inspected-checkpoint-id>.".into());
        }
        if inspection["legacy"]["checkpoints"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["id"] == *checkpoint))
        {
            return Err("Legacy checkpoints are read-only and cannot be rolled back.".into());
        }
        if inspection["available"] != true || inspection["session_id"] != self.session {
            return Err(format!(
                "Native recovery is unavailable for this session: {}",
                inspection
            )
            .into());
        }
        let selected = inspection["checkpoints"]
            .as_array()
            .and_then(|rows| {
                rows.iter()
                    .find(|row| row["id"].as_str() == Some(checkpoint.as_str()))
            })
            .ok_or("The checkpoint is not in the current native inspection; inspect again.")?;
        let revision = inspection["revision"]
            .as_i64()
            .filter(|value| *value > 0)
            .ok_or("Native recovery has no valid observed revision.")?;
        payload["checkpointId"] = json!(checkpoint);
        payload["expectedRevision"] = json!(revision);
        self.screen.print(&display_text(&format!("Project: {}\nSession: {}\nCheckpoint: {}\n{}\nOnly tracked file writes and the native transcript checkpoint are restored. Stop is a request, not an undo; an interrupted result may require inspection and explicit retry.",
                payload["projectRoot"].as_str().unwrap(), self.session, checkpoint,
                selected["description"].as_str().unwrap_or_default())))?;
        self.panel(
            PanelKind::RecoveryConfirmation,
            format!("Restore disk checkpoint {checkpoint}"),
            vec!["Cancel".into(), "Restore inspected checkpoint".into()],
            payload,
            false,
        );
        Ok(())
    }

    pub(super) async fn submit_recovery_panel(&mut self, cancelled: bool) -> Result<()> {
        let panel = self
            .panel
            .take()
            .ok_or("No checkpoint confirmation is open.")?;
        self.input = panel.draft;
        if !cancelled && panel.selected == 1 {
            if self.active.is_some() || !self.queue.is_empty() {
                return Err("Stop and settle conversation work before checkpoint recovery.".into());
            }
            let mut payload = panel.source;
            payload["confirmed"] = json!(true);
            self.start_control_request("rollbackCheckpoint", payload, "recovery")?;
        }
        Ok(())
    }

    pub(super) async fn print_recovery_reply(&mut self, reply: &Reply) -> Result<()> {
        self.screen.print(&display_text(&format!(
            "{}\n{}",
            if completed(&reply.fields["result"]) {
                "Checkpoint recovery completed."
            } else {
                "Checkpoint recovery did not complete; inspect its status before an explicit retry."
            },
            serde_json::to_string_pretty(&reply.fields)?
        )))?;
        if completed(&reply.fields["result"])
            && reply.fields["recovery"]["session_id"] == self.session
        {
            self.show_history().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_success_requires_both_native_completion_fields() {
        assert!(completed(&json!({"success":true,"status":"completed"})));
        for value in [
            json!({"success":true,"status":"conflict"}),
            json!({"success":false,"status":"completed"}),
            json!({"success":true}),
            json!({"status":"completed"}),
            Value::Null,
        ] {
            assert!(!completed(&value));
        }
    }
}
