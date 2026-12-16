use super::{PanelKind, Tui, display_text};
use reverie_core::Result;
use serde_json::json;

impl Tui {
    pub(super) async fn lsp_command(&mut self, args: &[String]) -> Result<()> {
        if args.first().is_some_and(|arg| arg == "help") {
            self.screen.print("/context lsp status\n/context lsp review <server-id>\n/context lsp trust <server-id> (explicit fixed-identity review)\n/context lsp enable|disable|revoke <server-id>\nTrust and enable are separate. No programs are installed. Plugin language services use their fixed plugin lease.")?;
            return Ok(());
        }
        let root = self.host.project_root()?;
        let status = self
            .request("getLspStatus", json!({"projectRoot":root}))
            .await?;
        let action = args.first().map(String::as_str).unwrap_or("status");
        if action == "status" {
            self.screen
                .print(&display_text(&serde_json::to_string_pretty(&status)?))?;
            return Ok(());
        }
        if !["review", "trust", "enable", "disable", "revoke"].contains(&action) {
            return Err("Unknown language service command; use /context lsp help.".into());
        }
        let id = args
            .get(1)
            .ok_or("Supply the exact server ID shown by /context lsp status.")?;
        let server = status["servers"].as_array()
            .and_then(|servers| servers.iter().find(|server| server["server_id"].as_str() == Some(id)))
            .ok_or("Local server ID not found. Plugin language services are managed by their plugin lease.")?;
        self.screen
            .print(&display_text(&serde_json::to_string_pretty(server)?))?;
        if action == "review" {
            return Ok(());
        }
        let mut payload = json!({"projectRoot":root,"serverId":id,"identitySha256":server["identity_sha256"],"authorizationRevision":server["authorization_revision"]});
        match action {
            "trust" => {
                if server["status"] == "missing_executable" {
                    return Err("Executable not found. Install/configure it explicitly before granting trust.".into());
                }
                payload["trusted"] = json!(true);
                self.panel(
                    PanelKind::LspConfirmation,
                    format!(
                        "Trust {id} at the reviewed identity? Enabling remains a separate action."
                    ),
                    vec![
                        "Cancel".into(),
                        "Trust the reviewed command and fixed identity".into(),
                    ],
                    payload,
                    false,
                );
            }
            "revoke" => {
                payload["trusted"] = json!(false);
                let reply = self.request("setLspTrust", payload).await?;
                self.screen
                    .print(&display_text(&serde_json::to_string_pretty(&reply)?))?;
            }
            _ => {
                payload["enabled"] = json!(action == "enable");
                let reply = self.request("setLspEnabled", payload).await?;
                self.screen
                    .print(&display_text(&serde_json::to_string_pretty(&reply)?))?;
            }
        }
        Ok(())
    }
}
