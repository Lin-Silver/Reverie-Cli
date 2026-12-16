use super::*;

impl SessionStore {
    pub(crate) fn recorded_execution_root(&self, run_id: &str) -> Result<Option<PathBuf>> {
        validate_id(run_id)?;
        Ok(self
            .db
            .query_row(
                "SELECT execution_root FROM task_runs WHERE id=?",
                [run_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(PathBuf::from))
    }

    /// A component invokes an existing tool without manufacturing a conversation turn.
    /// The host supplies the selected session, fixed configuration and execution root.
    pub(crate) fn begin_tool_run(
        &mut self,
        id: &str,
        run_id: &str,
        configuration: &Value,
        configuration_revision: i64,
        request: &Value,
    ) -> Result<()> {
        validate_id(id)?;
        validate_id(run_id)?;
        let execution_root = request["executionRoot"]
            .as_str()
            .filter(|root| !root.is_empty())
            .ok_or("A component tool run requires its fixed execution root.")?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: i64 = tx
            .query_row(
                "SELECT revision FROM conversations WHERE id=? AND deleted=0",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or("Conversation not found.")?;
        if current != configuration_revision {
            return Err("Conversation changed before the component tool run started.".into());
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM task_runs WHERE session_id=? AND state IN ('running','stopping','waiting_pause','paused','waiting_user','verifying'))",
            [id], |row| row.get::<_, bool>(0),
        )? {
            return Err("A run is already active for this conversation.".into());
        }
        let saved =
            runs::saved_configuration_revision(&tx, id, configuration, configuration_revision)?;
        let mut request = request.clone();
        request["_native_started"] = json!(true);
        request["_native_tool"] = json!(true);
        let time = now();
        tx.execute(
            "INSERT INTO task_runs(id,session_id,configuration_revision,configuration,execution_root,state,revision,result,created_at,updated_at,request) VALUES (?,?,?,?,?,'running',1,'{}',?,?,?)",
            params![run_id,id,saved,serde_json::to_string(configuration)?,execution_root,time,time,serde_json::to_string(&request)?],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_run_is_atomic_and_never_invents_a_user_or_model_message() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut store = SessionStore::open(root.path(), root.path())?;
        let configuration = json!({"settings":{},"rules":"retained"});
        let page = store.create(
            None,
            Map::from_iter([("runtime_config".into(), configuration.clone())]),
        )?;
        let request = json!({"executionRoot":root.path(),"source":"component","viewId":"fixture","callId":"once"});
        store.begin_tool_run(
            &page.id,
            "component-once",
            &configuration,
            page.revision,
            &request,
        )?;
        assert!(store.history(&page.id)?.is_empty());
        assert_eq!(store.page(&page.id, None, 1)?.total, 0);
        let runs = store.list_runs(&page.id, 10)?;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["state"], "running");
        assert_eq!(runs[0]["request"]["_native_tool"], true);
        store.finish_run(
            &page.id,
            "component-once",
            "completed",
            &json!({"status":"success","output":"exact result"}),
        )?;
        assert!(
            store
                .begin_tool_run(
                    &page.id,
                    "component-once",
                    &configuration,
                    page.revision,
                    &request
                )
                .is_err()
        );
        drop(store);
        let store = SessionStore::open(root.path(), root.path())?;
        assert!(store.history(&page.id)?.is_empty());
        assert_eq!(
            store.list_runs(&page.id, 10)?[0]["result"]["output"],
            "exact result"
        );
        assert_eq!(
            store
                .db
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?,
            7
        );
        Ok(())
    }

    #[test]
    fn component_runs_check_session_revision_and_other_connections_before_insertion() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let mut first = SessionStore::open(root.path(), root.path())?;
        let configuration = json!({"settings":{},"rules":"retained"});
        let metadata = || Map::from_iter([("runtime_config".into(), configuration.clone())]);
        let one = first.create(None, metadata())?;
        let two = first.create(None, metadata())?;
        let request = json!({"executionRoot":root.path(),"source":"component"});
        assert!(
            first
                .begin_tool_run(&one.id, "stale", &configuration, one.revision + 1, &request)
                .is_err()
        );
        assert!(first.list_runs(&one.id, 10)?.is_empty());
        first.begin_tool_run(
            &one.id,
            "one-running",
            &configuration,
            one.revision,
            &request,
        )?;
        let mut second = SessionStore::open(root.path(), root.path())?;
        assert!(
            second
                .begin_tool_run(&one.id, "overlap", &configuration, one.revision, &request)
                .is_err()
        );
        second.begin_tool_run(
            &two.id,
            "other-session",
            &configuration,
            two.revision,
            &request,
        )?;
        first.finish_run(
            &one.id,
            "one-running",
            "cancelled",
            &json!({"status":"cancelled"}),
        )?;
        second.begin_tool_run(
            &one.id,
            "after-terminal",
            &configuration,
            one.revision,
            &request,
        )?;
        assert!(second.history(&one.id)?.is_empty());
        assert!(second.history(&two.id)?.is_empty());
        Ok(())
    }

    #[test]
    fn component_run_insert_failure_rolls_back_all_rows_and_does_not_add_history() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut store = SessionStore::open(root.path(), root.path())?;
        let configuration = json!({"settings":{},"rules":"retained"});
        let page = store.create(
            None,
            Map::from_iter([("runtime_config".into(), configuration.clone())]),
        )?;
        store.db.execute_batch("CREATE TRIGGER refuse_component BEFORE INSERT ON task_runs BEGIN SELECT RAISE(ABORT,'injected task commit failure'); END;")?;
        assert!(
            store
                .begin_tool_run(
                    &page.id,
                    "refused",
                    &configuration,
                    page.revision,
                    &json!({"executionRoot":root.path()})
                )
                .is_err()
        );
        assert!(store.list_runs(&page.id, 10)?.is_empty());
        assert!(store.history(&page.id)?.is_empty());
        assert_eq!(store.page(&page.id, None, 1)?.revision, page.revision);
        Ok(())
    }
}
