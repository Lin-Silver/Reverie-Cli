use super::*;

#[path = "generated_media.rs"]
mod generated_media;

pub(super) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS local_attachment_sources (
        id TEXT PRIMARY KEY, root TEXT NOT NULL, marker TEXT NOT NULL);",
    )?;
    Ok(())
}

pub(super) fn record(db: &Connection, request: &Value, user: &Value, scope: &Value) -> Result<()> {
    let Some(parts) = user["content"].as_array() else {
        return Ok(());
    };
    for part in parts {
        if !matches!(part["type"].as_str(), Some("local_image" | "local_video")) {
            continue;
        }
        let Some(id) = part.get("source_id") else {
            continue;
        };
        let id = id
            .as_str()
            .ok_or("Local attachment source identity must be text.")?;
        Uuid::parse_str(id)?;
        let root = match part["workspace_root"].as_str() {
            Some("project") => request
                .get("projectRoot")
                .or_else(|| scope.get("workspace_path")),
            Some("execution") => request
                .get("executionRoot")
                .or_else(|| scope.get("workspace_path")),
            _ => return Err("A recorded attachment requires its workspace root.".into()),
        }
        .and_then(Value::as_str)
        .filter(|root| !root.is_empty())
        .ok_or("Local attachment source root is missing.")?;
        db.execute(
            "INSERT INTO local_attachment_sources VALUES (?,?,?)",
            params![id, root, serde_json::to_string(part)?],
        )?;
    }
    Ok(())
}

impl SessionStore {
    pub(crate) fn local_attachment_root(&self, id: &str, marker: &Value) -> Result<PathBuf> {
        let (root, recorded): (String, String) = self
            .db
            .query_row(
                "SELECT root,marker FROM local_attachment_sources WHERE id=?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or("Local attachment source identity is unknown; re-attach it.")?;
        if serde_json::from_str::<Value>(&recorded)? != *marker {
            return Err(
                "Local attachment source marker differs from its recorded provenance.".into(),
            );
        }
        Ok(PathBuf::from(root))
    }
}
