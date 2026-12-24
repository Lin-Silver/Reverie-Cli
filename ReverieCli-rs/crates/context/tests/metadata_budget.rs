use reverie_context::{bounded_output, render_model_context, scan::hash_bytes};
use serde_json::{Value, json};

const SEPARATOR: &str = "\n\nStructured result metadata (retrieved data):\n";
const LINE: &str = "经手人备忘：三角形蓝票，退票时必须附原回执。🛟！";

fn read_metadata(text: &str) -> Option<Value> {
    text.split_once(SEPARATOR)
        .map(|(_, data)| serde_json::from_str(data).unwrap())
}

fn task() -> Value {
    json!({
        "query_type":"task","query":"三角形蓝票","revision":1,"files":["dense.md"],
        "activity":{"status":"not_requested","diagnostics":[],"requested_files":0},
        "components":{"lexical":true,"structure":true,"semantic":false,
            "neural_rerank":false,"history":false,"memory":false},
        "evidence":[{"file_path":"dense.md","start_line":201,"end_line":201,
            "symbol":"dense:181","revision":1,"content_hash":"a".repeat(64),
            "sources":["lexical"],"content":LINE}],
        "history":[],"git_history":{"status":"not_requested"},
        "memory":{"status":"not_requested"},"memories":[],
        "unavailable_components":["semantic","memory"],
    })
}

#[test]
fn a_carry_across_the_separator_must_not_hide_the_omission_notice() {
    let details = task();
    let before = render_model_context(&details, 318).unwrap();
    let after = render_model_context(&details, 320).unwrap();
    assert_eq!(
        read_metadata(&before.content).unwrap()["status"],
        "budget_exhausted"
    );
    assert_eq!(
        read_metadata(&after.content).unwrap()["query"],
        "三角形蓝票"
    );
    assert_eq!(after.estimated_tokens, 320);
    let actual = render_model_context(&details, 319).unwrap();
    assert!(actual.truncated && actual.estimated_tokens <= 319);
    let source = &actual.fragments[0];
    assert_eq!(source.rendered_text, LINE);
    assert_eq!(source.fragment_sha256, hash_bytes(LINE.as_bytes()));
    assert_eq!(
        (source.start_line, source.end_line, source.revision),
        (201, 201, 1)
    );
    assert_eq!(source.content_hash, "a".repeat(64));
    assert_eq!(
        &actual.content[source.context_start_byte..source.context_end_byte],
        LINE
    );
    let status = read_metadata(&actual.content).expect("a budget carry hid the omission notice");
    assert_eq!(status["status"], "budget_exhausted");
    assert_eq!(status["revision"], 1);
    assert_eq!(status["max_tokens"], 194);
    let legacy = bounded_output(details, 319).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&legacy.output).unwrap()["evidence"][0]["content"],
        LINE
    );
}

#[test]
fn a_carry_omits_only_the_last_structural_record_when_the_earlier_ones_fit() {
    let items = (0..4)
        .map(|i| json!({"id":i,"signature":"λ🌙 \"c:\\索引\"".repeat(7)}))
        .collect::<Vec<_>>();
    let mut found_boundary = false;
    for pad in 0..4 {
        for extra in 0..4 {
            let mut details = task();
            details["query_type"] = json!("file");
            details["query"] = json!(format!("短文件{}", "🌧".repeat(extra)));
            details["evidence"][0]["content"] = json!(format!("{LINE}{}", "字".repeat(pad)));
            details["symbols"] = json!(items);
            details["children"] = json!([]);
            details["references"] = json!([]);
            let wide = render_model_context(&details, 4096).unwrap();
            let (body, _) = wide.content.split_once(SEPARATOR).unwrap();
            let prefix_chars = body.chars().count() + SEPARATOR.chars().count();
            let mut metadata = details.as_object().unwrap().clone();
            metadata.remove("evidence");
            let metadata = Value::Object(metadata);
            let may_fit = bounded_output(metadata.clone(), 999)
                .unwrap()
                .estimated_tokens;
            let independent = bounded_output(metadata, may_fit).unwrap();
            if independent.truncated
                || (prefix_chars + independent.characters) / 4 == prefix_chars / 4 + may_fit
            {
                continue;
            }
            let capacity = prefix_chars / 4 + may_fit;
            let control = render_model_context(&details, capacity + 1).unwrap();
            assert_eq!(
                read_metadata(&control.content).unwrap()["symbols"],
                json!(items)
            );
            let actual = render_model_context(&details, capacity).unwrap();
            assert!(actual.truncated && actual.estimated_tokens <= capacity);
            let rendered = read_metadata(&actual.content)
                .expect("failing to count one carry discarded a fitting structural prefix");
            assert_eq!(rendered["symbols"], json!(items[..3]));
            assert_eq!(rendered["status"], Value::Null);
            assert_eq!(
                actual.fragments[0].rendered_text,
                control.fragments[0].rendered_text
            );
            assert_eq!(
                actual.fragments[0].fragment_sha256,
                control.fragments[0].fragment_sha256
            );
            assert_eq!(
                actual.fragments[0].context_start_byte,
                control.fragments[0].context_start_byte
            );
            assert_eq!(
                actual.fragments[0].context_end_byte,
                control.fragments[0].context_end_byte
            );
            found_boundary = true;
        }
    }
    assert!(found_boundary, "fixture did not cross the budget boundary");
}
