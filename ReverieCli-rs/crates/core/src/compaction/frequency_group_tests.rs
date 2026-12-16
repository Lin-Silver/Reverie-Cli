use super::*;
use crate::session::SessionStore;
use serde_json::Map;

#[test]
fn original_assistant_frequency_can_reduce_closed_groups_within_one_user_task() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = SessionStore::open(dir.path(), dir.path()).unwrap();
    let id = store.create(Some("one task"), Map::new()).unwrap().id;
    let mut history = vec![json!({"role":"user","content":"Preserve this exact task request."})];
    for n in 0..8 {
        history.push(json!({"role":"assistant","content":"","tool_calls":[
            {"id":format!("a-{n}"),"function":{"name":"read_file","arguments":"{}"}},
            {"id":format!("b-{n}"),"function":{"name":"read_file","arguments":"{}"}}]}));
        for id in [format!("a-{n}"), format!("b-{n}")] {
            history.push(
                json!({"role":"tool","tool_call_id":id,"content":"Complete result. ".repeat(100)}),
            );
        }
    }
    store.append(&id, "originals", &history).unwrap();
    let snapshot = store.context_snapshot(&id).unwrap();
    let checkpoint = store.checkpoint_context(&snapshot).unwrap();
    assert!(
        prepare(
            &snapshot,
            &checkpoint,
            CompactionKind::Compression,
            &CompactionOptions {
                max_tokens: 200000,
                ..Default::default()
            }
        )
        .unwrap()
        .is_none()
    );
    let request = prepare(
        &snapshot,
        &checkpoint,
        CompactionKind::Compression,
        &CompactionOptions {
            assistant_message_mode: true,
            max_tokens: 200000,
            ..Default::default()
        },
    )
    .unwrap()
    .expect("message frequency must reduce complete older tool groups within the task");
    let prepared = match complete(
        &request,
        CompactionResponse::Text(
            "Summary: preserve the exact task and all prior tool results.".into(),
        ),
        &json!({}),
    )
    .unwrap()
    {
        CompactionOutcome::Ready(prepared) => prepared,
        _ => panic!("Expected successful closed-group reduction"),
    };
    assert!(prepared.retained_tail_sequences.contains(&0));
    let current = store
        .segment_context(&snapshot, &checkpoint, &prepared, "frequency-tool")
        .unwrap();
    assert_eq!(current.records[..snapshot.records.len()], snapshot.records);
    let messages = current.messages();
    assert_eq!(messages.iter().filter(|m| m["role"] == "user").count(), 1);
    assert!(!has_open_tool_group(&messages));
    assert_eq!(store.assistant_message_cycle(&id).unwrap().count, 0);
}
