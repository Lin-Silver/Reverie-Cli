//! Original transcript assistant messages, before any protocol adaptation.
use super::{SessionStore, context::ContextRecord};
use crate::Result;
use rusqlite::params;
use serde_json::{Map, Value, json};

pub(crate) const CYCLE_KEY: &str = "original_assistant_cycle";
pub(crate) const HISTORY_KEY: &str = "original_assistant_cycle_history";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantMessageCycle {
    pub boundary_sequence: i64,
    pub count: u64,
}

fn boundary(metadata: &Map<String, Value>, end: i64) -> Result<(i64, u64)> {
    let Some(cycle) = metadata.get(CYCLE_KEY) else {
        let boundary = metadata
            .get("native_context_projection")
            .and_then(|p| p["boundary_sequence"].as_i64())
            .unwrap_or(0);
        return Ok((boundary, 0));
    };
    let sequence = cycle["boundary_sequence"]
        .as_i64()
        .filter(|n| (0..=end).contains(n))
        .ok_or("Invalid original assistant cycle boundary.")?;
    let carry = cycle["carry_count"].as_u64().unwrap_or(0);
    Ok((sequence, carry))
}

pub(crate) fn reset(sequence: i64, carry: u64) -> Value {
    json!({"version":1,"boundary_sequence":sequence,"carry_count":carry})
}

pub(crate) fn prefix_history(metadata: &Map<String, Value>, count: i64, total: i64) -> Vec<Value> {
    metadata
        .get(HISTORY_KEY)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|event| {
            event["at_sequence"]
                .as_i64()
                .is_some_and(|at| at < count || (count == total && at == count))
        })
        .cloned()
        .collect()
}

pub(crate) fn at_prefix(
    records: &[ContextRecord],
    metadata: &Map<String, Value>,
    count: i64,
) -> Result<Value> {
    if count == records.len() as i64
        && let Some(cycle) = metadata.get(CYCLE_KEY)
    {
        return Ok(cycle.clone());
    }
    let history = prefix_history(metadata, count, records.len() as i64);
    let event = history
        .iter()
        .max_by_key(|event| event["at_sequence"].as_i64().unwrap_or(0));
    let mut cycle = event
        .map(|event| event["cycle"].clone())
        .unwrap_or_else(|| reset(0, 0));
    let start = event
        .and_then(|event| event["at_sequence"].as_u64())
        .unwrap_or(0) as usize;
    for record in records.iter().take(count as usize).skip(start) {
        let message: Value = serde_json::from_str(&record.payload)?;
        if let Some(saved) = message.get(CYCLE_KEY) {
            // Fork/append-only rewind may copy a boundary to a different sequence.
            cycle = reset(record.sequence, saved["carry_count"].as_u64().unwrap_or(0));
        } else if matches!(
            message["native_context"]["kind"].as_str(),
            Some("compression" | "handoff")
        ) {
            cycle = reset(record.sequence, 0);
        }
    }
    Ok(cycle)
}

pub(crate) fn snapshot_count(snapshot: &super::context::ContextSnapshot) -> Result<u64> {
    let (start, carry) = boundary(&snapshot.metadata, snapshot.source.message_count)?;
    let mut count = carry;
    for record in snapshot.records.iter().filter(|r| r.sequence >= start) {
        let message: Value = serde_json::from_str(&record.payload)?;
        if matches!(message["role"].as_str(), Some("assistant" | "Reverie")) {
            count += 1;
        }
    }
    Ok(count)
}

impl SessionStore {
    pub fn assistant_message_cycle(&self, id: &str) -> Result<AssistantMessageCycle> {
        let (metadata, end): (String, i64) = self.db.query_row(
            "SELECT metadata,message_count FROM conversations WHERE id=? AND deleted=0",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let metadata: Map<String, Value> = serde_json::from_str(&metadata)?;
        let (start, carry) = boundary(&metadata, end)?;
        let count:i64=self.db.query_row(
            "SELECT count(*) FROM messages WHERE session_id=? AND sequence>=? AND json_extract(payload,'$.role') IN ('assistant','Reverie')",
            params![id,start],|row|row.get(0))?;
        Ok(AssistantMessageCycle {
            boundary_sequence: start,
            count: carry + count as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compaction::CompactionKind;
    use crate::session::context::tests::{fixture, ready};

    #[test]
    fn aio_append_only_rewinds_and_forks_keep_the_target_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open_assistant(dir.path()).unwrap();
        store.db.execute("INSERT INTO conversations VALUES ('aio-mainline','AiO','created','updated',?,1,0,0)",
            [json!({"assistant_id":"aio","runtime_config":{}}).to_string()]).unwrap();
        let id = "aio-mainline";
        store
            .append(
                id,
                "originals",
                &[
                    json!({"role":"user","content":"u"}),
                    json!({"role":"assistant","content":"a"}),
                    json!({"role":"assistant","content":"b"}),
                ],
            )
            .unwrap();
        let revision = store.context_snapshot(id).unwrap().source.revision;
        store.rewind_transcript(id, revision, 2, true).unwrap();
        assert_eq!(store.assistant_message_cycle(id).unwrap().count, 1);
        store
            .append(
                id,
                "after-rewind",
                &[json!({"role":"assistant","content":"c"})],
            )
            .unwrap();
        let revision = store.context_snapshot(id).unwrap().source.revision;
        let fork = store
            .fork_transcript(id, revision, None, None, Some(dir.path()))
            .unwrap();
        assert_eq!(store.assistant_message_cycle(&fork.id).unwrap().count, 2);
        let prefix = store
            .fork_transcript(id, revision, Some(4), None, Some(dir.path()))
            .unwrap();
        assert_eq!(store.assistant_message_cycle(&prefix.id).unwrap().count, 0);
        store.rewind_transcript(id, revision, 5, true).unwrap();
        assert_eq!(store.assistant_message_cycle(id).unwrap().count, 1);
        let revision = store.context_snapshot(id).unwrap().source.revision;
        let prefix = store
            .fork_transcript(id, revision, Some(10), None, Some(dir.path()))
            .unwrap();
        assert_eq!(store.assistant_message_cycle(&prefix.id).unwrap().count, 0);
        drop(store);
        let store = SessionStore::open_assistant(dir.path()).unwrap();
        assert_eq!(store.assistant_message_cycle(id).unwrap().count, 1);
    }

    #[test]
    fn original_assistant_threshold_cycles_survive_restart_and_keep_tail_accounted_once() {
        let (dir, mut store, id) = fixture();
        let initial = store.assistant_message_cycle(&id).unwrap();
        let (snapshot, checkpoint, prepared) = ready(&store, &id, CompactionKind::Compression);
        assert!(initial.count > 0);
        let originals = snapshot.records.clone();
        store
            .segment_context(&snapshot, &checkpoint, &prepared, "counted")
            .unwrap();
        assert_eq!(store.assistant_message_cycle(&id).unwrap().count, 0);
        let raw = store.context_snapshot(&id).unwrap().records;
        assert!(raw.starts_with(&originals));
        for n in 1..=3 {
            store
                .append(
                    &id,
                    &format!("assistant-{n}"),
                    &[
                        json!({"role":"assistant","content":"one","tool_calls":[
                    {"id":"a","function":{"name":"a"}},{"id":"b","function":{"name":"b"}}]}),
                        json!({"role":"tool","tool_call_id":"a","content":"one"}),
                        json!({"role":"tool","tool_call_id":"b","content":"two"}),
                    ],
                )
                .unwrap();
            assert_eq!(store.assistant_message_cycle(&id).unwrap().count, n);
        }
        let state = store.assistant_message_cycle(&id).unwrap();
        drop(store);
        let store = SessionStore::open(dir.path(), dir.path()).unwrap();
        assert_eq!(store.assistant_message_cycle(&id).unwrap(), state);
    }
}
