use super::*;
use request::{content, image_url, native};

pub(super) fn body(
    model: &Value,
    messages: &[Value],
    tools: &[Value],
    stream: bool,
) -> Result<Value> {
    let mut input = Vec::new();
    for message in messages {
        if message["role"] == "tool" {
            input.push(json!({"type":"function_call_output","call_id":message["tool_call_id"],"output":message["content"]}));
            continue;
        }
        if let Some(items) = native(message, "openai-responses", model) {
            input.extend(items);
            continue;
        }
        let mut blocks = Vec::new();
        for block in content(&message["content"])? {
            match block["type"].as_str().unwrap_or("") {
                "text" | "input_text" | "output_text" => blocks.push(json!({"type":"input_text","text":block["text"]})),
                "image_url" => blocks.push(json!({"type":"input_image","image_url":image_url(&block)?,"detail":block["image_url"]["detail"].as_str().unwrap_or("auto")})),
                "input_image" | "input_file" => blocks.push(block),
                kind => return Err(format!("Unsupported Responses content block: {kind}.").into()),
            }
        }
        if !blocks.is_empty() {
            input.push(json!({"role":message["role"],"content":blocks}));
        }
        if let Some(calls) = message["tool_calls"].as_array() {
            for call in calls {
                input.push(json!({"type":"function_call","call_id":call["id"],"name":call["function"]["name"],"arguments":call["function"]["arguments"]}));
            }
        }
    }
    let mut body = json!({"model":model["model"],"input":input,"stream":stream,"store":false});
    if !tools.is_empty() {
        body["tools"]=json!(tools.iter().map(|tool|json!({"type":"function","name":tool["function"]["name"],"description":tool["function"]["description"],"parameters":tool["function"]["parameters"],"strict":tool["function"]["strict"].as_bool().unwrap_or(false)})).collect::<Vec<_>>());
    }
    Ok(body)
}

fn tool_index(event: &Value) -> Result<usize> {
    event["output_index"]
        .as_u64()
        .and_then(|index| usize::try_from(index).ok())
        .ok_or_else(|| "Responses tool event lacks a valid output index.".into())
}

fn identity<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>> {
    value
        .get(key)
        .map(|field| {
            field
                .as_str()
                .filter(|text| !text.is_empty())
                .ok_or_else(|| format!("Responses tool identity field {key} is invalid.").into())
        })
        .transpose()
}

fn merge_identity(current: &mut String, next: Option<&str>) -> Result<()> {
    if let Some(next) = next {
        if current.is_empty() {
            next.clone_into(current);
        } else if current.as_str() != next {
            return Err("Responses tool identity changed during streaming.".into());
        }
    }
    Ok(())
}

fn arguments(value: &Value) -> Result<&str> {
    value["arguments"]
        .as_str()
        .ok_or_else(|| "Responses tool arguments are missing.".into())
}

fn argument_object(args: &str) -> Result<Value> {
    crate::modes::strict_json(args)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| {
            "Completed Responses tool arguments must be an unambiguous JSON object.".into()
        })
}

fn check_arguments(previous: &str, next: &str, finalized: bool) -> Result<()> {
    let next_object = argument_object(next)?;
    if let Ok(previous_object) = argument_object(previous) {
        if previous_object == next_object {
            return Ok(());
        }
    } else if !finalized && next.starts_with(previous) {
        return Ok(());
    }
    Err("Responses tool arguments disagree with the streamed arguments.".into())
}

impl ModelTurn {
    pub(super) fn responses_delta(&mut self, value: &Value, emit: &impl Fn(Value)) -> Result<()> {
        let kind = value["type"].as_str().unwrap_or("");
        match kind {
            "response.output_text.delta" | "response.refusal.delta" => self.text(
                value["delta"]
                    .as_str()
                    .ok_or("Response text delta is missing.")?,
                false,
                emit,
            ),
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                self.text(value["delta"].as_str().unwrap_or(""), true, emit)
            }
            "response.output_item.added" | "response.output_item.done" => {
                let item = &value["item"];
                // Other output items do not use argument deltas. A completed
                // non-function item must never replace a pending local call.
                if item["type"] == "function_call" {
                    self.response_tool_item(tool_index(value)?, item, kind.ends_with(".done"))?;
                } else if let Ok(index) = tool_index(value)
                    && self.tool_calls.contains_key(&index)
                {
                    return Err("Responses output item replaced a streamed tool call.".into());
                }
            }
            "response.function_call_arguments.delta" => {
                let index = tool_index(value)?;
                self.response_tool_event_id(index, value)?;
                if self.blocks[&index]["finalized"] == true {
                    return Err("Responses tool arguments arrived after finalization.".into());
                }
                let delta = value["delta"]
                    .as_str()
                    .ok_or("Response argument delta is missing.")?;
                let call = self
                    .tool_calls
                    .get_mut(&index)
                    .ok_or("Responses tool call is missing.")?;
                if call.arguments.len().saturating_add(delta.len()) > 16 * 1024 * 1024 {
                    return Err("Responses tool arguments exceed the supported size.".into());
                }
                call.arguments.push_str(delta);
            }
            "response.function_call_arguments.done" => {
                let index = tool_index(value)?;
                self.response_tool_event_id(index, value)?;
                let actual = arguments(value)?;
                let call = self
                    .tool_calls
                    .get_mut(&index)
                    .ok_or("Responses tool call is missing.")?;
                check_arguments(
                    &call.arguments,
                    actual,
                    self.blocks[&index]["finalized"] == true,
                )?;
                actual.clone_into(&mut call.arguments);
                self.blocks.get_mut(&index).unwrap()["finalized"] = json!(true);
            }
            "response.completed" => self.response_full(&value["response"], emit)?,
            "response" => self.response_full(value, emit)?,
            "response.failed" | "response.incomplete" | "error" => {
                return Err("Responses generation did not complete.".into());
            }
            _ if value.get("output").is_some() => self.response_full(value, emit)?,
            _ if value.get("error").is_some() => {
                return Err("Responses returned a generation error.".into());
            }
            _ => {}
        }
        Ok(())
    }

    fn response_tool_event_id(&mut self, index: usize, event: &Value) -> Result<()> {
        let metadata = self
            .blocks
            .get_mut(&index)
            .ok_or("Responses arguments arrived before their owning call.")?;
        let mut item_id = metadata["id"].as_str().unwrap_or_default().to_owned();
        merge_identity(&mut item_id, identity(event, "item_id")?)?;
        metadata["id"] = json!(item_id);
        Ok(())
    }

    fn response_tool_item(&mut self, index: usize, item: &Value, done: bool) -> Result<()> {
        if !done && self.tool_calls.contains_key(&index) {
            return Err("Responses announced the same tool output twice.".into());
        }
        let (call, item_id) = self.response_tool_snapshot(index, item, done)?;
        self.blocks
            .insert(index, json!({"id":item_id,"finalized":done}));
        self.tool_calls.insert(index, call);
        Ok(())
    }

    // `blocks` is only temporary per-index metadata in this transport.
    // Persist the provider's original terminal output, never these fields.
    fn response_tool_snapshot(
        &self,
        index: usize,
        item: &Value,
        done: bool,
    ) -> Result<(ToolCall, String)> {
        let mut call = self.tool_calls.get(&index).cloned().unwrap_or(ToolCall {
            id: String::new(),
            name: String::new(),
            arguments: String::new(),
        });
        let mut item_id = self
            .blocks
            .get(&index)
            .and_then(|metadata| metadata["id"].as_str())
            .unwrap_or_default()
            .to_owned();
        merge_identity(&mut item_id, identity(item, "id")?)?;
        merge_identity(&mut call.id, identity(item, "call_id")?)?;
        merge_identity(&mut call.name, identity(item, "name")?)?;
        if done {
            if identity(item, "call_id")?.is_none() || identity(item, "name")?.is_none() {
                return Err("Completed Responses tool call has no identity.".into());
            }
            if item
                .get("status")
                .is_some_and(|status| status != "completed")
            {
                return Err("Completed Responses output contains an unfinished tool call.".into());
            }
            let actual = arguments(item)?;
            let finalized = self
                .blocks
                .get(&index)
                .is_some_and(|metadata| metadata["finalized"] == true);
            check_arguments(&call.arguments, actual, finalized)?;
            actual.clone_into(&mut call.arguments);
        } else if item.get("arguments").is_some() {
            arguments(item)?.clone_into(&mut call.arguments);
        }
        Ok((call, item_id))
    }

    fn response_full(&mut self, value: &Value, emit: &impl Fn(Value)) -> Result<()> {
        if value["status"] != "completed" {
            return Err("Responses generation is incomplete or failed.".into());
        }
        let output = value["output"]
            .as_array()
            .ok_or("Response output is missing.")?;
        let mut text = String::new();
        let mut reasoning = String::new();
        let mut calls = BTreeMap::new();
        let mut used_call_ids = std::collections::BTreeSet::new();
        let mut used_item_ids = std::collections::BTreeSet::new();
        for (index, item) in output.iter().enumerate() {
            if item["type"] == "function_call" {
                let (call, item_id) = self.response_tool_snapshot(index, item, true)?;
                if !used_call_ids.insert(call.id.clone())
                    || (!item_id.is_empty() && !used_item_ids.insert(item_id))
                {
                    return Err("Responses completed output repeats a tool call identity.".into());
                }
                calls.insert(index, call);
            } else if item["type"] == "message" {
                for part in item["content"].as_array().into_iter().flatten() {
                    if part["type"] == "output_text" {
                        text.push_str(part["text"].as_str().unwrap_or(""));
                    } else if part["type"] == "refusal" {
                        text.push_str(part["refusal"].as_str().unwrap_or(""));
                    }
                }
            } else if item["type"] == "reasoning" {
                for part in item["summary"].as_array().into_iter().flatten() {
                    reasoning.push_str(part["text"].as_str().unwrap_or(""));
                }
            }
        }
        if self
            .tool_calls
            .keys()
            .any(|index| !calls.contains_key(index))
        {
            return Err("Responses completed output omitted a streamed tool call.".into());
        }
        let suffix = text
            .strip_prefix(&self.content)
            .ok_or("Final response differs from the emitted stream.")?
            .to_owned();
        self.text(&suffix, false, emit);
        if let Some(suffix) = reasoning.strip_prefix(&self.reasoning) {
            self.text(suffix, true, emit);
        }
        self.tool_calls = calls;
        self.usage = value["usage"].clone();
        self.finished = true;
        self.finish_reason = Some(
            if self.tool_calls.is_empty() {
                "stop"
            } else {
                "tool_calls"
            }
            .into(),
        );
        self.native = Some(json!(output));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, call_id: &str, name: &str, args: &str) -> Value {
        json!({"type":"function_call","id":id,"call_id":call_id,"name":name,"arguments":args})
    }

    fn event(kind: &str, item: &Value, index: usize) -> Value {
        json!({"type":format!("response.output_item.{kind}"),"output_index":index,"item":item})
    }

    fn delta(index: usize, id: &str, delta: &str) -> Value {
        json!({"type":"response.function_call_arguments.delta","output_index":index,"item_id":id,"delta":delta})
    }

    fn done(index: usize, id: &str, args: &str) -> Value {
        json!({"type":"response.function_call_arguments.done","output_index":index,"item_id":id,"arguments":args})
    }

    fn completed(output: &[Value]) -> Value {
        json!({"type":"response.completed","response":{"status":"completed","output":output,"usage":{"input_tokens":5,"output_tokens":3}}})
    }

    fn decode(turn: &mut ModelTurn, events: &[Value]) -> Result<()> {
        // Parse the actual SSE framing, but never dispatch or invoke any tool.
        let wire = events
            .iter()
            .map(|event| format!("data: {event}\r\n\r\n"))
            .collect::<String>();
        let mut events = Events::default();
        for bytes in wire.as_bytes().chunks(7) {
            events.push(bytes, Transport::Responses, turn, &|_| {})?;
        }
        Ok(())
    }

    #[test]
    fn interleaved_chunks_and_immutable_completed_native_payload() {
        let first = item("item1", "call1", "inert_one", r#"{"a": "雨"}"#);
        let second = item("item2", "call2", "inert_two", "{}");
        let output = [first.clone(), second.clone()];
        let records = [
            event("added", &item("item1", "call1", "inert_one", ""), 0),
            event("added", &item("item2", "call2", "inert_two", ""), 1),
            delta(0, "item1", r#"{"a":"#),
            delta(1, "item2", "{}"),
            done(1, "item2", "{}"),
            event("done", &second, 1),
            delta(0, "item1", r#" "雨"}"#),
            done(0, "item1", r#"{"a":"雨"}"#),
            event("done", &first, 0),
            completed(&output),
        ];
        let mut turn = ModelTurn::default();
        decode(&mut turn, &records).unwrap();
        assert!(turn.finished);
        assert_eq!(turn.tool_calls.len(), 2);
        assert_eq!(turn.tool_calls[&0].id, "call1");
        assert_eq!(turn.tool_calls[&0].arguments, r#"{"a": "雨"}"#);
        assert_eq!(turn.tool_calls[&1].id, "call2");
        assert_eq!(turn.usage, json!({"input_tokens":5,"output_tokens":3}));
        assert_eq!(turn.native, Some(json!(output)));
    }

    #[test]
    fn sparse_gateway_events_and_terminal_snapshot_are_valid() {
        let old = json!({"type":"function_call","call_id":"call","name":"inert","arguments":"{}"});
        let mut start = old.clone();
        start["arguments"] = json!("");
        for records in [
            vec![completed(std::slice::from_ref(&old))],
            vec![
                event("added", &start, 0),
                json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{"}),
                completed(std::slice::from_ref(&old)),
            ],
        ] {
            let mut turn = ModelTurn::default();
            decode(&mut turn, &records).unwrap();
            assert!(turn.finished);
            assert_eq!(turn.tool_calls[&0].arguments, "{}");
        }
    }

    #[test]
    fn conflicting_identity_arguments_or_missing_output_never_finalize() {
        let start = event("added", &item("id", "call", "inert", ""), 0);
        let fragment = delta(0, "id", r#"{"a":1"#);
        let expected = item("id", "call", "inert", r#"{"a":1}"#);
        let finalized = done(0, "id", r#"{"a":1}"#);
        let replacement = item("id", "call", "inert", r#"{"a":2}"#);

        let broken = [
            vec![start.clone(), delta(0, "some-other-id", "{}")],
            vec![start.clone(), fragment.clone(), done(0, "id", r#"{"a":2}"#)],
            vec![
                start.clone(),
                fragment.clone(),
                event("done", &replacement, 0),
            ],
            vec![start.clone(), fragment.clone(), completed(&[replacement])],
            vec![start.clone(), fragment.clone(), completed(&[])],
            vec![
                start.clone(),
                completed(&[item("id", "other-call", "inert", "{}")]),
            ],
            vec![
                start.clone(),
                completed(&[item("id", "call", "inert_other_name", "{}")]),
            ],
            vec![
                start.clone(),
                completed(&[item("other-id", "call", "inert", "{}")]),
            ],
            vec![
                start.clone(),
                fragment.clone(),
                finalized.clone(),
                delta(0, "id", " "),
            ],
            vec![
                start,
                fragment,
                finalized,
                completed(&[expected, item("id2", "call", "inert", "{}")]),
            ],
            vec![completed(&[item(
                "id",
                "call",
                "inert",
                r#"{"a":1,"a":2}"#,
            )])],
        ];
        for (i, records) in broken.iter().enumerate() {
            let mut turn = ModelTurn::default();
            let result = decode(&mut turn, records);
            assert!(
                result.is_err(),
                "malformed record combination {i} unexpectedly succeeded"
            );
            assert!(!turn.finished);
            assert!(turn.native.is_none());
        }
    }
}
