use super::{Result, mcp_content};
use crate::{
    memory::{HistoryRecordIdentity, HistorySnapshot, MemoryIndexer},
    session::SessionStore,
};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(crate) fn snapshots(
    store: &SessionStore,
    index: &MemoryIndexer,
) -> Result<Vec<HistorySnapshot>> {
    store
        .history_sources()?
        .into_iter()
        .map(|source| {
            let mut messages = Vec::with_capacity(source.records.len());
            let mut identities = Vec::with_capacity(source.records.len());
            for record in source.records {
                let mut message: Value = serde_json::from_str(&record.payload)?;
                if message["role"] == "Reverie" {
                    message["role"] = json!("assistant");
                }
                // Empty transient media keeps one projected message for each verified row.
                // This index is shared across modes. Preserve the original row identity below.
                crate::skills::project_restricted_skill_result(&mut message)?;
                let view = mcp_content::project(&[message], &HashMap::new(), "openai-chat");
                let [message] = view.as_slice() else {
                    return Err("History projection changed its source row count.".into());
                };
                messages.push(message.clone());
                identities.push(HistoryRecordIdentity {
                    record_id: record.id,
                    sequence: record.sequence,
                    digest: record.digest,
                });
            }
            index.snapshot_with_records(
                &source.id,
                source.revision.try_into()?,
                &source.updated_at,
                messages,
                identities,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    #[test]
    fn history_binds_original_rows_and_excludes_rewind_and_deleted_sessions() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let data = root.path().join("data");
        let mut store = SessionStore::open(&data, &project).unwrap();
        let page = store.create(None, Map::new()).unwrap();
        store
            .append(
                &page.id,
                "seed",
                &[
                    json!({"role":"user","content":"Original retained 中文\r\n😀"}),
                    json!({"role":"assistant","content":"Retracted answer"}),
                ],
            )
            .unwrap();
        let original = store.context_snapshot(&page.id).unwrap();
        let index = MemoryIndexer::new(&data, &project).unwrap();
        let views = snapshots(&store, &index).unwrap();
        assert_eq!(views[0].messages.len(), 2);
        for (identity, record) in views[0].record_identities.iter().zip(&original.records) {
            assert_eq!(identity.record_id, record.id);
            assert_eq!(identity.sequence, record.sequence);
            assert_eq!(identity.digest, record.digest);
        }
        assert!(!index.database_path.exists());
        store
            .rewind_transcript(&page.id, original.source.revision, 1, true)
            .unwrap();
        let views = snapshots(&store, &index).unwrap();
        assert_eq!(views[0].messages.len(), 1);
        assert!(
            !serde_json::to_string(&views)
                .unwrap()
                .contains("Retracted answer")
        );
        store.delete(&page.id).unwrap();
        assert!(snapshots(&store, &index).unwrap().is_empty());
        assert!(!index.database_path.exists());
    }
}
