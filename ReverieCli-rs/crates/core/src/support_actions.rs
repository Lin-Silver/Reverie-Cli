use crate::{Kernel, Result};
use serde_json::{Value, json};

mod commands;
pub(crate) mod images;
pub(crate) use images::save_computer_image_receipt;

#[cfg(test)]
mod initialization_tests {
    use super::*;
    #[test]
    fn initialization_without_an_explicit_mode_keeps_the_default_command_catalogue() {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        crate::config::atomic_json(
            &kernel.config.path,
            &json!({"models":[],"auto_index":false}),
        )
        .unwrap();
        let reply = serde_json::to_value(kernel.dispatch(reverie_protocol::Request {
            id: json!("initialize-default"),
            action: "initialize".into(),
            payload: json!({}),
        }))
        .unwrap();
        assert_eq!(reply["type"], "state", "{reply}");
        assert_eq!(reply["state"]["commands"]["mode"], "reverie");
    }
}

impl Kernel {
    pub(crate) fn commands_payload(&mut self, session: Option<&str>) -> Result<Value> {
        let configuration = self.session_config(session, crate::models::SelectionUse::Catalog)?;
        let mut catalog = commands::catalog(&configuration)?;
        catalog["mode"] = json!(configuration["mode"].as_str().unwrap_or("reverie"));
        match crate::plugins::PluginStore::new(&self.app_root)?
            .leases(&self.project_root, &|| false)
        {
            Ok(leases) => crate::plugins::components::augment_commands(&mut catalog, &leases)?,
            Err(error) => {
                catalog["plugin_diagnostics"] =
                    json!([{"code":"plugin_commands_unavailable","message":error.to_string()}]);
            }
        }
        if configuration["mode"] == "writer" {
            let command = crate::modes::wstyle::command("list")?;
            if let Some(result) = crate::modes::wstyle::offline(
                &self.app_root,
                &self.project_root,
                &configuration,
                None,
                &command,
            )? {
                commands::append_writer_cards(&mut catalog, &result["data"]["items"]);
            }
        }
        Ok(catalog)
    }

    /// Search the requested database, not the workspace/session selection.
    pub(crate) fn handle_session_search(&self, payload: &Value) -> Result<(&'static str, Value)> {
        use crate::{config, project_storage, session::SessionStore};
        use std::path::Path;

        let assistant = match payload.get("assistantId") {
            None | Some(Value::Null) => false,
            Some(value) if value == "aio" => true,
            _ => return Err("Unknown assistant scope.".into()),
        };
        let query = payload["query"].as_str().unwrap_or_default().trim();
        if query.is_empty() {
            return Ok(("session.search", json!({"query":query,"results":[]})));
        }
        if query.len() > 4096 {
            return Err("Conversation search text is too long.".into());
        }
        let project = match payload.get("projectRoot") {
            None | Some(Value::Null) => self.project_root.clone(),
            Some(Value::String(value)) if !value.is_empty() => {
                config::canonical_project(Path::new(value))?
            }
            _ => return Err("Invalid conversation search project.".into()),
        };
        let (base, scope) = if assistant {
            (
                Some(crate::modes::aio::data_directory(&self.app_root)),
                json!({"assistant_id":"aio"}),
            )
        } else {
            let base = if project == self.project_root {
                Some(self.project_data_dir.clone())
            } else {
                project_storage::find_existing(&self.app_root.join(".reverie/projects"), &project)?
            };
            (base, config::workspace_metadata(&project))
        };
        let mut results = Vec::new();
        if let Some(base) = base
            && let Some(store) = SessionStore::open_read_only_scope(&base, scope)?
        {
            results = store.search_sessions(
                query,
                payload["limit"].as_i64().unwrap_or(50),
                payload["offset"].as_i64().unwrap_or(0),
            )?;
        }
        Ok(("session.search", json!({"query":query,"results":results})))
    }

    pub(crate) fn handle_support(
        &mut self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        match action {
            "listCommands" => {
                let session = payload["sessionId"].as_str().filter(|id| !id.is_empty());
                let commands = self.commands_payload(session)?;
                Ok(("commands", json!({"commands":commands})))
            }
            "resolveComputerImage" => {
                let project = self.project_root.clone();
                let assistant = self.assistant_mode;
                let root = if assistant {
                    crate::modes::aio::data_directory(&self.app_root)
                } else {
                    self.project_data_dir.clone()
                };
                let resolved =
                    images::resolve(&root, &project, assistant, payload, self.session_store()?)?;
                Ok(("computer.image", resolved))
            }
            _ => Err(format!("Unknown support action: {action}").into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reverie_protocol::Request;
    use serde_json::Map;

    #[test]
    fn support_actions_expose_search_and_commands_through_the_registered_kernel() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let mut kernel = Kernel::with_app_root(project, directory.path().join("app")).unwrap();
        let page = kernel
            .session_store()
            .unwrap()
            .create(Some("search owner"), Map::new())
            .unwrap();
        kernel
            .session_store()
            .unwrap()
            .append(
                &page.id,
                "search-seed",
                &[json!({"role":"user","content":"early needle 中文😀"})],
            )
            .unwrap();
        let reply = kernel.dispatch(Request {
            id: json!(1),
            action: "searchSessions".into(),
            payload: json!({"query":" needle "}),
        });
        let reply = serde_json::to_value(reply).unwrap();
        assert_eq!(reply["type"], "session.search", "{reply}");
        assert_eq!(reply["query"], "needle");
        assert_eq!(reply["results"][0]["session_id"], page.id);
        assert_eq!(reply["results"][0]["text"], "early needle 中文😀");
        let reply = serde_json::to_value(kernel.dispatch(Request {
            id: json!(2),
            action: "listCommands".into(),
            payload: json!({}),
        }))
        .unwrap();
        assert_eq!(reply["type"], "commands", "{reply}");
        assert_eq!(reply["commands"]["legacy_topics"]["total"], 55);
        assert!(
            reply["commands"]["items"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        );
    }

    #[test]
    fn command_catalog_treats_only_empty_session_id_as_omitted() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let mut kernel = Kernel::with_app_root(project, directory.path().join("app")).unwrap();
        let invoke = |kernel: &mut Kernel, payload| {
            serde_json::to_value(kernel.dispatch(Request {
                id: json!("catalogue"),
                action: "listCommands".into(),
                payload,
            }))
            .unwrap()
        };
        let omitted = invoke(&mut kernel, json!({}));
        assert_eq!(omitted["type"], "commands", "{omitted}");
        assert_eq!(invoke(&mut kernel, json!({"sessionId":null})), omitted);
        assert_eq!(invoke(&mut kernel, json!({"sessionId":""})), omitted);
        let whitespace = invoke(&mut kernel, json!({"sessionId":" "}));
        assert_eq!(whitespace["type"], "error", "{whitespace}");
        assert_eq!(whitespace["error"], "Invalid conversation identifier.");
    }

    #[test]
    fn command_catalog_uses_the_saved_conversation_writer_mode_and_valid_native_cards() {
        let directory = tempfile::tempdir().unwrap();
        let project = directory.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let mut kernel = Kernel::with_app_root(project, directory.path().join("app")).unwrap();
        let mut snapshot = crate::models::capture(&kernel.scoped_effective().unwrap());
        snapshot["settings"]["mode"] = json!("writer");
        let page = kernel
            .session_store()
            .unwrap()
            .create(None, Map::from_iter([("runtime_config".into(), snapshot)]))
            .unwrap();
        let reply = serde_json::to_value(kernel.dispatch(Request {
            id: json!(1),
            action: "listCommands".into(),
            payload: json!({"sessionId":page.id}),
        }))
        .unwrap();
        assert_eq!(reply["type"], "commands", "{reply}");
        assert_eq!(reply["commands"]["mode"], "writer");
        assert!(
            reply["commands"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("wstyle:"))
                    && item["available"] == true)
        );
    }
}
