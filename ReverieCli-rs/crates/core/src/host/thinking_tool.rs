use super::Run;
use crate::Result;
use reverie_platform::ToolResult;
use serde_json::{Value, json};

pub(super) const NAME: &str = "deep_think";
pub(super) const ALIASES: [&str; 3] = ["think", "think_tool", "deep_thinking"];

pub(super) fn is_tool(name: &str) -> bool {
    name == NAME || ALIASES.contains(&name)
}

pub(super) fn append(tools: &mut Vec<Value>, config: &Value) {
    if config["thinking_tool"] == true {
        tools.push(json!({"type":"function","function":{
            "name":NAME,
            "description":"Record a concise public analysis or next-step summary in the conversation. This is user-visible tool output, not private reasoning, and performs no workspace action. Use a working tool or answer the user after planning.",
            "parameters":{"type":"object","properties":{
                "thought":{"type":"string","description":"A nonempty public summary, not hidden reasoning."},
                "topic":{"type":["string","null"]},
                "next_step":{"type":["string","null"]}
            },"required":["thought"],"additionalProperties":false}
        }}));
    }
}

pub(super) fn admit(run: &Run, args: &Value) -> Result<()> {
    if run.config["thinking_tool"] != true {
        return Err("Thinking Tool is disabled for this run.".into());
    }
    if run.model["tool_calling"] == false {
        return Err("The selected model does not allow tool calling.".into());
    }
    if run.thinking_guard.suppressed() {
        return Err("Thinking Tool is suppressed until real tool work completes.".into());
    }
    let fields = args
        .as_object()
        .ok_or("Thinking Tool arguments must be an object.")?;
    if fields
        .keys()
        .any(|key| !["thought", "topic", "next_step"].contains(&key.as_str()))
    {
        return Err("Thinking Tool accepts only thought, topic and next_step.".into());
    }
    if args["thought"]
        .as_str()
        .is_none_or(|text| text.trim().is_empty())
    {
        return Err("Thinking Tool thought must be nonempty text.".into());
    }
    for key in ["topic", "next_step"] {
        if let Some(value) = args.get(key)
            && !value.is_null()
            && !value.is_string()
        {
            return Err(format!("Thinking Tool {key} must be text or null.").into());
        }
    }
    Ok(())
}

pub(super) fn execute(args: &Value) -> ToolResult {
    ToolResult::ok(
        args["thought"].as_str().unwrap_or_default(),
        json!({"tag":"think_tool","thought":args["thought"],"topic":args["topic"],"next_step":args["next_step"]}),
    )
}

#[derive(Default)]
pub(super) struct Guard {
    batches: u8,
}

impl Guard {
    pub(super) fn suppressed(&self) -> bool {
        self.batches >= 4
    }

    pub(super) fn instruction(&self) -> Option<&'static str> {
        if self.suppressed() {
            Some(
                "The public summary tool is temporarily unavailable after repeated summary-only turns. Use a working tool or answer the user from the information already available.",
            )
        } else if self.batches >= 2 {
            Some(
                "You have recorded consecutive public summaries without completing other work. Take the next concrete step with a working tool or answer the user.",
            )
        } else {
            None
        }
    }

    pub(super) fn complete_batch(&mut self, summaries_only: bool) {
        if summaries_only {
            self.batches = self.batches.saturating_add(1).min(4);
        }
    }

    pub(super) fn activity(&mut self, activity: &Value) {
        if activity["success"] == true
            && activity["status"] == "success"
            && activity["tool_name"]
                .as_str()
                .is_some_and(|name| !is_tool(name))
        {
            self.batches = 0;
        }
    }
}
