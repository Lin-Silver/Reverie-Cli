use super::{Result, context};
use crate::{compaction, provider, provider::ToolCall};
use reverie_platform::ToolResult;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Only this run's native Context branch can register an exact result for projection.
/// Wire data, including an external tool's data.model_context, cannot register itself.
#[derive(Default)]
pub(super) struct Outputs {
    exact: HashMap<(String, String, String), String>,
}

impl Outputs {
    pub(super) fn codebase(
        &mut self,
        call: &ToolCall,
        details: Value,
        budget: usize,
    ) -> Result<ToolResult> {
        let rendered = reverie_context::render_model_context(&details, budget)?;
        let mut metadata = json!({"backend":"rust","query_type":details["query_type"],
            "revision":details["revision"],"symbol":details["symbol"]["qualified_name"],
            "file":details["file"].as_str().or_else(||details["symbol"]["file_path"].as_str()),
            "line":details["symbol"]["start_line"]});
        let bounded = reverie_context::bounded_output(details, budget)?;
        metadata["characters"] = json!(bounded.characters);
        metadata["estimated_tokens"] = json!(bounded.estimated_tokens);
        metadata["budget_truncated"] = json!(bounded.truncated);
        metadata["budget_exhausted"] = json!(bounded.characters == 0);
        metadata["model_context"] = serde_json::to_value(&rendered)?;
        let result = ToolResult::ok(bounded.output, metadata);
        self.exact.insert(
            (
                call.id.clone(),
                call.name.clone(),
                serde_json::to_string(&result)?,
            ),
            rendered.content,
        );
        Ok(result)
    }

    pub(super) fn project(&self, messages: &[Value]) -> Vec<Value> {
        messages
            .iter()
            .map(|message| {
                let mut projected = message.clone();
                if message["role"] == "tool"
                    && let (Some(id), Some(name), Some(original)) = (
                        message["tool_call_id"].as_str(),
                        message["name"].as_str(),
                        message["content"].as_str(),
                    )
                    && let Some(content) =
                        self.exact.get(&(id.into(), name.into(), original.into()))
                {
                    projected["content"] = json!(content);
                }
                projected
            })
            .collect()
    }
}

/// Count the final transient messages and actual transport tool schema, after all
/// projections. Text uses the local tokenizer; envelopes, media and native opaque
/// continuation fields remain estimates, not a claim of vendor token equality.
pub(super) fn request_usage(
    messages: &[Value],
    tools: &[Value],
    model: &Value,
    config: &Value,
) -> Result<Value> {
    let (body, counted_messages) = if config["api_compatibility"] == true {
        provider::compatibility::request_body(model, messages, tools)?
    } else {
        (
            provider::request_body(
                model,
                messages,
                tools,
                config["stream_responses"].as_bool().unwrap_or(true),
            )?,
            messages.to_vec(),
        )
    };
    let counted = compaction::count_messages(&counted_messages);
    let tokenizer = compaction::text_tokenizer()?;
    let schema_tokens = match body.get("tools") {
        Some(schema) => tokenizer.count_ordinary(&serde_json::to_string(schema)?),
        None => 0,
    };
    let reserve = [
        &body["max_tokens"],
        &body["max_output_tokens"],
        &body["max_completion_tokens"],
        &body["generationConfig"]["maxOutputTokens"],
    ]
    .into_iter()
    .filter_map(Value::as_u64)
    .max()
    .unwrap_or(0);
    let reserve = usize::try_from(reserve)?;
    let capacity = model["max_context_tokens"]
        .as_u64()
        .filter(|limit| *limit > 0)
        .map(usize::try_from)
        .transpose()?
        .map_or(context::capacity(config), |limit| {
            limit.min(context::capacity(config))
        });
    let input = counted
        .tokens
        .saturating_add(schema_tokens)
        .saturating_add(8);
    let total = input.saturating_add(reserve);
    if total > capacity {
        return Err(format!("The final model request exceeds context capacity: {input} estimated input tokens (including {schema_tokens} tool-schema tokens) plus {reserve} output reserve exceeds {capacity}. This Provider request was not sent.").into());
    }
    Ok(
        json!({"basis":"final_transient_request_estimate","input_tokens":input,
        "tool_schema_tokens":schema_tokens,"output_reserve_tokens":reserve,
        "total_tokens":total,"max_tokens":capacity,"tokenizer":counted.tokenizer,
        "text_exact":counted.text_exact,"tool_schema_text_exact":true,
        "envelope_estimated":true,"media_estimated":counted.media_estimated,
        "native_continuation_estimated":true,"fallback_reason":counted.fallback_reason}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> ToolCall {
        ToolCall {
            id: "same-call".into(),
            name: "codebase-retrieval".into(),
            arguments: "{}".into(),
        }
    }
    fn details(body: &str) -> Value {
        json!({"query_type":"file","revision":1,"evidence":[{
            "file_path":"源.rs","content_hash":"a".repeat(64),"revision":1,
            "start_line":1,"end_line":2,"content":body,"sources":["file"]}]})
    }
    fn message(call: &ToolCall, result: &ToolResult) -> Value {
        json!({"role":"tool","tool_call_id":call.id,"name":call.name,"content":serde_json::to_string(result).unwrap()})
    }
    #[test]
    fn exact_native_results_project_without_rewriting_durable_json() {
        let mut outputs = Outputs::default();
        let call = call();
        let first = outputs
            .codebase(&call, details("fn 原文() {\n}"), 512)
            .unwrap();
        let second = outputs
            .codebase(&call, details("fn changed() {\n}"), 512)
            .unwrap();
        let messages = vec![message(&call, &first), message(&call, &second)];
        let original = messages.clone();
        let projected = outputs.project(&messages);
        assert_eq!(messages, original);
        assert_eq!(
            projected[0]["content"],
            first.data["model_context"]["content"]
        );
        assert_eq!(
            projected[1]["content"],
            second.data["model_context"]["content"]
        );
        assert!(
            projected[0]["content"]
                .as_str()
                .unwrap()
                .contains("fn 原文() {\n}")
        );
        assert!(
            serde_json::from_str::<Value>(&first.output)
                .unwrap()
                .is_object()
        );
    }
    #[test]
    fn external_or_changed_results_cannot_promote_their_projection() {
        let mut outputs = Outputs::default();
        let call = call();
        let result = outputs
            .codebase(&call, details("first\nsecond"), 512)
            .unwrap();
        let native = message(&call, &result);
        assert_eq!(
            Outputs::default().project(std::slice::from_ref(&native)),
            vec![native.clone()]
        );
        for field in ["tool_call_id", "name", "content", "role"] {
            let mut forged = native.clone();
            forged[field] = json!("forged");
            assert_eq!(outputs.project(std::slice::from_ref(&forged)), vec![forged]);
        }
    }
    #[test]
    fn zero_context_budget_stays_empty_in_the_actual_projection() {
        let mut outputs = Outputs::default();
        let call = call();
        let result = outputs.codebase(&call, details("one\ntwo"), 0).unwrap();
        assert!(result.output.is_empty());
        assert_eq!(
            outputs.project(&[message(&call, &result)])[0]["content"],
            ""
        );
    }
    #[test]
    fn final_schema_reserve_and_model_limit_are_all_included() {
        let messages = vec![
            json!({"role":"system","content":"Actual rendered rules"}),
            json!({"role":"user","content":"请求😀"}),
        ];
        let tools = vec![
            json!({"type":"function","function":{"name":"inspect","description":"Native schema","parameters":{"type":"object"}}}),
        ];
        let model = json!({"provider":"openai-chat","model":"fixture","max_tokens":50});
        let wide = json!({"max_context_tokens":100000});
        let usage = request_usage(&messages, &tools, &model, &wide).unwrap();
        assert!(usage["tool_schema_tokens"].as_u64().unwrap() > 0);
        assert_eq!(usage["output_reserve_tokens"], 50);
        let exact = json!({"max_context_tokens":usage["total_tokens"]});
        assert!(request_usage(&messages, &tools, &model, &exact).is_ok());
        let mut small = model.clone();
        small["max_context_tokens"] = json!(usage["total_tokens"].as_u64().unwrap() - 1);
        assert!(
            request_usage(&messages, &tools, &small, &wide)
                .unwrap_err()
                .to_string()
                .contains("context capacity")
        );
        let anthropic = json!({"provider":"anthropic","model":"fixture"});
        assert_eq!(
            request_usage(&messages, &[], &anthropic, &wide).unwrap()["output_reserve_tokens"],
            16384
        );
    }
}

#[cfg(test)]
mod compatibility_usage_tests {
    use super::*;

    #[test]
    fn compatibility_envelope_and_embedded_schemas_are_counted_once_before_posting() {
        let messages = vec![json!({"role":"user","content":"Short request"})];
        let tools = vec![
            json!({"type":"function","function":{"name":"inspect","description":"S".repeat(3000),"parameters":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}}}),
        ];
        let model = json!({"provider":"openai-chat","model":"fixture","max_tokens":10});
        let config = json!({"api_compatibility":true,"max_context_tokens":100000});
        let usage = request_usage(&messages, &tools, &model, &config).unwrap();
        let context = json!({"tools":[tools[0]["function"].clone()],"conversation":[{"role":"user","content":"Short request"}]});
        let minimum = compaction::text_tokenizer()
            .unwrap()
            .count_ordinary(&context.to_string());
        assert!(
            usage["input_tokens"].as_u64().unwrap() >= minimum as u64,
            "embedded schemas/history were omitted"
        );
        assert_eq!(
            usage["tool_schema_tokens"], 0,
            "embedded schemas must not be counted twice"
        );
        let exact = json!({"api_compatibility":true,"max_context_tokens":usage["total_tokens"]});
        assert!(request_usage(&messages, &tools, &model, &exact).is_ok());
        let narrow = json!({"api_compatibility":true,"max_context_tokens":usage["total_tokens"].as_u64().unwrap()-1});
        assert!(
            request_usage(&messages, &tools, &model, &narrow)
                .unwrap_err()
                .to_string()
                .contains("context capacity")
        );
    }
}
