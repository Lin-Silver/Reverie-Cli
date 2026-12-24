//! Passive rendering of the existing local context estimate.
//! Missing receipt fields are never replaced with inferred values.
use serde_json::Value;

pub(super) fn format_context_usage(usage: &Value) -> String {
    let Some(max) = usage["max_tokens"].as_u64().filter(|value| *value > 0) else {
        return String::new();
    };
    let scope = match usage["basis"].as_str() {
        Some("native_next_request_estimate") => "Next request",
        Some("saved_native_context_estimate") => "Saved context",
        _ => "Context (basis unconfirmed)",
    };
    let tokens = usage["total_tokens"]
        .as_u64()
        .map(|total| format!("~{total}/{max} tokens"))
        .unwrap_or_else(|| format!("token estimate unconfirmed / {max} capacity"));
    let percentage = usage["percentage"]
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| format!("{value:.0}% local estimate"))
        .unwrap_or_else(|| "local percentage unconfirmed".into());
    let mut label = format!("{scope} {tokens} ({percentage})");
    let policy = &usage["compaction_policy"];
    if policy["mode"] == "assistant_messages" {
        let count = policy["original_assistant_messages"]
            .as_u64()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unconfirmed".into());
        let threshold = policy["threshold"]
            .as_u64()
            .filter(|value| *value > 0)
            .map(|value| value.to_string())
            .unwrap_or_else(|| "unconfirmed".into());
        label.push_str(&format!(
            " · 计次模式 {count}/{threshold} original assistant messages"
        ));
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn complete_native_estimates_and_custom_message_policy_keep_their_original_label() {
        let saved = json!({"basis":"saved_native_context_estimate","max_tokens":10000,"total_tokens":0,"percentage":0.0});
        assert_eq!(
            format_context_usage(&saved),
            "Saved context ~0/10000 tokens (0% local estimate)"
        );
        let next = json!({"basis":"native_next_request_estimate","max_tokens":1000,"total_tokens":1250,"percentage":125.0,
            "compaction_policy":{"mode":"assistant_messages","original_assistant_messages":0,"threshold":130}});
        assert_eq!(
            format_context_usage(&next),
            "Next request ~1250/1000 tokens (125% local estimate) · 计次模式 0/130 original assistant messages"
        );
    }

    #[test]
    fn missing_local_estimate_fields_do_not_become_fabricated_zero_or_default_threshold() {
        let receipt = json!({"max_tokens":32000,"compaction_policy":{"mode":"assistant_messages"}});
        let shown = format_context_usage(&receipt);
        assert_eq!(
            shown,
            "Context (basis unconfirmed) token estimate unconfirmed / 32000 capacity (local percentage unconfirmed) · 计次模式 unconfirmed/unconfirmed original assistant messages"
        );
        assert!(
            !shown.contains("Saved context")
                && !shown.contains("~0/")
                && !shown.contains("0%")
                && !shown.contains("/95")
        );
    }

    #[test]
    fn mixed_fields_are_kept_without_promoting_invalid_values_to_valid_estimates() {
        let receipt = json!({"basis":"saved_native_context_estimate","max_tokens":64000,"total_tokens":4000,"percentage":-1,
           "compaction_policy":{"mode":"assistant_messages","original_assistant_messages":17,"threshold":0}});
        assert_eq!(
            format_context_usage(&receipt),
            "Saved context ~4000/64000 tokens (local percentage unconfirmed) · 计次模式 17/unconfirmed original assistant messages"
        );
        let receipt = json!({"basis":"native_next_request_estimate","max_tokens":64000,"total_tokens":"4000","percentage":6.25,
          "compaction_policy":{"mode":"assistant_messages","original_assistant_messages":-1,"threshold":181}});
        assert_eq!(
            format_context_usage(&receipt),
            "Next request token estimate unconfirmed / 64000 capacity (6% local estimate) · 计次模式 unconfirmed/181 original assistant messages"
        );
    }

    #[test]
    fn unavailable_or_zero_capacity_remains_blank_for_existing_tui_fallback() {
        for receipt in [
            Value::Null,
            json!({}),
            json!({"max_tokens":0}),
            json!({"max_tokens":"1000"}),
        ] {
            assert_eq!(format_context_usage(&receipt), "");
        }
    }
}
