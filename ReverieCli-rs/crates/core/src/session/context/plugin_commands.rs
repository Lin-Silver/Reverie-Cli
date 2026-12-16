use super::*;
use serde::{Deserialize, Serialize};

const FIELD: &str = "_native_plugin_command";
const EVENT: &str = "native-plugin-command:";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommandBinding {
    pub schema_version: u32,
    pub session_id: String,
    pub user_sequence: i64,
    pub user_id: String,
    pub user_digest: String,
    pub application_root: PathBuf,
    pub project_root: PathBuf,
    pub identity: Value,
    pub approval_profile_sha256: String,
}

impl CommandBinding {
    fn verify(&self, source: &ContextSource, record: &ContextRecord) -> Result<()> {
        if self.schema_version != 1
            || self.session_id != source.session_id
            || self.user_sequence != record.sequence
            || self.user_id != record.id
            || self.user_digest != record.digest
            || digest(&record.payload) != record.digest
            || serde_json::from_str::<Value>(&record.payload)?["role"] != "user"
            || self.identity["kind"] != "command"
        {
            return Err(
                "The native plugin command binding differs from its original user source.".into(),
            );
        }
        Ok(())
    }
}

impl SessionStore {
    pub(crate) fn save_plugin_command(
        &mut self,
        source: &ContextSource,
        record: &ContextRecord,
        run: &str,
        binding: &CommandBinding,
    ) -> Result<()> {
        validate_id(run)?;
        binding.verify(source, record)?;
        let encoded = serde_json::to_value(binding)?;
        let hash = digest(&serde_json::to_string(&encoded)?);
        let event = format!("{EVENT}{run}");
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = load_snapshot(&tx, &source.session_id)?;
        if current.source != *source
            || current.records.get(record.sequence as usize) != Some(record)
        {
            return Err("Conversation changed before the command source could be retained.".into());
        }
        let request: String = tx.query_row(
            "SELECT request FROM task_runs WHERE session_id=? AND id=? AND state='running'",
            params![source.session_id, run],
            |row| row.get(0),
        )?;
        let mut request: Value = serde_json::from_str(&request)?;
        if request["_native_started"] != true || request["_native_tool"] == true {
            return Err("Only the actual native prompt run can retain a command source.".into());
        }
        let previous: Option<(String, String)> = tx
            .query_row(
                "SELECT session_id,digest FROM conversation_events WHERE id=?",
                [&event],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((session, digest)) = previous {
            if session != source.session_id || digest != hash || request[FIELD] != encoded {
                return Err("The retained native command event identity conflicts.".into());
            }
        } else {
            tx.execute(
                "INSERT INTO conversation_events VALUES (?,?,?)",
                params![event, source.session_id, hash],
            )?;
            request[FIELD] = encoded;
            tx.execute(
                "UPDATE task_runs SET request=? WHERE id=? AND session_id=?",
                params![serde_json::to_string(&request)?, run, source.session_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn retained_plugin_command(
        &self,
        source: &ContextSource,
        sequence: i64,
    ) -> Result<Option<CommandBinding>> {
        let current = self.context_snapshot(&source.session_id)?;
        if current.source != *source {
            return Err(
                "Conversation changed before the original command could be resolved.".into(),
            );
        }
        let record = current
            .records
            .get(sequence as usize)
            .filter(|record| record.sequence == sequence)
            .ok_or("The resumed command user record is unavailable.")?;
        let rows: Vec<(String, Option<String>)> = self.db.prepare(
            "SELECT t.request,e.digest FROM task_runs t LEFT JOIN conversation_events e ON e.id=?||t.id AND e.session_id=t.session_id WHERE t.session_id=? AND json_extract(t.request,'$._native_started')=1 AND json_extract(t.request,'$._native_plugin_command.user_sequence')=? ORDER BY t.created_at,t.id",
        )?.query_map(params![EVENT, source.session_id, sequence], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut captured = None;
        for (request, event_digest) in rows {
            let request: Value = serde_json::from_str(&request)?;
            if request.get("_native_recovery_invalidated").is_some() {
                return Err("The saved command was invalidated by disk recovery.".into());
            }
            let encoded = &request[FIELD];
            let expected_digest = digest(&serde_json::to_string(encoded)?);
            if event_digest.as_deref() != Some(expected_digest.as_str()) {
                return Err("The saved command has no matching native source event.".into());
            }
            let binding: CommandBinding = serde_json::from_value(encoded.clone())?;
            binding.verify(source, record)?;
            if captured
                .as_ref()
                .is_some_and(|previous| previous != &binding)
            {
                return Err("The saved user row has conflicting fixed command sources.".into());
            }
            captured = Some(binding);
        }
        Ok(captured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (
        tempfile::TempDir,
        SessionStore,
        ContextSnapshot,
        CommandBinding,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(directory.path(), directory.path()).unwrap();
        let config = json!({"mode":"reverie"});
        let page = store
            .create(
                None,
                Map::from_iter([("runtime_config".into(), config.clone())]),
            )
            .unwrap();
        let raw = "/native:original \"中文😀\"  \r\n";
        store
            .begin_run(
                &page.id,
                "original-native-command",
                &config,
                page.revision,
                &json!({"prompt":raw,"executionRoot":directory.path()}),
                &json!({"role":"user","content":raw,"native_plugin_command":{"forged":true}}),
            )
            .unwrap();
        let snapshot = store.context_snapshot(&page.id).unwrap();
        let record = &snapshot.records[0];
        let binding = CommandBinding {
            schema_version: 1,
            session_id: page.id,
            user_sequence: 0,
            user_id: record.id.clone(),
            user_digest: record.digest.clone(),
            application_root: directory.path().into(),
            project_root: directory.path().into(),
            identity: json!({"kind":"command","plugin_id":"a".repeat(64),"package_sha256":"b".repeat(64)}),
            approval_profile_sha256: "c".repeat(64),
        };
        (directory, store, snapshot, binding)
    }

    #[test]
    fn native_binding_survives_cold_open_without_changing_original_records() {
        let (directory, mut store, snapshot, binding) = fixture();
        assert!(
            store
                .retained_plugin_command(&snapshot.source, 0)
                .unwrap()
                .is_none()
        );
        store
            .save_plugin_command(
                &snapshot.source,
                &snapshot.records[0],
                "original-native-command",
                &binding,
            )
            .unwrap();
        store
            .save_plugin_command(
                &snapshot.source,
                &snapshot.records[0],
                "original-native-command",
                &binding,
            )
            .unwrap();
        store
            .finish_run(
                &snapshot.source.session_id,
                "original-native-command",
                "interrupted",
                &json!({}),
            )
            .unwrap();
        drop(store);
        let store = SessionStore::open(directory.path(), directory.path()).unwrap();
        let current = store.context_snapshot(&snapshot.source.session_id).unwrap();
        assert_eq!(current.records, snapshot.records);
        assert_eq!(
            store.retained_plugin_command(&current.source, 0).unwrap(),
            Some(binding)
        );
    }

    #[test]
    fn request_fields_without_matching_native_event_never_authorize_a_command() {
        let (_directory, store, snapshot, binding) = fixture();
        let encoded = serde_json::to_string(
            &json!({"_native_started":true,"_native_plugin_command":binding}),
        )
        .unwrap();
        store
            .db
            .execute(
                "UPDATE task_runs SET request=? WHERE id='original-native-command'",
                [encoded],
            )
            .unwrap();
        assert!(store.retained_plugin_command(&snapshot.source, 0).is_err());
    }

    #[test]
    fn changed_record_proof_event_and_recovery_invalidation_are_refused() {
        let (_directory, mut store, snapshot, binding) = fixture();
        let mut wrong = binding.clone();
        wrong.user_digest = "0".repeat(64);
        assert!(
            store
                .save_plugin_command(
                    &snapshot.source,
                    &snapshot.records[0],
                    "original-native-command",
                    &wrong
                )
                .is_err()
        );
        store
            .save_plugin_command(
                &snapshot.source,
                &snapshot.records[0],
                "original-native-command",
                &binding,
            )
            .unwrap();
        store.db.execute("UPDATE conversation_events SET digest='wrong' WHERE id='native-plugin-command:original-native-command'",[]).unwrap();
        assert!(store.retained_plugin_command(&snapshot.source, 0).is_err());
        let encoded=serde_json::to_string(&json!({"_native_started":true,"_native_plugin_command":binding,"_native_recovery_invalidated":"rollback"})).unwrap();
        store
            .db
            .execute(
                "UPDATE task_runs SET request=? WHERE id='original-native-command'",
                [encoded],
            )
            .unwrap();
        assert!(
            store
                .retained_plugin_command(&snapshot.source, 0)
                .unwrap_err()
                .to_string()
                .contains("invalidated")
        );
        assert_eq!(
            store
                .context_snapshot(&snapshot.source.session_id)
                .unwrap()
                .records,
            snapshot.records
        );
    }
}
