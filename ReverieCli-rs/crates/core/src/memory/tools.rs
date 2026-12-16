use serde_json::Value;

pub fn tool_definitions() -> Vec<Value> {
    serde_json::from_str(include_str!("tool-definitions.json"))
        .expect("Static frozen MemoryOS contracts are valid JSON.")
}

pub fn canonical_tool(name: &str) -> Option<&'static str> {
    match name {
        "memory_manager" | "memory-manager" | "manage_memory" => Some("memory_manager"),
        "memory_retrieval" | "memory-retrieval" | "query_memory" | "memory_search" => {
            Some("memory_retrieval")
        }
        "evolution_feedback" | "feedback_evolution" | "learning_feedback" => {
            Some("evolution_feedback")
        }
        _ => None,
    }
}

/// Preserve the frozen class-level policy, including manager read actions.
pub fn tool_is_read_only(name: &str) -> bool {
    canonical_tool(name) == Some("memory_retrieval")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_tools_aliases_and_frozen_permission_classes_are_consistent() {
        let definitions = tool_definitions();
        assert_eq!(definitions.len(), 3);
        for definition in &definitions {
            let name = definition["function"]["name"].as_str().unwrap();
            assert_eq!(canonical_tool(name), Some(name));
            assert!(definition["function"]["parameters"]["required"].is_array());
        }
        for name in [
            "memory_retrieval",
            "memory-retrieval",
            "query_memory",
            "memory_search",
        ] {
            assert!(tool_is_read_only(name));
        }
        for name in [
            "memory_manager",
            "manage_memory",
            "evolution_feedback",
            "learning_feedback",
        ] {
            assert!(!tool_is_read_only(name));
        }
        assert_eq!(canonical_tool("aioMemory"), None);
    }
}
