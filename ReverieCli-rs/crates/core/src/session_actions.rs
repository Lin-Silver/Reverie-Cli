use crate::{Kernel, Result, string};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
#[path = "session_actions/view_tests.rs"]
mod view_tests;

impl Kernel {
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
        if action == "exportSession" {
            let transcript = self.session_store()?.export_transcript(id)?;
            return Ok(("session.exported", render_export(transcript, payload)?));
        }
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

    fn dispatch(kernel: &mut Kernel, action: &str, payload: Value) -> Value {
        serde_json::to_value(kernel.dispatch(reverie_protocol::Request {
            id: json!(action),
            action: action.into(),
            payload,
        }))
        .unwrap()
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
