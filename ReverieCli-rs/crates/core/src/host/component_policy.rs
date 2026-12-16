use crate::{
    Result,
    plugins::components::{ToolPolicy, ToolSelector},
};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

pub(super) fn aliases() -> BTreeMap<String, String> {
    [
        ("Bash", "command_exec"),
        ("Read", "file_ops"),
        ("Write", "create_file"),
        ("Edit", "str_replace_editor"),
        ("think", "deep_think"),
        ("think_tool", "deep_think"),
        ("deep_thinking", "deep_think"),
    ]
    .into_iter()
    .map(|(alias, native)| (alias.into(), native.into()))
    .collect()
}

fn glob(pattern: &str, value: &str) -> bool {
    let pieces = pattern.split('*').collect::<Vec<_>>();
    if pieces.len() == 1 {
        return pattern == value;
    }
    let Some(mut rest) = value.strip_prefix(pieces[0]) else {
        return false;
    };
    for piece in &pieces[1..pieces.len() - 1] {
        let Some(at) = rest.find(piece) else {
            return false;
        };
        rest = &rest[at + piece.len()..];
    }
    rest.ends_with(pieces[pieces.len() - 1])
}

fn canonical(name: &str) -> &str {
    if reverie_platform::command::is_command(name) {
        "command_exec"
    } else if super::thinking_tool::is_tool(name) {
        super::thinking_tool::NAME
    } else if super::context::is_tool(name) {
        "context_management"
    } else if matches!(
        name,
        "codebase_retrieval" | "retrieve_codebase" | "repo_context"
    ) {
        "codebase-retrieval"
    } else if matches!(name, "skill_search" | "skills_help") {
        "skill_lookup"
    } else if crate::views::render::ALIASES.contains(&name) {
        "render_view"
    } else {
        crate::memory::canonical_tool(name).unwrap_or_else(|| crate::modes::canonical_tool(name))
    }
}

fn matches(selector: &ToolSelector, name: &str, args: &Value, root: &Path) -> Result<bool> {
    let native = canonical(name);
    let alias = match native {
        "command_exec" => Some(("Bash", "command_exec")),
        "file_ops" if reverie_platform::is_read_only(native, args) => Some(("Read", "file_ops")),
        "str_replace_editor" if args["command"] == "view" => Some(("Read", "file_ops")),
        "str_replace_editor" if args["command"] == "create" => Some(("Write", "create_file")),
        "str_replace_editor" => Some(("Edit", "str_replace_editor")),
        "create_file" => Some(("Write", "create_file")),
        _ => None,
    };
    let matched_name = (selector.tool == native
        && (glob(&selector.declared_tool, native)
            || native == super::thinking_tool::NAME
                && super::thinking_tool::ALIASES
                    .iter()
                    .any(|alias| glob(&selector.declared_tool, alias))))
        || alias.is_some_and(|(alias, target)| {
            selector.tool == target && glob(&selector.declared_tool, alias)
        });
    if !matched_name {
        return Ok(false);
    }
    let Some(pattern) = &selector.argument_pattern else {
        return Ok(true);
    };
    if native == "command_exec" {
        return Ok(args["command"]
            .as_str()
            .is_some_and(|command| glob(pattern, command)));
    }
    if matches!(native, "file_ops" | "str_replace_editor" | "create_file") {
        let requested = args["path"]
            .as_str()
            .ok_or("A parameterized file selector requires its path.")?;
        let resolved = reverie_platform::workspace_path(root, requested)?;
        let canonical_root = root.canonicalize()?;
        let relative = resolved
            .strip_prefix(&canonical_root)?
            .to_string_lossy()
            .replace('\\', "/");
        let absolute = resolved.to_string_lossy().replace('\\', "/");
        let pattern = pattern.replace('\\', "/");
        #[cfg(windows)]
        let (pattern, relative, absolute) = (
            pattern.to_lowercase(),
            relative.to_lowercase(),
            absolute.to_lowercase(),
        );
        return Ok(glob(&pattern, &relative) || glob(&pattern, &absolute));
    }
    Err(
        "Parameterized plugin selectors are not implemented for this tool; no call was authorized."
            .into(),
    )
}

pub(super) fn authorize(policy: &ToolPolicy, name: &str, args: &Value, root: &Path) -> Result<()> {
    for selector in &policy.deny {
        if matches(selector, name, args, root)? {
            return Err("Plugin command tool ceiling denies this call.".into());
        }
    }
    if let Some(allowed) = &policy.allow {
        for selector in allowed {
            if matches(selector, name, args, root)? {
                return Ok(());
            }
        }
        return Err("Plugin command tool ceiling does not allow this call.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn selector(declared: &str, tool: &str, pattern: Option<&str>) -> ToolSelector {
        ToolSelector {
            raw: declared.into(),
            declared_tool: declared.into(),
            tool: tool.into(),
            argument_pattern: pattern.map(str::to_owned),
        }
    }

    #[test]
    fn empty_ceiling_blocks_native_early_dispatch_and_command_aliases() {
        let root = tempfile::tempdir().unwrap();
        let policy = ToolPolicy {
            tools: Default::default(),
            allow: Some(Vec::new()),
            deny: Vec::new(),
        };
        for (name, args) in [
            ("userInput", json!({"question":"no bypass"})),
            ("file_ops", json!({"operation":"read","path":"missing"})),
            (
                "create_file",
                json!({"path":"must-not-write","content":"blocked"}),
            ),
            ("shell", json!({"command":"git log --oneline"})),
        ] {
            assert!(
                authorize(&policy, name, &args, root.path()).is_err(),
                "{name}"
            );
        }
        assert!(!root.path().join("must-not-write").exists());
    }

    #[test]
    fn read_alias_does_not_allow_mkdir_or_editor_mutation() {
        let root = tempfile::tempdir().unwrap();
        let policy = ToolPolicy {
            tools: Default::default(),
            allow: Some(vec![selector("Read*", "file_ops", Some("public/*"))]),
            deny: Vec::new(),
        };
        assert!(
            authorize(
                &policy,
                "file_ops",
                &json!({"operation":"read","path":"./public/note.txt"}),
                root.path()
            )
            .is_ok()
        );
        assert!(
            authorize(
                &policy,
                "str_replace_editor",
                &json!({"command":"view","path":"public/note.txt"}),
                root.path()
            )
            .is_ok()
        );
        for args in [
            json!({"operation":"mkdir","path":"public/new"}),
            json!({"operation":"read","path":"private/note.txt"}),
        ] {
            assert!(authorize(&policy, "file_ops", &args, root.path()).is_err());
        }
        assert!(
            authorize(
                &policy,
                "str_replace_editor",
                &json!({"command":"insert","path":"public/note.txt"}),
                root.path()
            )
            .is_err()
        );
    }

    #[test]
    fn deny_precedes_allow_and_write_alias_covers_editor_create() {
        let root = tempfile::tempdir().unwrap();
        let policy = ToolPolicy {
            tools: Default::default(),
            allow: Some(vec![
                selector("*", "create_file", None),
                selector("*", "str_replace_editor", None),
            ]),
            deny: vec![selector("Write", "create_file", Some("secret.txt"))],
        };
        for (name, args) in [
            ("create_file", json!({"path":"./secret.txt"})),
            (
                "str_replace_editor",
                json!({"command":"create","path":"secret.txt"}),
            ),
        ] {
            assert!(authorize(&policy, name, &args, root.path()).is_err());
        }
        assert!(
            authorize(
                &policy,
                "create_file",
                &json!({"path":"public.txt"}),
                root.path()
            )
            .is_ok()
        );
    }

    #[test]
    fn shell_aliases_keep_actual_command_predicates_and_deny_precedence() {
        let root = tempfile::tempdir().unwrap();
        let policy = ToolPolicy {
            tools: Default::default(),
            allow: Some(vec![selector("Bash", "command_exec", Some("git log *"))]),
            deny: vec![selector("Bash", "command_exec", Some("git log *--output*"))],
        };
        assert!(
            authorize(
                &policy,
                "run_command",
                &json!({"command":"git log --oneline"}),
                root.path()
            )
            .is_ok()
        );
        assert!(
            authorize(
                &policy,
                "shell",
                &json!({"command":"git log --output=secret"}),
                root.path()
            )
            .is_err()
        );
        assert!(
            authorize(
                &policy,
                "terminal",
                &json!({"command":"git status"}),
                root.path()
            )
            .is_err()
        );
    }
}
