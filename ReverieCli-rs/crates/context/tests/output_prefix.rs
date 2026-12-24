use reverie_context::bounded_output;
use serde_json::{Value, json};

// Construct a known-good complete prefix first. Its characters, reported
// estimate and budget must agree even at a decimal digit boundary.
fn at_limit(mut value: Value) -> (usize, String) {
    value["budget_truncated"] = json!(true);
    value["budget_algorithm"] = json!("unicode_scalar_count_div_4_floor");
    value["budget_scope"] = json!("complete_output");
    let mut n = 0;
    loop {
        value["max_tokens"] = json!(n / 4);
        value["estimated_tokens"] = json!(n / 4);
        value["output_characters"] = json!(n);
        let expected = serde_json::to_string_pretty(&value).unwrap();
        let chars = expected.chars().count();
        if n == chars {
            return (n / 4, expected);
        }
        n = chars;
    }
}

#[test]
fn keep_the_longest_complete_prefix_within_each_deletion_priority() {
    let fields = [
        "children",
        "references",
        "symbols",
        "files",
        "history",
        "memories",
        "evidence",
    ];
    for (pos, field) in fields.iter().enumerate() {
        let mut details = json!({"query_type":"task", "revision":i64::MIN, "trace":null});
        for key in fields {
            details[key] = json!([{"type":key}]);
        }
        details[*field] = Value::Array(
            (0..25)
                .map(|i| json!({"id":i, "name":"文件\\索引 \"🌙\"\n\t\u{0}", "items":[null,[],{"i":-3}]}))
                .collect(),
        );
        for keep in [0, 1, 9, 10, 20, 23, 24] {
            let mut prefix = details.clone();
            for earlier in &fields[..pos] {
                prefix[*earlier] = json!([]);
            }
            prefix[*field].as_array_mut().unwrap().truncate(keep);
            let (budget, expected) = at_limit(prefix);
            let found = bounded_output(details.clone(), budget).unwrap();
            assert_eq!(found.output, expected, "{field}: {keep}");
            assert!(found.truncated);
            assert_eq!(found.estimated_tokens, budget);
            assert_eq!(found.characters, expected.chars().count());
        }
    }
}

#[test]
fn a_tiny_budget_preserves_legacy_shape_and_input_validation() {
    assert!(bounded_output(Value::Null, 0).is_err());
    let input = json!({"query_type":"file", "revision":-1, "symbols":vec![123; 200]});
    for budget in [0, 1] {
        let answer = bounded_output(input.clone(), budget).unwrap();
        assert!(answer.output.is_empty() && answer.truncated);
        assert_eq!((answer.characters, answer.estimated_tokens), (0, 0));
    }
    let answer = bounded_output(input, 128).unwrap();
    let parsed: Value = serde_json::from_str(&answer.output).unwrap();
    assert!(answer.truncated && !parsed["symbols"].as_array().unwrap().is_empty());
    assert_eq!(parsed["revision"], -1);
    for key in ["children", "references", "evidence"] {
        assert_eq!(parsed.get(key), Some(&Value::Null));
    }
    for key in ["files", "history", "memories"] {
        assert!(parsed.get(key).is_none());
    }
}
