use super::result::{assistant_visible, format_call_result};
use serde_json::Value;

/// The Host supplies only an already identified, saved MCP ToolResult.
/// A projection changes a model request copy; the saved/user-visible report stays intact.
pub(crate) fn project_saved_tool_result(report: &Value) -> Option<Value> {
    let mcp = report.get("data")?.get("mcp")?;
    let content = mcp.get("content")?.as_array()?;
    if content.iter().all(assistant_visible) {
        return None;
    }
    let mut visible = mcp.clone();
    visible["content"] = Value::Array(
        content
            .iter()
            .filter(|item| assistant_visible(item))
            .cloned()
            .collect(),
    );
    let formatted = format_call_result(&visible);
    let mut projected = report.clone();
    projected["output"] = Value::String(formatted.output.clone());
    if projected.get("error").is_some_and(|error| !error.is_null()) {
        projected["error"] = Value::String(formatted.output);
    }
    projected["data"]["mcp"] = formatted.history_result;
    Some(projected)
}

#[cfg(test)]
#[path = "model_projection/tests.rs"]
mod tests;
