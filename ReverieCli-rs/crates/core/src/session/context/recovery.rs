use super::*;
use std::path::Path;

impl SessionStore {
    /// Resolve a returned checkpoint filename only within this store's managed directory.
    pub fn load_context_checkpoint(
        &self,
        id: &str,
        checkpoint_id: &str,
    ) -> Result<ContextCheckpoint> {
        validate_id(id)?;
        if checkpoint_id.is_empty()
            || checkpoint_id.contains(['/', '\\', ':'])
            || Path::new(checkpoint_id)
                .file_name()
                .and_then(|name| name.to_str())
                != Some(checkpoint_id)
        {
            return Err("A managed context checkpoint filename is required.".into());
        }
        let path = self.base.join("context_checkpoints").join(checkpoint_id);
        let (checkpoint, _) = read_checkpoint(&path)?;
        if checkpoint.source.session_id != id || path != self.checkpoint_path(&checkpoint.source) {
            return Err(
                "Context checkpoint identity or managed path differs from the session.".into(),
            );
        }
        Ok(checkpoint)
    }

    /// Restore a historical active view while retaining every original transcript row.
    pub fn restore_context(
        &mut self,
        snapshot: &ContextSnapshot,
        checkpoint: &ContextCheckpoint,
        event_id: &str,
    ) -> Result<ContextSnapshot> {
        self.restore_context_checked(snapshot, checkpoint, event_id, None, || Ok(()))
    }

    /// Hold the caller's cancellation/commit permission through the final SQLite COMMIT.
    pub(crate) fn restore_context_checked<F, G>(
        &mut self,
        snapshot: &ContextSnapshot,
        checkpoint: &ContextCheckpoint,
        event_id: &str,
        allowed_run: Option<&str>,
        commit_guard: F,
    ) -> Result<ContextSnapshot>
    where
        F: FnOnce() -> Result<G>,
    {
        if checkpoint.source.session_id != snapshot.source.session_id
            || checkpoint.path != self.checkpoint_path(&checkpoint.source)
        {
            return Err(
                "Context checkpoint identity or managed path differs from the session.".into(),
            );
        }
        let event_digest = digest(&serde_json::to_string(&json!({
            "kind":"restore", "source":snapshot.source, "checkpoint":checkpoint,
        }))?);
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_reduction_run_in(&tx, &snapshot.source.session_id, allowed_run)?;
        let previous: Option<(String, String)> = tx
            .query_row(
                "SELECT session_id,digest FROM conversation_events WHERE id=?",
                [event_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((owner, hash)) = previous {
            if owner != snapshot.source.session_id || hash != event_digest {
                return Err("Context restore event identity conflict.".into());
            }
            let current = load_snapshot(&tx, &owner)?;
            let permission = commit_guard()?;
            tx.commit()?;
            drop(permission);
            return Ok(current);
        }
        let current = load_snapshot(&tx, &snapshot.source.session_id)?;
        if current.source != snapshot.source {
            return Err(
                "Conversation revision conflict; the source context remains active.".into(),
            );
        }
        let (verified, saved) = read_checkpoint(&checkpoint.path)?;
        if verified != *checkpoint {
            return Err("Context checkpoint failed SHA-256/source verification; the source context remains active.".into());
        }
        if saved.source.revision > current.source.revision
            || !current.records.starts_with(&saved.records)
        {
            return Err(
                "Context checkpoint does not match this session's immutable transcript.".into(),
            );
        }
        let boundary_sequence = current.source.message_count;
        let sequences: Vec<i64> = saved.active.iter().map(|entry| entry.sequence).collect();
        let projection = ContextProjection {
            schema_version: 2,
            boundary_sequence,
            // Restores replay the checkpoint's complete active order, including older summaries.
            prefix_sequences: sequences.clone(),
            tail_sequences: Vec::new(),
            source: current.source.clone(),
            checkpoint: checkpoint.clone(),
            kind: ProjectionKind::Restore,
            event_id: event_id.into(),
        };
        let cycle = super::super::assistant_frequency::reset(
            boundary_sequence,
            super::super::assistant_frequency::snapshot_count(&saved)?,
        );
        let boundary = json!({
            "role":"system", "content":"[Context restored from a saved checkpoint.]",
            "segment_boundary":true,
            "original_assistant_cycle":cycle,
            "native_context": {
                "event_id":event_id, "kind":"restore", "source":current.source,
                "checkpoint":checkpoint, "restored_sequences":sequences,
            },
        });
        insert_messages(
            &tx,
            &current.source.session_id,
            boundary_sequence,
            &[boundary],
        )?;
        let mut metadata = current.metadata;
        metadata.insert(super::super::assistant_frequency::CYCLE_KEY.into(), cycle);
        metadata.insert("active_context_start".into(), json!(boundary_sequence));
        metadata.insert(PROJECTION_KEY.into(), serde_json::to_value(&projection)?);
        tx.execute(
            "UPDATE conversations SET metadata=?,message_count=message_count+1,revision=revision+1,updated_at=? WHERE id=? AND deleted=0",
            params![serde_json::to_string(&metadata)?, now(), current.source.session_id],
        )?;
        tx.execute(
            "INSERT INTO conversation_events VALUES (?,?,?)",
            params![event_id, current.source.session_id, event_digest],
        )?;
        let result = load_snapshot(&tx, &current.source.session_id)?;
        let permission = commit_guard()?;
        tx.commit()?;
        drop(permission);
        Ok(result)
    }
}

pub(in crate::session) fn read_checkpoint(
    path: &Path,
) -> Result<(ContextCheckpoint, ContextSnapshot)> {
    let attributes = fs::symlink_metadata(path)?;
    if !attributes.is_file() || attributes.file_type().is_symlink() {
        return Err("Context checkpoint must be a managed regular file.".into());
    }
    let bytes = fs::read(path)?;
    let document: CheckpointDocument = serde_json::from_slice(&bytes)?;
    if document.schema_version != CHECKPOINT_SCHEMA
        || document.source.revision < 0
        || document.source.session_id != document.conversation.id
    {
        return Err(
            "Context checkpoint has an unsupported schema or invalid source identity.".into(),
        );
    }
    validate_id(&document.source.session_id)?;
    let snapshot = snapshot_from_records(document.conversation, document.records)?;
    if snapshot.source != document.source {
        return Err("Context checkpoint failed source/payload verification.".into());
    }
    let checkpoint = ContextCheckpoint {
        path: path.to_path_buf(),
        sha256: digest(std::str::from_utf8(&bytes)?),
        source: snapshot.source.clone(),
    };
    Ok((checkpoint, snapshot))
}

#[cfg(test)]
mod checks;
