use super::{Reply, Request, Result, Tui, context::RunOwner};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;

fn wstyle_list_heading(
    count: usize,
    schema: Option<&str>,
    matches: Option<bool>,
    saved: Option<usize>,
    effective: Option<usize>,
) -> String {
    // A directory listing alone does not explain whether saved cards took effect.
    // Only the returned v1 snapshot can tell us that the selection differs.
    let title = format!("WStyle cards: {count}");
    match (schema, matches, saved, effective) {
        (Some("reverie.writer.wstyle.selection.v1"), Some(false), Some(saved), Some(effective))
            if effective <= saved =>
        {
            format!(
                "{title}\nSelection differs: {saved} saved, {effective} effective. See /wstyle current in the same scope."
            )
        }
        _ => title,
    }
}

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
            let state = &fields["data"]["state"];
            self.screen.print(&wstyle_list_heading(
                items.len(),
                state["schema"].as_str(),
                state["saved_matches_effective"].as_bool(),
                state["saved_ids"].as_array().map(Vec::len),
                state["cards"].as_array().map(Vec::len),
            ))?;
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

#[cfg(test)]
mod wstyle_heading_tests {
    use super::wstyle_list_heading;

    const V1: Option<&str> = Some("reverie.writer.wstyle.selection.v1");

    #[test]
    fn known_partial_selection_reports_both_counts_not_private_ids_or_causes() {
        assert_eq!(
            wstyle_list_heading(4, V1, Some(false), Some(2), Some(1)),
            "WStyle cards: 4\nSelection differs: 2 saved, 1 effective. See /wstyle current in the same scope."
        );
        assert_eq!(
            wstyle_list_heading(0, V1, Some(false), Some(1), Some(0)),
            "WStyle cards: 0\nSelection differs: 1 saved, 0 effective. See /wstyle current in the same scope."
        );
    }

    #[test]
    fn equal_counts_alone_do_not_prove_the_same_selection() {
        assert!(
            wstyle_list_heading(4, V1, Some(false), Some(2), Some(2)).contains("Selection differs")
        );
        assert_eq!(
            wstyle_list_heading(4, V1, Some(true), Some(2), Some(2)),
            "WStyle cards: 4"
        );
    }

    #[test]
    fn no_claim_for_missing_unknown_or_impossible_selection_metadata() {
        for (schema, matches, saved, effective) in [
            (None, Some(false), Some(2), Some(1)),
            (Some("unknown"), Some(false), Some(2), Some(1)),
            (V1, None, Some(2), Some(1)),
            (V1, Some(false), None, Some(1)),
            (V1, Some(false), Some(2), None),
            (V1, Some(false), Some(1), Some(2)),
        ] {
            assert_eq!(
                wstyle_list_heading(4, schema, matches, saved, effective),
                "WStyle cards: 4"
            );
        }
    }
}
