use super::*;

pub fn tool_definition() -> Value {
    json!({"type":"function","function":{"name":"subagent","description":"Delegate a self-contained bounded investigation or validation to a configured Subagent through the unified host runtime. Workers are read-only by default, cannot control the desktop or delegate, and require an explicit write_scope within the parent's allowed scope for edits. External context and extension definitions never grant permissions.","parameters":{"type":"object","properties":{
        "action":{"type":"string","enum":["list","create","delete","set_model","delegate","start","status","cancel","wait","remember","context","forget","clear_context"]},
        "subagent_id":{"type":"string"},"task":{"type":"string"},"expected_output":{"type":"string"},
        "read_scope":{"type":"array","items":{"type":"string"}},"write_scope":{"type":"array","items":{"type":"string"}},
        "mode":{"type":"string","enum":["reverie","reverie-gamer","reverie-atlas","writer"]},"model_ref":{"type":"object"},
        "worker_role":{"type":"string","enum":["context_expert","validator"],"default":"context_expert"},"run_id":{"type":"string"},
        "context_key":{"type":"string"},"context_value":{},"context_keys":{"type":"array","items":{"type":"string"}},"retain_summary":{"type":"boolean","default":false},
        "timeout":{"type":"number","minimum":0}},"required":["action"],"additionalProperties":false}}})
}
