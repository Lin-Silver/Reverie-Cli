use super::{PanelKind, Tui};
use reverie_core::Result;
use serde_json::{Value, json};
use std::path::Path;

impl Tui {
    pub(super) async fn transcript_command(&mut self, args: &[String]) -> Result<()> {
        if self.session.is_empty() {
            return Err("Select a conversation first.".into());
        }
        if args[0] == "/export" {
            return self.export_transcript(&args[1..]).await;
        }
        if self.active.is_some() || self.compaction_owner.is_some() {
            return Err("Stop the active run before changing conversations.".into());
        }
        let count = match &args[1..] {
            [] if args[0] == "/fork" => None,
            [count] => Some(
                count
                    .parse::<i64>()
                    .map_err(|_| "Message count must be an integer.")?,
            ),
            _ => return Err("Use /fork [message-count] or /rewind <message-count>.".into()),
        };
        let project = self.host.project_root()?;
        let session = self
            .request(
                "getSession",
                json!({"sessionId":self.session,"select":false,"limit":1}),
            )
            .await?["session"]
            .clone();
        let mut payload =
            json!({"sessionId":self.session,"projectRoot":project,"revision":session["revision"]});
        if let Some(count) = count {
            payload["messageCount"] = json!(count);
        }
        if args[0] == "/fork" {
            let session = self.request("forkSession", payload).await?["session"].clone();
            self.session = session["id"]
                .as_str()
                .ok_or("Fork has no session id.")?
                .into();
            self.screen.print(&format!(
                "Forked session {} at {} messages.",
                self.session, session["total"]
            ))?;
            self.show_history().await?;
            self.refresh().await
        } else {
            payload["confirmed"] = json!(true);
            let retained = count.unwrap().clamp(
                0,
                session["total"]
                    .as_i64()
                    .ok_or("Session has no message count.")?,
            );
            self.panel(
                PanelKind::TranscriptRewind,
                format!("Rewind from {} to {retained} messages? The complete transcript is archived first.", session["total"]),
                vec!["Cancel".into(), "Archive and rewind".into()],
                payload,
                false,
            );
            Ok(())
        }
    }

    pub(super) async fn finish_rewind(&mut self, payload: Value) -> Result<()> {
        self.request("rewindSession", payload).await?;
        self.screen
            .print("Rewound session. Full transcript archived.")?;
        self.show_history().await?;
        self.refresh().await
    }

    async fn export_transcript(&mut self, args: &[String]) -> Result<()> {
        let (format, requested) = export_arguments(args, &self.session)?;
        let root = self.host.project_root()?;
        let target = reverie_platform::workspace_path(&root, &requested)?;
        let filename = target
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Export requires a Unicode filename.")?;
        let response = self
            .request(
                "exportSession",
                json!({"sessionId":self.session,"format":format,"filename":filename}),
            )
            .await?;
        let parent = target.parent().ok_or("Export has no parent directory.")?;
        let mut files = Vec::new();
        for companion in response["companions"]
            .as_array()
            .ok_or("Export companions are missing.")?
        {
            let name = companion["filename"]
                .as_str()
                .ok_or("Export companion filename is missing.")?;
            if name.is_empty() || name.contains(['/', '\\']) {
                return Err("Invalid export companion filename.".into());
            }
            files.push((
                reverie_platform::workspace_path(
                    &root,
                    parent
                        .join(name)
                        .to_str()
                        .ok_or("Export path requires Unicode.")?,
                )?,
                companion["content"]
                    .as_str()
                    .ok_or("Export companion content is missing.")?,
            ));
        }
        files.push((
            target.clone(),
            response["content"]
                .as_str()
                .ok_or("Export content is missing.")?,
        ));
        let backups = root.join(".reverie/backups/session-exports");
        for (path, content) in files {
            let result = reverie_platform::execute(
                "create_file",
                &json!({"path":path,"content":content,"overwrite":true}),
                &root,
                &backups,
            );
            if !result.success {
                return Err(result
                    .error
                    .unwrap_or_else(|| "Export file could not be saved.".into())
                    .into());
            }
        }
        self.screen.print(&format!(
            "Exported {} messages to {}",
            response["message_count"],
            target.display()
        ))?;
        Ok(())
    }
}

fn export_arguments(args: &[String], id: &str) -> Result<(String, String)> {
    let (format, path) = match args {
        [] => ("markdown", None),
        [format] if matches!(format.as_str(), "json" | "markdown") => (format.as_str(), None),
        [path] => ("markdown", Some(path.as_str())),
        [format, path] if matches!(format.as_str(), "json" | "markdown") => {
            (format.as_str(), Some(path.as_str()))
        }
        _ => return Err("Use /export [json|markdown] [path].".into()),
    };
    let suffix = if format == "json" { "json" } else { "md" };
    let path = path
        .map(str::to_owned)
        .unwrap_or_else(|| format!("artifacts/session-{id}.{suffix}"));
    if Path::new(&path).file_name().is_none() {
        return Err("Export requires a filename.".into());
    }
    Ok((format.into(), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_command_keeps_python_formats_and_explicit_workspace_paths() {
        for (args, format, path) in [
            (vec![], "markdown", "artifacts/session-source.md"),
            (vec!["json"], "json", "artifacts/session-source.json"),
            (vec!["记录😀.md"], "markdown", "记录😀.md"),
            (
                vec!["json", "artifacts/记录😀.json"],
                "json",
                "artifacts/记录😀.json",
            ),
        ] {
            let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert_eq!(
                export_arguments(&args, "source").unwrap(),
                (format.into(), path.into())
            );
        }
        assert!(export_arguments(&["html".into(), "file.html".into()], "source").is_err());
    }
}
