use super::*;
use crate::{Kernel, media_generation::MediaIdentity, support_actions::images::same_path};
use std::collections::{BTreeMap, HashSet};

impl Kernel {
    pub(crate) fn resolve_generated_media(
        &mut self,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        use base64::{Engine, engine::general_purpose::STANDARD};

        let root = payload["projectRoot"]
            .as_str()
            .ok_or("Missing media project.")?;
        let session = payload["sessionId"]
            .as_str()
            .ok_or("Missing media session.")?;
        let file = payload["file"].as_str().ok_or("Missing media file.")?;
        if !same_path(&self.project_root, Path::new(root))
            || payload["assistantId"] != json!(self.assistant_mode.then_some("aio"))
        {
            return Err("Media belongs to a different workspace or assistant.".into());
        }
        let (artifact, bytes) = self.read_selected_media(session, file)?;
        Ok((
            "generated.media",
            json!({
                "projectRoot": root, "sessionId": session, "assistantId": payload["assistantId"],
                "artifact": artifact, "bytes": STANDARD.encode(bytes)
            }),
        ))
    }

    // A file link carries no trusted run or tool id. Resolve it in the selected
    // transcript, including turns outside the most recent public page.
    pub fn read_selected_media(
        &mut self,
        session: &str,
        relative_path: &str,
    ) -> Result<(crate::media_generation::MediaArtifact, Vec<u8>)> {
        validate_id(session)?;
        let (run, call, revision) = {
            let store = self
                .sessions
                .as_ref()
                .ok_or("Restore the media session first.")?;
            let mut query = store.db.prepare(include_str!("media_link.sql"))?;
            let mut rows = query.query(params![session, relative_path])?;
            let row = rows
                .next()?
                .ok_or("Generated link not found in the selected session.")?;
            let owner = (
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            );
            if rows.next()?.is_some() {
                return Err("Ambiguous generated link in the selected session.".into());
            }
            owner
        };
        let verified = self.read_generated_media(session, &run, &call, relative_path)?;
        let store = self.sessions.as_ref().ok_or("Media session closed.")?;
        let unchanged: bool = store.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations c JOIN navigation n ON n.value=c.id
             WHERE n.key='selected' AND c.id=? AND c.deleted=0 AND c.revision=?)",
            params![session, revision],
            |row| row.get(0),
        )?;
        if !unchanged {
            return Err("Selected media session changed during read.".into());
        }
        Ok(verified)
    }

    // Use the already restored store. Opening or initializing a new workspace here
    // would turn a missing owner into a write on a read path.
    pub(crate) fn saved_media_call(
        &mut self,
        session: &str,
        run: &str,
        call: &str,
    ) -> Result<(MediaIdentity, Value, Value)> {
        validate_id(session)?;
        if self.view_session.as_deref().is_some_and(|id| id != session) {
            return Err("Generated link belongs to a different session view.".into());
        }
        validate_id(run)?;
        let data = if self.assistant_mode {
            crate::modes::aio::data_directory(&self.app_root)
        } else {
            self.project_data_dir.clone()
        };
        let store = self
            .sessions
            .as_mut()
            .ok_or("Restore the media session first.")?;
        if !same_path(&store.database_path, &data.join("conversations.sqlite3")) {
            return Err("Media session store belongs to another workspace.".into());
        }
        let tx = store.db.transaction()?;
        let (metadata, execution, request, result): (String, String, String, String) = tx
            .query_row(
                "SELECT c.metadata,r.execution_root,r.request,r.result FROM conversations c
             JOIN task_runs r ON r.session_id=c.id
             JOIN navigation n ON n.key='selected' AND n.value=c.id
             WHERE c.id=? AND c.deleted=0 AND r.id=? AND r.state='completed'",
                params![session, run],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .ok_or("Completed media run not found in this session.")?;
        let metadata: Value = serde_json::from_str(&metadata)?;
        let request: Value = serde_json::from_str(&request)?;
        let result: Value = serde_json::from_str(&result)?;
        let assistant = self.assistant_mode.then_some("aio");
        let project = &self.project_root;
        if !metadata.is_object()
            || metadata["assistant_id"] != json!(assistant)
            || request["assistantId"] != json!(assistant)
            || (!self.assistant_mode
                && (metadata["workspace_id"]
                    != config::workspace_metadata(project)["workspace_id"]
                    || !metadata["workspace_path"]
                        .as_str()
                        .is_some_and(|p| same_path(Path::new(p), project))))
            || request["projectRoot"] != json!(project)
            || !Path::new(&execution).is_absolute()
            || request["executionRoot"] != execution
            || request["sessionId"] != session
            || request.get("runId").is_some_and(|id| id != run)
            || request["_native_started"] != true
            || result["success"] != true
            || result["state"] != "completed"
            || result["session_id"] != session
            || result["run_id"] != run
        {
            return Err("Saved media run or conversation owner differs.".into());
        }
        let identity = MediaIdentity {
            project_root: project.clone(),
            execution_root: execution.into(),
            data_root: data,
            session_id: session.into(),
            run_id: run.into(),
            call_id: call.into(),
            assistant_id: assistant.map(str::to_owned),
        };
        let (function, body) = saved_result(&tx, &identity)?;
        tx.commit()?;
        Ok((identity, function, body))
    }
}

// Keep only the current declaration and its contiguous tools. A tool id may be
// reused in another turn, so identify the result by all seven owner fields.
fn saved_result(db: &Connection, owner: &MediaIdentity) -> Result<(Value, Value)> {
    let identity = serde_json::to_value(owner)?;
    let mut query = db.prepare(include_str!("media_messages.sql"))?;
    let mut rows = query.query([&owner.session_id])?;
    let mut declaration: Option<(i64, Value, String)> = None;
    let mut tools = Vec::new();
    let mut target = None;
    let mut found = None;
    loop {
        let row = rows.next()?;
        let mut current = None;
        if let Some(row) = row {
            let sequence: i64 = row.get(0)?;
            let payload: String = row.get(1)?;
            if digest(&payload) != row.get::<_, String>(2)? {
                return Err("Stored message digest differs.".into());
            }
            let wire: String = row.get(3)?;
            let message: Value = serde_json::from_str(&wire)?;
            let hash = digest(&format!("[{wire}]"));
            if message["role"] == "tool" {
                if message["tool_call_id"] == owner.call_id
                    && let Some(body) = message["content"]
                        .as_str()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    && body["data"]["media"]["identity"] == identity
                {
                    if found.is_some() || target.is_some() {
                        return Err("Ambiguous media tool result.".into());
                    }
                    target = Some((tools.len(), body));
                }
                tools.push((sequence, message, hash));
                continue;
            }
            if message["role"] == "assistant" {
                current = Some((sequence, message, hash));
            }
        }
        if let Some((index, body)) = target.take() {
            let (sequence, message, hash) =
                declaration.take().ok_or("Missing media declaration.")?;
            let calls = message["tool_calls"]
                .as_array()
                .ok_or("Missing media tool calls.")?;
            let mut ids = HashSet::new();
            if calls.len() != tools.len() {
                return Err("Incomplete media tool batch.".into());
            }
            for (n, (call, (seq, reply, _))) in calls.iter().zip(&tools).enumerate() {
                let id = call["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Missing tool id.")?;
                if !ids.insert(id)
                    || call["type"] != "function"
                    || !call["function"]["name"].is_string()
                    || reply["tool_call_id"] != id
                    || reply["name"] != call["function"]["name"]
                    || sequence.checked_add(n as i64 + 1) != Some(*seq)
                {
                    return Err("Stored tools do not match their declaration.".into());
                }
            }
            check_events(db, owner, &hash, &tools, index)?;
            found = Some((calls[index]["function"].clone(), body));
        }
        if row.is_none() {
            break;
        }
        declaration = current;
        tools.clear();
    }
    found.ok_or_else(|| "Original media call result not found.".into())
}

fn check_events(
    db: &Connection,
    owner: &MediaIdentity,
    declaration: &str,
    tools: &[(i64, Value, String)],
    index: usize,
) -> Result<()> {
    let run = &owner.run_id;
    let events = db
        .prepare(include_str!("media_events.sql"))?
        .query_map(params![owner.session_id, run], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let prefix = format!("{run}:tool:");
    let mut matching = events
        .iter()
        .filter(|(_, hash)| hash == &tools[index].2)
        .filter_map(|(id, _)| id.strip_prefix(&prefix));
    let (iteration, _) = matching
        .next()
        .and_then(|id| id.split_once(':'))
        .ok_or("Missing final media event.")?;
    let number = iteration.parse::<u32>()?;
    if matching.next().is_some()
        || number >= 64
        || number.to_string() != iteration
        || !events
            .iter()
            .any(|(id, hash)| id == &format!("{run}:assistant:{iteration}") && hash == declaration)
    {
        return Err("Media event cannot be bound to its original turn.".into());
    }
    let batch = format!("{prefix}{iteration}:");
    let mut ordered = BTreeMap::new();
    for (id, hash) in &events {
        if let Some(raw) = id.strip_prefix(&batch) {
            let key = raw.parse::<usize>()?;
            if key.to_string() != raw {
                return Err("Invalid tool event index.".into());
            }
            ordered.insert(key, hash);
        }
    }
    if ordered.values().copied().ne(tools.iter().map(|t| &t.2)) {
        return Err("Final media tool events differ from the transcript.".into());
    }
    Ok(())
}
