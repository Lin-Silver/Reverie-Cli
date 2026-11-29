use super::{Reply, Request, Result, Tui, context::RunOwner};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

impl Tui {
    pub(super) async fn mode_command(&mut self, args: &[String]) -> Result<()> {
        if !args.is_empty() {
            let mode = match args {
                [mode] if matches!(mode.as_str(), "writer" | "reverie") => mode.as_str(),
                [mode] if matches!(mode.as_str(), "atlas" | "reverie-atlas") => "reverie-atlas",
                _ => return Err("Use /mode [reverie | atlas | writer].".into()),
            };
            if self.active.is_some() || self.compaction_owner.is_some() {
                return Err("Stop the active run before changing conversation mode.".into());
            }
            self.request(
                "setSetting",
                json!({"sessionId":self.session,"key":"mode","value":mode}),
            )
            .await?;
        }
        self.refresh().await?;
        self.screen.print(&format!(
            "Conversation mode: {}",
            self.state["workspace"]["mode"]
                .as_str()
                .ok_or("Missing conversation mode.")?
        ))?;
        Ok(())
    }

    pub(super) async fn wstyle(&mut self, args: &str) -> Result<()> {
        if self.active.is_some() || self.compaction_owner.is_some() {
            return Err("Stop the active run before executing a WStyle command.".into());
        }
        let project = self.host.project_root()?;
        let request = Request {
            id: json!("terminal-wstyle"),
            action: "wstyleCommand".into(),
            payload: json!({"projectRoot":project,"sessionId":self.session,"args":args}),
        };
        let host = self.host.clone();
        let (started, mut run) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            host.dispatch(
                request,
                Arc::new(move |event: Value| {
                    if event["type"] == "wstyle.started"
                        && let Some(id) = event["run_id"].as_str()
                    {
                        let _ = started.send(id.to_owned());
                    }
                }),
            )
            .await
        });
        // The kernel supplies a run ID before contacting the provider. Offline
        // commands and validation failures finish without registering a run.
        if let Some(id) = run.recv().await {
            self.active_owner = Some(RunOwner::new(project, self.session.clone(), id));
            self.active = Some(task);
            self.status = "WStyle working · Ctrl+C or /stop to cancel".into();
        } else {
            self.print_wstyle(&task.await?)?;
        }
        Ok(())
    }

    pub(super) fn print_wstyle(&mut self, reply: &Reply) -> Result<()> {
        let fields = &reply.fields;
        if fields.get("session_id").and_then(Value::as_str) != Some(self.session.as_str()) {
            return Err("The WStyle result belongs to another conversation.".into());
        }
        if fields["success"] != true {
            self.screen
                .print(fields["error"].as_str().unwrap_or("WStyle command failed."))?;
        } else if let Some(items) = fields["data"]["items"].as_array() {
            self.screen
                .print(&format!("WStyle cards: {}", items.len()))?;
            for card in items {
                let state = if card["valid"] == false {
                    "invalid"
                } else if card["enabled"] == true {
                    "enabled"
                } else {
                    "disabled"
                };
                self.screen.print(&format!(
                    "{} · {} · {} · {state}\n  {}",
                    card["id"].as_str().unwrap_or(""),
                    card["name"].as_str().unwrap_or(""),
                    card["layer"].as_str().unwrap_or("—"),
                    card["error"]
                        .as_str()
                        .or(card["description"].as_str())
                        .unwrap_or("")
                ))?;
            }
        } else {
            self.screen
                .print(fields["output"].as_str().unwrap_or_default())?;
        }
        Ok(())
    }
}
