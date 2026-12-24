//! Persist text guidance independently of the transcript until the run reaches
//! a safe boundary. Merely opening a conversation does not replay guidance.

use super::{SessionStore, digest, now};
use crate::{Kernel, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use uuid::Uuid;

const MAX_STEERING_BYTES: usize = 16 * 1024;
const MAX_PENDING: i64 = 8;
const MAX_SESSION_PENDING: i64 = 32;

impl SessionStore {
    pub(crate) fn enqueue_steering(
        &mut self,
        session: &str,
        run: &str,
        text: &str,
    ) -> Result<String> {
        if text.trim().is_empty() || text.len() > MAX_STEERING_BYTES {
            return Err("Guidance must contain text and fit within 16 KiB.".into());
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Waiting on the owner is still a live run. Keep the new text
        // durable, but do not consume it until the run is actually running.
        running_message_count(&tx, session, run, true)?;
        // Additive, lazy table: normal opens and Python schema-7 readers are
        // unaffected until the first explicit enqueue.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS native_prompt_steering (
                sequence INTEGER PRIMARY KEY,
                id TEXT NOT NULL UNIQUE,
                session_id TEXT NOT NULL REFERENCES conversations(id),
                run_id TEXT NOT NULL REFERENCES task_runs(id),
                text TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS native_prompt_steering_owner
                ON native_prompt_steering(session_id,run_id,sequence);",
        )?;
        let queued: i64 = tx.query_row(
            "SELECT COUNT(*) FROM native_prompt_steering WHERE session_id=? AND run_id=?",
            params![session, run],
            |row| row.get(0),
        )?;
        if queued >= MAX_PENDING {
            return Err("This run already has eight pending guidance messages.".into());
        }
        let session_queued: i64 = tx.query_row(
            "SELECT COUNT(*) FROM native_prompt_steering WHERE session_id=?",
            [session],
            |row| row.get(0),
        )?;
        if session_queued >= MAX_SESSION_PENDING {
            return Err("This conversation has too many unsent guidance messages.".into());
        }
        let id = Uuid::new_v4().simple().to_string();
        tx.execute(
            "INSERT INTO native_prompt_steering(id,session_id,run_id,text) VALUES (?,?,?,?)",
            params![id, session, run, text],
        )?;
        tx.commit()?;
        Ok(id)
    }

    fn discard_terminal_steering(&mut self, session: &str, id: &str) -> Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !table_exists(&tx)? {
            return Ok(false);
        }
        let state: Option<String> = tx
            .query_row(
                "SELECT r.state FROM native_prompt_steering s
             JOIN conversations c ON c.id=s.session_id
             JOIN task_runs r ON r.id=s.run_id AND r.session_id=s.session_id
             WHERE s.id=? AND s.session_id=? AND c.deleted=0",
                params![id, session],
                |row| row.get(0),
            )
            .optional()?;
        let Some(state) = state else {
            return Ok(false);
        };
        if !matches!(
            state.as_str(),
            "completed" | "cancelled" | "failed" | "interrupted"
        ) {
            return Err(
                "Stop or finish the original run before removing its unsent guidance.".into(),
            );
        }
        let discarded = tx.execute(
            "DELETE FROM native_prompt_steering WHERE session_id=? AND id=?",
            params![session, id],
        )? == 1;
        tx.commit()?;
        Ok(discarded)
    }

    pub(crate) fn unsent_steering(&self, session: &str) -> Result<Vec<Value>> {
        if !table_exists(&self.db)? {
            return Ok(Vec::new());
        }
        let mut query = self.db.prepare(
            "SELECT s.id,s.run_id,s.text,r.state FROM native_prompt_steering s
             JOIN conversations c ON c.id=s.session_id
             JOIN task_runs r ON r.id=s.run_id AND r.session_id=s.session_id
             WHERE s.session_id=? AND c.deleted=0 ORDER BY s.sequence",
        )?;
        Ok(query
            .query_map([session], |row| {
                Ok(json!({
                    "id":row.get::<_,String>(0)?,"run_id":row.get::<_,String>(1)?,
                    "text":row.get::<_,String>(2)?,"run_state":row.get::<_,String>(3)?
                }))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn pending_steering(
        &self,
        session: &str,
        run: &str,
    ) -> Result<Vec<(String, String)>> {
        pending(&self.db, session, run)
    }

    pub(crate) fn consume_steering(
        &mut self,
        session: &str,
        run: &str,
    ) -> Result<Vec<(String, Value)>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let start = running_message_count(&tx, session, run, false)?;
        let pending = pending(&tx, session, run)?;
        if pending.is_empty() {
            return Ok(Vec::new());
        }
        let messages = pending
            .iter()
            .map(|(id, text)| {
                (
                    id.clone(),
                    json!({"role":"user","content":text,"raw_prompt":text}),
                )
            })
            .collect::<Vec<_>>();
        for (offset, (id, message)) in messages.iter().enumerate() {
            let encoded = serde_json::to_string(message)?;
            tx.execute(
                "INSERT INTO messages VALUES (?,?,?,?,?)",
                params![
                    session,
                    start + offset as i64,
                    id,
                    encoded,
                    digest(&encoded)
                ],
            )?;
        }
        tx.execute(
            "UPDATE conversations SET message_count=message_count+?,revision=revision+1,
             updated_at=? WHERE id=? AND deleted=0",
            params![messages.len() as i64, now(), session],
        )?;
        tx.execute(
            "DELETE FROM native_prompt_steering WHERE session_id=? AND run_id=?",
            params![session, run],
        )?;
        tx.commit()?;
        Ok(messages)
    }
}

impl Kernel {
    pub(crate) fn handle_discard_pending_steering(
        &mut self,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        if payload["confirmed"] != true {
            return Err("Removing unsent guidance requires explicit confirmation.".into());
        }
        if self.assistant_mode || !payload["assistantId"].is_null() {
            return Err("Unsent guidance removal is only supported for ordinary chat.".into());
        }
        let root = crate::config::canonical_project(std::path::Path::new(crate::string(
            payload,
            "projectRoot",
        )?))?;
        if root != self.project_root {
            return Err("The guidance belongs to a different workspace.".into());
        }
        let session = crate::string(payload, "sessionId")?;
        super::validate_id(session)?;
        let id = crate::string(payload, "messageId")?;
        if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid guidance identity.".into());
        }
        let discarded = if let Some(base) =
            crate::project_storage::find_existing(&self.app_root.join(".reverie/projects"), &root)?
        {
            let base = base.canonicalize()?;
            let database_path = base.join("conversations.sqlite3");
            match database_path.symlink_metadata() {
                Ok(info) if info.file_type().is_file() => {
                    let db = Connection::open_with_flags(
                        &database_path,
                        OpenFlags::SQLITE_OPEN_READ_WRITE,
                    )?;
                    db.busy_timeout(std::time::Duration::from_secs(3))?;
                    let version: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
                    if version != 7 {
                        return Err(
                            "Open the conversation normally before removing older guidance.".into(),
                        );
                    }
                    let scope = crate::config::workspace_metadata(&root);
                    SessionStore {
                        db,
                        database_path,
                        base,
                        scope,
                    }
                    .discard_terminal_steering(session, id)?
                }
                Ok(_) => {
                    return Err(
                        "Guidance removal requires the original conversation database.".into(),
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            }
        } else {
            false
        };
        Ok((
            "steering.discarded",
            json!({"session_id":session,"message_id":id,"discarded":discarded}),
        ))
    }
}

fn running_message_count(
    db: &Connection,
    session: &str,
    run: &str,
    allow_waiting_user: bool,
) -> Result<i64> {
    db.query_row(
        "SELECT c.message_count FROM conversations c JOIN task_runs r ON r.session_id=c.id
         WHERE c.id=? AND r.id=? AND c.deleted=0 AND
         (r.state='running' OR (? AND r.state='waiting_user'))",
        params![session, run, allow_waiting_user],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| "The owning prompt is no longer running.".into())
}

fn pending(db: &Connection, session: &str, run: &str) -> Result<Vec<(String, String)>> {
    if !table_exists(db)? {
        return Ok(Vec::new());
    }
    let mut query = db.prepare(
        "SELECT s.id,s.text FROM native_prompt_steering s JOIN conversations c ON c.id=s.session_id
         WHERE s.session_id=? AND s.run_id=? AND c.deleted=0 ORDER BY s.sequence",
    )?;
    Ok(query
        .query_map(params![session, run], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn table_exists(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='native_prompt_steering')",
        [],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    #[test]
    fn accepted_steering_survives_reopen_and_transfers_once_in_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().join("store");
        let mut store = SessionStore::open(&base, dir.path())?;
        let a = store.create(Some("A"), Map::new())?;
        let b = store.create(Some("B"), Map::new())?;
        let run = "ordinary-run";
        let first = json!({"role":"user","content":"original"});
        store.begin_run(&a.id, run, &json!({}), a.revision, &json!({}), &first)?;
        assert!(store.enqueue_steering(&b.id, run, "foreign").is_err());
        assert!(store.enqueue_steering(&a.id, run, " \n").is_err());
        let id = store.enqueue_steering(&a.id, run, "clarify \u{65b0}")?;
        store.set_running_state(&a.id, run, "waiting_user")?;
        let second = store.enqueue_steering(&a.id, run, "second")?;
        assert!(store.consume_steering(&a.id, run).is_err());
        store.set_running_state(&a.id, run, "running")?;
        assert_eq!(store.history(&a.id)?, vec![first.clone()]);
        drop(store);

        let mut store = SessionStore::open(&base, dir.path())?;
        assert!(store.pending_steering(&b.id, run)?.is_empty());
        assert_eq!(
            store.pending_steering(&a.id, run)?,
            vec![
                (id.clone(), "clarify \u{65b0}".into()),
                (second.clone(), "second".into())
            ]
        );
        assert_eq!(store.history(&a.id)?, vec![first]);
        store.append(
            &a.id,
            "assistant-finished",
            &[json!({"role":"assistant","content":"initial response"})],
        )?;
        let before = store.history(&a.id)?;
        store.db.execute_batch(
            "CREATE TEMP TRIGGER fail_steering BEFORE DELETE ON native_prompt_steering
             BEGIN SELECT RAISE(ABORT, 'test transfer failure'); END;",
        )?;
        assert!(store.consume_steering(&a.id, run).is_err());
        assert_eq!(store.history(&a.id)?, before);
        assert_eq!(store.pending_steering(&a.id, run)?.len(), 2);
        store.db.execute_batch("DROP TRIGGER fail_steering;")?;
        let transferred = store.consume_steering(&a.id, run)?;
        assert_eq!(
            transferred.iter().map(|(id, _)| id).collect::<Vec<_>>(),
            vec![&id, &second]
        );
        let persisted = store.context_snapshot(&a.id)?;
        assert_eq!(persisted.records[2].id, id);
        assert_eq!(persisted.records[3].id, second);
        let transferred = transferred
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>();
        assert_eq!(
            transferred,
            vec![
                json!({"role":"user","content":"clarify \u{65b0}","raw_prompt":"clarify \u{65b0}"}),
                json!({"role":"user","content":"second","raw_prompt":"second"})
            ]
        );
        assert!(store.consume_steering(&a.id, run)?.is_empty());
        assert!(store.pending_steering(&a.id, run)?.is_empty());
        let history = store.history(&a.id)?;
        assert_eq!(history.len(), 4);
        assert_eq!(history[1]["content"], "initial response");
        assert_eq!(&history[2..], transferred.as_slice());

        store.enqueue_steering(&a.id, run, "do not auto-replay")?;
        store.finish_run(&a.id, run, "cancelled", &json!({}))?;
        assert!(store.consume_steering(&a.id, run).is_err());
        assert!(store.enqueue_steering(&a.id, run, "too late").is_err());
        drop(store);
        let store = SessionStore::open(&base, dir.path())?;
        assert_eq!(
            store.pending_steering(&a.id, run)?[0].1,
            "do not auto-replay"
        );
        assert_eq!(store.history(&a.id)?, history);
        Ok(())
    }
}
