use serde_json::Value;

// Inspect all reserved spellings, even when the current dialect only follows one of them.
// The caller still compiles the original schema offline, including unresolved local edges.
pub(crate) fn local_references(schema: &Value) -> bool {
    jsonschema::inspect_schema_objects(schema, |object| {
        ["$ref", "$dynamicRef", "$recursiveRef"]
            .into_iter()
            .filter_map(|keyword| object.get(keyword))
            .all(|value| {
                value
                    .as_str()
                    .is_some_and(|reference| reference.is_empty() || reference.starts_with('#'))
            })
    })
}
