use super::*;

impl SessionStore {
    // The store's already selected database is the owner boundary for old rows
    // without owner metadata. Explicit contradictory row owners never inherit it.
    fn search_owner(&self, metadata: &Value) -> Option<&'static str> {
        let metadata = metadata.as_object()?;
        let field = |key| match metadata.get(key) {
            None | Some(Value::Null) => Some(None),
            Some(Value::String(value)) => Some((!value.is_empty()).then_some(value.as_str())),
            _ => None,
        };
        let assistant = field("assistant_id")?;
        if self.scope["assistant_id"] == "aio" {
            return match assistant {
                Some("aio") => Some("metadata"),
                None => Some("database_scope"),
                _ => None,
            };
        }
        if assistant.is_some() {
            return None;
        }
        let identity = field("workspace_id")?;
        let path = field("workspace_path")?;
        if identity.is_some_and(|id| self.scope["workspace_id"] != id)
            || path.is_some_and(|path| {
                !crate::support_actions::images::same_path(
                    Path::new(path),
                    Path::new(self.scope["workspace_path"].as_str().unwrap_or_default()),
                )
            })
        {
            return None;
        }
        Some(if identity.is_some() || path.is_some() {
            "metadata"
        } else {
            "database_scope"
        })
    }

    pub(crate) fn search_sessions(
        &self,
        query: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Value>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let full_text = query.chars().count() >= 3;
        let (sql, pattern) = if full_text {
            (
                "SELECT c.id,c.name,m.sequence,m.payload,c.metadata FROM message_search f JOIN messages m ON m.rowid=f.rowid JOIN conversations c ON c.id=m.session_id WHERE c.deleted=0 AND message_search MATCH ? ORDER BY c.updated_at DESC,m.sequence DESC,c.id",
                format!("\"{}\"", query.replace('"', "\"\"")),
            )
        } else {
            (
                "SELECT c.id,c.name,m.sequence,m.payload,c.metadata FROM messages m JOIN conversations c ON c.id=m.session_id WHERE c.deleted=0 AND m.payload LIKE ? ESCAPE '\\' ORDER BY c.updated_at DESC,m.sequence DESC,c.id",
                format!(
                    "%{}%",
                    query
                        .replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                ),
            )
        };
        let mut statement = self.db.prepare(sql)?;
        let mut rows = statement.query([pattern])?;
        let mut skipped = 0;
        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let metadata: String = row.get(4)?;
            let Some(provenance) = self.search_owner(&serde_json::from_str(&metadata)?) else {
                continue;
            };
            if skipped < offset.max(0) {
                skipped += 1;
                continue;
            }
            let encoded: String = row.get(3)?;
            let message: Value = serde_json::from_str(&encoded)?;
            let content = match message.get("content") {
                None => String::new(),
                Some(Value::String(text)) => text.clone(),
                Some(value) => value.to_string(),
            };
            let text: String = content.chars().take(300).collect();
            results.push(json!({
                "session_id":row.get::<_,String>(0)?,
                "session_name":row.get::<_,String>(1)?,
                "message_index":row.get::<_,i64>(2)?,
                "preview":text,"text":text,"owner_provenance":provenance,
            }));
            if results.len() >= limit.clamp(1, 200) as usize {
                break;
            }
        }
        Ok(results)
    }

    pub(crate) fn verify_computer_image_run(&self, receipt: &Value) -> Result<()> {
        let session = receipt["session_id"]
            .as_str()
            .ok_or("Image session is missing.")?;
        let run = receipt["run_id"].as_str().ok_or("Image run is missing.")?;
        validate_id(session)?;
        validate_id(run)?;
        let (metadata, execution_root, request, state): (String, String, String, String) = self.db.query_row(
            "SELECT c.metadata,t.execution_root,t.request,t.state FROM task_runs t JOIN conversations c ON c.id=t.session_id WHERE c.deleted=0 AND c.id=? AND t.id=?",
            params![session, run],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        ).optional()?.ok_or("Computer Use image has unverifiable session/run provenance.")?;
        if self
            .search_owner(&serde_json::from_str(&metadata)?)
            .is_none()
        {
            return Err("Computer Use image belongs to another conversation owner.".into());
        }
        let request: Value = serde_json::from_str(&request)?;
        let same = crate::support_actions::images::same_path;
        if state == "queued"
            || request["_native_started"] != true
            || !receipt["execution_root"]
                .as_str()
                .is_some_and(|root| same(Path::new(root), Path::new(&execution_root)))
            || request["executionRoot"]
                .as_str()
                .is_some_and(|root| !same(Path::new(root), Path::new(&execution_root)))
        {
            return Err("Computer Use image has unverifiable native execution provenance.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../support_actions/search_tests.rs"]
mod search_tests;
