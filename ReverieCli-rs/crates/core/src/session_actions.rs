use crate::{Kernel, Result, config, modes, project_storage, session::SessionStore, string};
use serde_json::{Value, json};
use std::path::Path;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
#[path = "session_actions/view_tests.rs"]
mod view_tests;

impl Kernel {
    pub(crate) fn handle_session_export(&self, payload: &Value) -> Result<(&'static str, Value)> {
        let id = string(payload, "sessionId")?;
        let assistant = match payload.get("assistantId") {
            None | Some(Value::Null) => false,
            Some(value) if value == "aio" => true,
            _ => return Err("Unknown assistant scope.".into()),
        };
        let project = match payload.get("projectRoot") {
            None | Some(Value::Null) => self.project_root.clone(),
            Some(Value::String(root)) if !root.is_empty() => {
                config::canonical_project(Path::new(root))?
            }
            _ => return Err("Invalid export project.".into()),
        };
        let (base, scope) = if assistant {
            let base = modes::aio::read_only_data_directory(&self.app_root)?;
            SessionStore::check_closed_export_schema(&base.join("conversations.sqlite3"))?;
            (base, json!({"assistant_id":"aio"}))
        } else {
            let parent = self.app_root.join(".reverie/projects");
            let base = project_storage::find_existing_exact(&parent, &project)?
                .ok_or("Conversation not found in the requested project.")?;
            (base, config::workspace_metadata(&project))
        };
        let store = SessionStore::open_read_only_scope(&base, scope)?
            .ok_or("Conversation not found in the requested scope.")?;
        let transcript = store.export_scoped_transcript(id)?;
        Ok(("session.exported", render_export(transcript, payload)?))
    }

    /// Reject an ordinary cross-owner request before it can select or allocate a project.
    pub(crate) fn preflight_transcript_mutation(
        &self,
        action: &str,
        payload: &Value,
    ) -> Result<()> {
        if !matches!(action, "forkSession" | "rewindSession") || payload["assistantId"] == "aio" {
            return Ok(());
        }
        if !payload["assistantId"].is_null() {
            return Err("Unknown assistant scope.".into());
        }
        let id = string(payload, "sessionId")?;
        let revision = payload["revision"]
            .as_i64()
            .ok_or("Conversation revision is required.")?;
        if (action == "rewindSession" || !payload["messageCount"].is_null())
            && payload["messageCount"].as_i64().is_none()
        {
            return Err("messageCount must be an integer.".into());
        }
        if action == "rewindSession" && payload["confirmed"] != true {
            return Err("Rewinding a conversation requires explicit confirmation.".into());
        }
        let project = match payload.get("projectRoot") {
            None | Some(Value::Null) => self.project_root.clone(),
            Some(Value::String(root)) if !root.is_empty() => {
                config::canonical_project(Path::new(root))?
            }
            _ => return Err("Invalid transcript project.".into()),
        };
        let base = project_storage::find_existing_exact(
            &self.app_root.join(".reverie/projects"),
            &project,
        )?
        .ok_or("Conversation not found in the requested project.")?;
        let store =
            SessionStore::open_read_only_scope(&base, config::workspace_metadata(&project))?
                .ok_or("Conversation not found in the requested project.")?;
        store.preflight_ordinary_transcript(id, revision)
    }

    pub(super) fn handle_transcript(
        &mut self,
        action: &str,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        self.handle_transcript_with_cancel(action, payload, &CancellationToken::new())
    }

    pub(crate) fn handle_transcript_with_cancel(
        &mut self,
        action: &str,
        payload: &Value,
        cancel: &CancellationToken,
    ) -> Result<(&'static str, Value)> {
        if cancel.is_cancelled() {
            return Err("Session operation cancelled before changing the transcript.".into());
        }
        let id = string(payload, "sessionId")?;
        let revision = payload["revision"]
            .as_i64()
            .ok_or("Conversation revision is required.")?;
        let page = if action == "forkSession" {
            let count = payload
                .get("messageCount")
                .filter(|value| !value.is_null())
                .map(|value| value.as_i64().ok_or("messageCount must be an integer."))
                .transpose()?;
            let workspace = self.project_root.clone();
            self.session_store()?.fork_transcript(
                id,
                revision,
                count,
                payload["name"].as_str(),
                Some(&workspace),
            )?
        } else {
            self.session_store()?.rewind_transcript(
                id,
                revision,
                payload["messageCount"]
                    .as_i64()
                    .ok_or("messageCount must be an integer.")?,
                payload["confirmed"] == true,
            )?
        };
        if !self.assistant_mode {
            let sync = (|| -> Result<()> {
                let transcript = self.session_store()?.export_transcript(&page.id)?;
                let messages = transcript["messages"]
                    .as_array()
                    .ok_or("Stored transcript messages are invalid.")?;
                let visible = crate::views::visible_view_references(messages);
                let store = self.view_store()?.with_cancellation(cancel.clone());
                if action == "forkSession" {
                    store.fork_session(id, &page.id, &visible)
                } else {
                    store.restrict_visible(&page.id, &visible)
                }
            })();
            if let Err(error) = sync {
                return Err(format!("Transcript already committed for session {} at revision {}; view synchronization did not complete: {error}. Earlier commits were retained; do not automatically repeat this operation.", page.id, page.revision).into());
            }
        }
        self.view_session = Some(page.id.clone());
        let skills = self.skills_state(Some(&page.id), false)?;
        Ok((
            "session.updated",
            json!({"session":page,"sessions":self.session_store()?.list()?,"skills":skills}),
        ))
    }

    pub(crate) fn handle_delete_sessions(
        &mut self,
        action: &str,
        payload: &Value,
        cancel: &CancellationToken,
    ) -> Result<(&'static str, Value)> {
        if payload["confirmed"] != true {
            return Err("Deleting sessions requires confirmed=true.".into());
        }
        let ids = if action == "deleteSession" {
            vec![string(payload, "sessionId")?.to_owned()]
        } else {
            payload["sessionIds"]
                .as_array()
                .ok_or("sessionIds must be an array.")?
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_owned)
                        .ok_or("Session identifier must be text.")
                })
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        if ids.is_empty() {
            return Err("At least one session id is required.".into());
        }
        for id in &ids {
            self.session_store()?.page(id, None, 1)?;
            if id == "aio-mainline" {
                return Err("The persistent AiO mainline cannot be deleted.".into());
            }
        }
        let mut committed = Vec::new();
        for id in &ids {
            if cancel.is_cancelled() {
                return Err(format!("Session deletion cancelled; committed session deletions {committed:?} were retained.").into());
            }
            self.session_store()?.delete(id)?;
            committed.push(id.clone());
            if self.view_session.as_ref() == Some(id) {
                self.view_session = None;
            }
            if !self.assistant_mode {
                let cleanup = self
                    .view_store()
                    .and_then(|store| store.with_cancellation(cancel.clone()).delete_session(id));
                if let Err(error) = cleanup {
                    return Err(format!("Session deletion already committed for {committed:?}; view cleanup did not complete: {error}. Retained cleanup requires explicit retry; no transcript was restored.").into());
                }
            }
        }
        Ok((
            if action == "deleteSession" {
                "session.updated"
            } else {
                "sessions.deleted"
            },
            json!({"deleted_session_ids":ids,"session":null,"sessions":self.session_store()?.list()?}),
        ))
    }
}

fn render_export(mut transcript: Value, payload: &Value) -> Result<Value> {
    let format = payload["format"].as_str().unwrap_or("markdown");
    let extension = match format {
        "json" => "json",
        "markdown" => "md",
        _ => return Err("Export format must be markdown or json.".into()),
    };
    let default = format!("session-{}.{}", string(&transcript, "id")?, extension);
    let filename = payload["filename"].as_str().unwrap_or(&default);
    if filename.is_empty() || matches!(filename, "." | "..") || filename.contains(['/', '\\']) {
        return Err("Export filename must contain a single filename.".into());
    }
    let mut companions = Vec::new();
    if let Some(records) = transcript["assistant_records"].as_object_mut()
        && let Some(events) = records.remove("events")
    {
        let events = events.as_array().ok_or("AiO events must be an array.")?;
        let mut content = String::new();
        for event in events {
            content.push_str(&serde_json::to_string(event)?);
            content.push('\n');
        }
        let event_filename = format!("{filename}.aio-events.jsonl");
        records.insert("events_file".into(), json!(event_filename));
        companions.push(json!({"filename":event_filename,"content":content}));
    }
    let content = if format == "json" {
        serde_json::to_string_pretty(&transcript)?
    } else {
        let mut content = format!("# {}\n\n", string(&transcript, "name")?);
        for message in transcript["messages"]
            .as_array()
            .ok_or("Exported messages must be an array.")?
        {
            let role = match message["role"].as_str().unwrap_or("message") {
                "assistant" => "Reverie".to_owned(),
                role => {
                    let mut characters = role.chars();
                    characters
                        .next()
                        .map(|first| first.to_uppercase().collect::<String>() + characters.as_str())
                        .unwrap_or_default()
                }
            };
            let text = match message["content"].as_str() {
                Some(text) => text.to_owned(),
                // A structured value is literal JSON, not assistant Markdown. JSON
                // string newlines are escaped, so even embedded tilde/backtick
                // sequences cannot become a standalone closing fence.
                None if message["content"].is_array() || message["content"].is_object() => {
                    format!(
                        "~~~json\n{}\n~~~",
                        serde_json::to_string_pretty(&message["content"])?
                    )
                }
                None => serde_json::to_string_pretty(&message["content"])?,
            };
            content.push_str(&format!("## {role}\n\n{text}\n\n"));
        }
        let mut history = transcript.clone();
        history.as_object_mut().unwrap().remove("messages");
        content.push_str("## Configuration and task history\n\n```json\n");
        content.push_str(&serde_json::to_string_pretty(&history)?);
        content.push_str("\n```\n");
        content
    };
    Ok(
        json!({"filename":filename,"content":content,"companions":companions,
        "message_count":transcript["message_count"],"revision":transcript["revision"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript() -> Value {
        json!({"id":"source","name":"完整记录😀","message_count":73,"revision":4,
            "messages":[{"role":"user","content":"first"},{"role":"assistant","content":[{"type":"image","path":"image.png"}]}],
            "transcript_records":[{"payload":" {\"role\":\"user\",\"content\":\"first\"} "}],
            "assistant_records":{"events":[{"sequence":1,"payload":{"text":"中文😀"}}],"tasks":[],"segments":[]}})
    }

    #[test]
    fn export_keeps_raw_records_and_python_aio_companion_names() {
        let output = render_export(
            transcript(),
            &json!({"format":"json","filename":"chosen.json"}),
        )
        .unwrap();
        let exported: Value = serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
        assert_eq!(
            exported["transcript_records"],
            transcript()["transcript_records"]
        );
        assert_eq!(
            exported["assistant_records"]["events_file"],
            "chosen.json.aio-events.jsonl"
        );
        assert!(exported["assistant_records"].get("events").is_none());
        let events = output["companions"][0]["content"].as_str().unwrap();
        assert_eq!(events.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<Value>(events).unwrap()["payload"]["text"],
            "中文😀"
        );
        assert_eq!(output["message_count"], 73);
    }

    #[test]
    fn markdown_retains_structured_content_and_complete_history() {
        let output = render_export(transcript(), &json!({})).unwrap();
        assert_eq!(output["filename"], "session-source.md");
        let content = output["content"].as_str().unwrap();
        for expected in [
            "# 完整记录😀",
            "## User",
            "## Reverie",
            "image.png",
            "transcript_records",
            "session-source.md.aio-events.jsonl",
        ] {
            assert!(content.contains(expected), "Missing {expected}");
        }
        assert!(render_export(transcript(), &json!({"format":"html"})).is_err());
        assert!(render_export(transcript(), &json!({"filename":"../outside.json"})).is_err());
        assert!(render_export(transcript(), &json!({"filename":".."})).is_err());
    }

    #[test]
    fn markdown_fences_existing_structured_content_as_json() {
        for value in [
            json!([{"type":"text","text":"中文😀\n**bold**\n[example](https://example.invalid)\n```\n~~~"}]),
            json!({"title":"two spaces  stay", "nested":{"markdown":"````` and ~~~~~\n## Heading"}}),
            json!([]),
            json!({}),
        ] {
            let transcript = json!({"id":"ordinary","name":"Fixture","message_count":2,"revision":4,
                "messages":[{"role":"assistant","content":value.clone()},{"role":"user","content":"ordinary follow-up"}],
                "transcript_records":[{"payload":"preserve original"}]});
            let output = render_export(transcript.clone(), &json!({})).unwrap();
            let text = output["content"].as_str().unwrap();
            let expected = format!(
                "## Reverie\n\n~~~json\n{}\n~~~\n\n## User\n\nordinary follow-up\n\n",
                serde_json::to_string_pretty(&value).unwrap()
            );
            assert!(
                text.contains(&expected),
                "structured content is not one literal JSON block"
            );
            let body = text
                .split_once("~~~json\n")
                .unwrap()
                .1
                .split_once("\n~~~\n")
                .unwrap()
                .0;
            assert_eq!(serde_json::from_str::<Value>(body).unwrap(), value);
            assert!(
                !body
                    .lines()
                    .any(|line| line.trim_start().starts_with("~~~"))
            );
            assert!(text.contains("preserve original"));
            assert_eq!(output["message_count"], 2);
            assert_eq!(output["revision"], 4);
            assert_eq!(output["companions"], json!([]));
            let json_output = render_export(transcript.clone(), &json!({"format":"json"})).unwrap();
            // The existing ordinary JSON renderer materializes a null assistant
            // record field when missing. Preserve that wire shape, not a new one.
            let mut expected_json = transcript;
            expected_json["assistant_records"] = Value::Null;
            assert_eq!(
                serde_json::from_str::<Value>(json_output["content"].as_str().unwrap()).unwrap(),
                expected_json
            );
        }
    }

    #[test]
    fn markdown_keeps_ordinary_strings_and_scalar_content_in_the_original_format() {
        let transcript = json!({"id":"ordinary","name":"Fixture","message_count":5,"revision":4,
            "messages":[{"role":"user","content":"# Markdown\n\n```text\n  exact  \n```"},{"role":"assistant","content":null},
            {"role":"user","content":false},{"role":"assistant","content":0},{"role":"user","content":""}]});
        let output = render_export(transcript, &json!({})).unwrap();
        let text = output["content"].as_str().unwrap();
        assert!(text.starts_with("# Fixture\n\n## User\n\n# Markdown\n\n```text\n  exact  \n```\n\n## Reverie\n\nnull\n\n## User\n\nfalse\n\n## Reverie\n\n0\n\n## User\n\n\n\n## Configuration and task history"));
        assert!(!text.contains("~~~json"));
    }

    fn dispatch(kernel: &mut Kernel, action: &str, payload: Value) -> Value {
        serde_json::to_value(kernel.dispatch(reverie_protocol::Request {
            id: json!(action),
            action: action.into(),
            payload,
        }))
        .unwrap()
    }

    #[test]
    fn exporting_another_project_keeps_the_active_workspace_and_session() {
        let app = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(a.path().into(), app.path().into()).unwrap();
        let a_session = dispatch(&mut kernel, "createSession", json!({"name":"A session"}));
        let a_id = a_session["session"]["id"].as_str().unwrap();
        assert_eq!(kernel.view_session.as_deref(), Some(a_id));
        let mut source = Kernel::with_app_root(b.path().into(), app.path().into()).unwrap();
        let b_session = dispatch(&mut source, "createSession", json!({"name":"B session"}));
        let b_id = b_session["session"]["id"].as_str().unwrap();
        let message = json!({"role":"user","content":"B only:\r\n中文😀"});
        source
            .session_store()
            .unwrap()
            .append(b_id, "b-message", std::slice::from_ref(&message))
            .unwrap();
        drop(source);

        let exported = dispatch(
            &mut kernel,
            "exportSession",
            json!({
                "projectRoot": b.path(),"sessionId":b_id,"format":"json"
            }),
        );
        assert_eq!(exported["type"], "session.exported", "{exported}");
        let content: Value = serde_json::from_str(exported["content"].as_str().unwrap()).unwrap();
        assert_eq!(content["id"], b_id);
        assert_eq!(
            content["metadata"]["workspace_path"],
            json!(crate::config::canonical_project(b.path()).unwrap())
        );
        assert_eq!(content["messages"], json!([message]));
        assert_eq!(
            kernel.project_root,
            crate::config::canonical_project(a.path()).unwrap()
        );
        assert_eq!(kernel.view_session.as_deref(), Some(a_id));
        assert_eq!(
            kernel
                .session_store()
                .unwrap()
                .selected()
                .unwrap()
                .as_deref(),
            Some(a_id)
        );
        assert!(!kernel.assistant_mode);
    }

    #[test]
    fn missing_export_does_not_claim_or_select_its_workspace() {
        let app = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let missing_records = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(a.path().into(), app.path().into()).unwrap();
        let projects = app.path().join(".reverie/projects");
        let before = std::fs::read_dir(&projects).unwrap().count();
        let response = dispatch(
            &mut kernel,
            "exportSession",
            json!({
                "projectRoot": missing_records.path(), "sessionId":"nonexistent", "format":"json"
            }),
        );
        assert_eq!(response["type"], "error", "{response}");
        assert_eq!(std::fs::read_dir(&projects).unwrap().count(), before);
        assert!(!missing_records.path().join(".reverie").exists());
        assert_eq!(
            kernel.project_root,
            crate::config::canonical_project(a.path()).unwrap()
        );
        assert!(!app.path().join(".reverie/aio").exists());
    }

    #[test]
    fn export_rejects_an_explicit_foreign_conversation_owner() {
        let app = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let foreign = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        let created = dispatch(
            &mut kernel,
            "createSession",
            json!({"name":"Not this owner's records"}),
        );
        let id = created["session"]["id"].as_str().unwrap();
        let foreign_owner = crate::config::workspace_metadata(
            &crate::config::canonical_project(foreign.path()).unwrap(),
        );
        kernel
            .session_store()
            .unwrap()
            .db
            .execute(
                "UPDATE conversations SET metadata=? WHERE id=?",
                rusqlite::params![foreign_owner.to_string(), id],
            )
            .unwrap();
        let response = dispatch(
            &mut kernel,
            "exportSession",
            json!({"sessionId":id,"format":"json"}),
        );
        assert_eq!(
            response["type"], "error",
            "Wrong-owner content must not be exported"
        );
        assert!(response.get("content").is_none());
    }

    #[test]
    fn explicitly_exporting_shared_aio_preserves_the_active_ordinary_session() {
        let app = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(a.path().into(), app.path().into()).unwrap();
        let ordinary = dispatch(
            &mut kernel,
            "createSession",
            json!({"name":"Ordinary selection"}),
        );
        let ordinary_id = ordinary["session"]["id"].as_str().unwrap();
        let mut aio = crate::modes::aio::AioStore::open(app.path()).unwrap();
        let assistant = aio
            .sessions
            .create(Some("Shared assistant"), Default::default())
            .unwrap();
        drop(aio);
        let projects = app.path().join(".reverie/projects");
        let before = std::fs::read_dir(&projects).unwrap().count();
        let output = dispatch(
            &mut kernel,
            "exportSession",
            json!({
                "assistantId":"aio","projectRoot":b.path(),"sessionId":assistant.id,"format":"json"
            }),
        );
        assert_eq!(output["type"], "session.exported", "{output}");
        let content: Value = serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
        assert_eq!(content["metadata"]["assistant_id"], "aio");
        assert_eq!(content["assistant_records"]["mainline_id"], "aio-mainline");
        assert_eq!(std::fs::read_dir(projects).unwrap().count(), before);
        assert_eq!(
            kernel.project_root,
            crate::config::canonical_project(a.path()).unwrap()
        );
        assert_eq!(kernel.view_session.as_deref(), Some(ordinary_id));
        assert!(!kernel.assistant_mode);
    }

    #[test]
    fn exporting_closed_legacy_history_rejects_before_any_sqlite_sidecar_or_migration() {
        let app = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut active = Kernel::with_app_root(a.path().into(), app.path().into()).unwrap();
        let mut source = Kernel::with_app_root(b.path().into(), app.path().into()).unwrap();
        let session = dispatch(
            &mut source,
            "createSession",
            json!({"name":"Legacy fixture"}),
        );
        let id = session["session"]["id"].as_str().unwrap();
        let store = source.session_store().unwrap();
        let file = store.database_path.clone();
        store.db.pragma_update(None, "user_version", 6).unwrap();
        drop(source);

        let inventory = || {
            let mut entries = std::fs::read_dir(file.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect::<Vec<_>>();
            entries.sort();
            entries
        };
        let before = inventory();
        assert!(!file.with_extension("sqlite3-wal").exists());
        assert!(!file.with_extension("sqlite3-shm").exists());
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(&bytes[60..64], &6u32.to_be_bytes());
        let output = dispatch(
            &mut active,
            "exportSession",
            json!({"projectRoot":b.path(),"sessionId":id,"format":"json"}),
        );
        assert_eq!(output["type"], "error", "{output}");
        assert!(
            output["error"]
                .as_str()
                .unwrap()
                .contains("history normally")
        );
        assert_eq!(inventory(), before);
        assert_eq!(std::fs::read(file).unwrap(), bytes);
        assert_eq!(
            active.project_root,
            crate::config::canonical_project(a.path()).unwrap()
        );
    }

    #[test]
    fn exporting_live_wal_uses_sqlite_schema_and_records_not_stale_main_header() {
        let app = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut active = Kernel::with_app_root(a.path().into(), app.path().into()).unwrap();
        let mut source = Kernel::with_app_root(b.path().into(), app.path().into()).unwrap();
        let session = dispatch(
            &mut source,
            "createSession",
            json!({"name":"Live WAL fixture"}),
        );
        let id = session["session"]["id"].as_str().unwrap();
        let store = source.session_store().unwrap();
        let file = store.database_path.clone();
        store
            .db
            .pragma_update(None, "wal_autocheckpoint", 0)
            .unwrap();
        store.db.pragma_update(None, "user_version", 6).unwrap();
        store
            .db
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        store.db.pragma_update(None, "user_version", 7).unwrap();
        let message = json!({"role":"user","content":"committed only in WAL 中文😀"});
        store
            .append(id, "wal-message", std::slice::from_ref(&message))
            .unwrap();

        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(&bytes[60..64], &6u32.to_be_bytes());
        let wal = file.with_extension("sqlite3-wal");
        let wal_bytes = std::fs::read(&wal).unwrap();
        assert!(!wal_bytes.is_empty());
        let output = dispatch(
            &mut active,
            "exportSession",
            json!({"projectRoot":b.path(),"sessionId":id,"format":"json"}),
        );
        assert_eq!(output["type"], "session.exported", "{output}");
        let transcript: Value = serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
        assert_eq!(transcript["messages"], json!([message]));
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert_eq!(std::fs::read(&wal).unwrap(), wal_bytes);
    }

    #[test]
    fn rejected_public_transcript_does_not_allocate_or_change_the_active_project() {
        let app = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let unused = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(a.path().into(), app.path().into()).unwrap();
        let selected = dispatch(
            &mut kernel,
            "createSession",
            json!({"name":"Preserve selection"}),
        );
        let id = selected["session"]["id"].as_str().unwrap();
        let before = kernel.project_root.clone();
        let projects = app.path().join(".reverie/projects");
        let count = std::fs::read_dir(&projects).unwrap().count();
        let output = dispatch(
            &mut kernel,
            "forkSession",
            json!({
                "projectRoot":unused.path(), "sessionId":id, "revision":selected["session"]["revision"]
            }),
        );
        assert_eq!(output["type"], "error", "{output}");
        assert_eq!(kernel.project_root, before);
        assert_eq!(kernel.view_session.as_deref(), Some(id));
        assert_eq!(std::fs::read_dir(projects).unwrap().count(), count);
    }

    #[test]
    fn public_actions_use_global_raw_boundaries_and_revision_guards() {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        let created = dispatch(
            &mut kernel,
            "createSession",
            json!({"name":"Public transcript"}),
        );
        assert_eq!(created["type"], "session.created", "{created}");
        let id = created["session"]["id"].as_str().unwrap().to_owned();
        let messages = (0..73)
            .map(|index| json!({"role":"user","content":format!("Message {index} 中文😀"),"extension":{"index":index}}))
            .collect::<Vec<_>>();
        kernel
            .session_store()
            .unwrap()
            .append(&id, "public-transcript-seed", &messages)
            .unwrap();
        let page = dispatch(
            &mut kernel,
            "getSession",
            json!({"sessionId":id,"limit":60}),
        );
        assert_eq!(page["session"]["messages"].as_array().unwrap().len(), 60);
        assert_eq!(page["session"]["total"], 73);
        let revision = page["session"]["revision"].as_i64().unwrap();
        for payload in [
            json!({"sessionId":id}),
            json!({"sessionId":id,"revision":revision-1}),
        ] {
            let rejected = dispatch(&mut kernel, "forkSession", payload);
            assert_eq!(rejected["type"], "error", "{rejected}");
        }
        let exported = dispatch(
            &mut kernel,
            "exportSession",
            json!({"sessionId":id,"format":"json"}),
        );
        assert_eq!(exported["type"], "session.exported", "{exported}");
        let original: Value = serde_json::from_str(exported["content"].as_str().unwrap()).unwrap();
        assert_eq!(original["messages"], json!(messages));
        assert_eq!(original["transcript_records"].as_array().unwrap().len(), 73);
        let forked = dispatch(
            &mut kernel,
            "forkSession",
            json!({"sessionId":id,"revision":revision,"messageCount":13}),
        );
        assert_eq!(forked["type"], "session.updated", "{forked}");
        assert_eq!(forked["session"]["total"], 13);
        assert_eq!(forked["session"]["messages"], json!(messages[..13]));
        assert_ne!(forked["session"]["id"], id);
        let unconfirmed = dispatch(
            &mut kernel,
            "rewindSession",
            json!({"sessionId":id,"revision":revision,"messageCount":13}),
        );
        assert_eq!(unconfirmed["type"], "error", "{unconfirmed}");
        assert_eq!(
            kernel
                .session_store()
                .unwrap()
                .page(&id, None, 1)
                .unwrap()
                .revision,
            revision
        );
        let rewound = dispatch(
            &mut kernel,
            "rewindSession",
            json!({"sessionId":id,"revision":revision,"messageCount":13,"confirmed":true}),
        );
        assert_eq!(rewound["type"], "session.updated", "{rewound}");
        assert_eq!(rewound["session"]["total"], 13);
        assert_eq!(rewound["session"]["messages"], json!(messages[..13]));
        let archived = dispatch(
            &mut kernel,
            "exportSession",
            json!({"sessionId":id,"format":"json"}),
        );
        let archived: Value = serde_json::from_str(archived["content"].as_str().unwrap()).unwrap();
        assert_eq!(
            archived["history_versions"][0]["messages"],
            original["messages"]
        );
        assert_eq!(archived["history_versions"][0]["revision"], revision);
    }
}
