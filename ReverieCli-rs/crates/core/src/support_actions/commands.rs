use crate::Result;
use serde_json::{Value, json};

// Native descriptions deliberately describe only the current Rust handlers.
const NATIVE: &[(&str, &str, &str, &str, &str)] = &[
    (
        "help",
        "/help",
        "Core",
        "",
        "Print native terminal commands and keyboard controls.",
    ),
    (
        "exit",
        "/exit",
        "Core",
        "aliases: /quit, /q",
        "Stop active work and exit the terminal.",
    ),
    (
        "stop",
        "/stop",
        "Core",
        "alias: /cancel",
        "Cancel active terminal work.",
    ),
    (
        "model",
        "/model",
        "Models & Modes",
        "[id] | add <id> <base_url> [api_key_env] [--provider <transport>] | delete <number>",
        "List, select, add, or remove standard models.",
    ),
    (
        "mode",
        "/mode",
        "Models & Modes",
        "[reverie | atlas | writer]",
        "Show or change the conversation runtime mode while idle.",
    ),
    (
        "wstyle",
        "/wstyle",
        "Writer",
        "help | list | current | use <card-id>",
        "Manage Writer Cards using the native WStyle command handler.",
    ),
    (
        "export",
        "/export",
        "Sessions & Recovery",
        "[json | markdown] [path]",
        "Export the complete transcript and companion files to the workspace.",
    ),
    (
        "rewind",
        "/rewind",
        "Sessions & Recovery",
        "<message-count>",
        "Confirm an archive and rewind to a message boundary.",
    ),
    (
        "fork",
        "/fork",
        "Sessions & Recovery",
        "[message-count]",
        "Fork the conversation at a message boundary while preserving its source.",
    ),
    (
        "resume",
        "/resume",
        "Sessions & Recovery",
        "",
        "Resume the saved native run without replacing its prompt.",
    ),
    (
        "sessions",
        "/sessions",
        "Sessions & Recovery",
        "alias: /session",
        "Choose a saved conversation while idle.",
    ),
    (
        "session",
        "/session",
        "Sessions & Recovery",
        "new [name] | alias: /new [name]",
        "Create a conversation or open the conversation selector.",
    ),
    (
        "opencode",
        "/opencode",
        "Providers",
        "status | key | activate | model | key-env | url | refresh | preset",
        "Manage the native OpenCode provider and compatibility preset.",
    ),
    (
        "nvidia",
        "/nvidia",
        "Providers",
        "status | key | activate | model | thinking | key-env | url | endpoint | refresh",
        "Manage the native NVIDIA provider and catalog.",
    ),
    (
        "modelscope",
        "/modelscope",
        "Providers",
        "status | key | activate | model | thinking | key-env | endpoint | refresh",
        "Manage the native ModelScope provider and catalog.",
    ),
    (
        "skills",
        "/skills",
        "Tools & Context",
        "help",
        "Inspect and manage native skills and session pins.",
    ),
    (
        "skill",
        "/skill",
        "Tools & Context",
        "alias of /skills",
        "Inspect and manage native skills and session pins.",
    ),
    (
        "plugins",
        "/plugins",
        "Tools & Context",
        "help | alias: /plugin",
        "Inspect and manage native plugins.",
    ),
    (
        "markets",
        "/markets",
        "Tools & Context",
        "help | alias: /market",
        "Inspect and manage native extension markets.",
    ),
    (
        "mcp",
        "/mcp",
        "Tools & Context",
        "help",
        "Manage native MCP servers, tools, resources, prompts, and trust.",
    ),
    (
        "connectors",
        "/connectors",
        "Tools & Context",
        "help | alias: /connector",
        "Manage native connector catalogs, configuration, trust, and authentication.",
    ),
    (
        "compact",
        "/compact",
        "Tools & Context",
        "[focus]",
        "Compact the current conversation through its native run controller.",
    ),
    (
        "context",
        "/context",
        "Tools & Context",
        "index | usage",
        "Inspect context usage or index the workspace.",
    ),
    (
        "compaction",
        "/compaction",
        "Tools & Context",
        "mode on|off | threshold <N>",
        "Configure the assistant message count compaction gate.",
    ),
    (
        "settings",
        "/settings",
        "Project & Rules",
        "",
        "Print the current conversation's native settings.",
    ),
    (
        "statistics",
        "/statistics",
        "Project & Rules",
        "[session] [models [page] | daily [page]] [from YYYY-MM-DD] [to YYYY-MM-DD]",
        "Show native token usage and local price estimates in the terminal for the current project or active conversation; optional UTC date bounds are inclusive.",
    ),
    (
        "permission",
        "/permission",
        "Project & Rules",
        "strict | normal | auto | full_access | fallback wait|deny",
        "Change the native permission or approval fallback setting.",
    ),
    (
        "browser-profile",
        "/browser-profile",
        "Project & Rules",
        "persistent | ephemeral",
        "Choose the browser profile used by subsequent native work.",
    ),
    (
        "cli-prompt",
        "--prompt",
        "Core",
        "<text> [--project <directory>] [--session <id>] [--no-index] [--json]",
        "Run a native prompt without the interactive terminal.",
    ),
    (
        "cli-kernel-info",
        "--kernel-info",
        "Core",
        "",
        "Print the native kernel identity.",
    ),
    (
        "cli-protocol-types",
        "--protocol-types",
        "Core",
        "",
        "Print the native protocol TypeScript declarations.",
    ),
    (
        "cli-sdk-bridge",
        "--sdk-bridge",
        "Core",
        "",
        "Run the native JSON-lines SDK bridge over standard input and output.",
    ),
    (
        "cli-context-engine",
        "--context-engine",
        "Tools & Context",
        "<command>",
        "Run the native Context Engine command line interface.",
    ),
    (
        "cli-version",
        "--version",
        "Core",
        "alias: -V",
        "Print the native CLI version and interface identity.",
    ),
    (
        "cli-help",
        "--help",
        "Core",
        "alias: -h",
        "Print the native CLI startup usage.",
    ),
];

fn native(id: &str, command: &str, section: &str, overview: &str, summary: &str) -> Value {
    json!({"id":id,"command":command,"section":section,"summary":summary,"overview":overview,
        "detail":format!("{summary}{}", if overview.is_empty() { String::new() } else { format!(" Usage: {command} {overview}.") }),
        "available":true,"status":"native","surface":if command.starts_with('/') { "terminal" } else { "cli" }})
}

pub(super) fn catalog(configuration: &Value) -> Result<Value> {
    let legacy: Value = serde_json::from_str(include_str!("legacy_commands.json"))?;
    let mut items = Vec::new();
    let mut migrated = 0;
    for item in legacy["items"]
        .as_array()
        .ok_or("Command topic inventory is invalid.")?
    {
        let id = item["id"]
            .as_str()
            .ok_or("Command topic identifier is missing.")?;
        if let Some((id, command, section, overview, summary)) =
            NATIVE.iter().find(|row| row.0 == id)
        {
            items.push(native(id, command, section, overview, summary));
            migrated += 1;
        } else {
            let mut item = item.clone();
            item["summary"] = json!(format!(
                "Migration pending: {} has no native terminal handler.",
                item["command"].as_str().unwrap_or_default()
            ));
            item["detail"] = json!(
                "This frozen Python command topic remains in the migration inventory. The native command is unavailable; its old help text does not establish native support."
            );
            item["overview"] = json!("");
            item["available"] = json!(false);
            item["status"] = json!("migration_pending");
            item["surface"] = json!("terminal");
            items.push(item);
        }
    }
    for (id, command, section, overview, summary) in NATIVE {
        if !items.iter().any(|item| item["id"] == *id) {
            items.push(native(id, command, section, overview, summary));
        }
    }
    for provider in configuration["custom_providers"]["providers"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(id) = provider["id"].as_str().filter(|id| !id.is_empty()) {
            items.push(json!({"id":format!("provider:{id}"),"command":format!("/provider {id}"),"section":"Providers",
                "summary":format!("Migration pending: custom provider {} has no native /provider command.", provider["name"].as_str().unwrap_or(id)),
                "overview":"","detail":"The provider can be configured through the native SDK; its Python terminal command has not migrated.",
                "available":false,"status":"migration_pending","surface":"terminal"}));
        }
    }
    let count = legacy["items"].as_array().unwrap().len();
    Ok(
        json!({"available":true,"status":"partial","sections":legacy["sections"],"items":items,
        "mode":configuration["mode"],"legacy_topics":{"total":count,"native":migrated,"migration_pending":count-migrated}}),
    )
}

pub(super) fn append_writer_cards(catalog: &mut Value, cards: &Value) {
    for card in cards
        .as_array()
        .into_iter()
        .flatten()
        .filter(|card| card["valid"] == true)
    {
        if let Some(id) = card["id"].as_str() {
            catalog["items"].as_array_mut().unwrap().push(json!({"id":format!("wstyle:{id}"),"command":format!("/wstyle use {id}"),
                "section":"Writer","summary":format!("{} [{}]: {}", card["name"].as_str().unwrap_or(id), card["layer"].as_str().unwrap_or_default(), card["description"].as_str().unwrap_or_default()),
                "overview":"","detail":"Apply this validated native Writer Card.","available":true,"status":"native","surface":"terminal"}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_keeps_every_legacy_topic_and_marks_actual_native_support() {
        let catalog = catalog(&json!({"mode":"writer","custom_providers":{"providers":[{"id":"private","name":"Private"}]}})).unwrap();
        let items = catalog["items"].as_array().unwrap();
        assert_eq!(catalog["legacy_topics"]["total"], 55);
        assert_eq!(catalog["status"], "partial");
        let ids: HashSet<_> = items
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids.len(), items.len());
        let legacy: Value = serde_json::from_str(include_str!("legacy_commands.json")).unwrap();
        for topic in legacy["items"].as_array().unwrap() {
            assert!(ids.contains(topic["id"].as_str().unwrap()));
        }
        for command in [
            "/status",
            "/codex",
            "/provider",
            "/search",
            "/rollback",
            "/gdd",
            "/provider private",
        ] {
            let item = items
                .iter()
                .find(|item| item["command"] == command)
                .unwrap();
            assert_eq!(item["available"], false);
            assert_eq!(item["status"], "migration_pending");
        }
        for (_, command, _, _, _) in NATIVE {
            let item = items
                .iter()
                .find(|item| item["command"] == *command)
                .unwrap();
            assert_eq!(item["available"], true);
        }
    }

    #[test]
    fn statistics_is_discoverable_as_read_only_terminal_metadata() {
        let result = catalog(&json!({})).unwrap();
        let items = result["items"].as_array().unwrap();
        let rows = items
            .iter()
            .filter(|item| item["command"] == "/statistics")
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 1);
        let item = rows[0];
        assert_eq!(item["id"], "statistics");
        assert_eq!(item["available"], true);
        assert_eq!(item["status"], "native");
        assert_eq!(item["surface"], "terminal");
        assert_eq!(
            item["overview"],
            "[session] [models [page] | daily [page]] [from YYYY-MM-DD] [to YYYY-MM-DD]"
        );
        assert_eq!(
            result["legacy_topics"],
            json!({"total":55,"native":18,"migration_pending":37})
        );
    }

    #[test]
    fn writer_catalog_accepts_only_valid_cards() {
        let mut catalog = catalog(&json!({"mode":"writer"})).unwrap();
        append_writer_cards(
            &mut catalog,
            &json!([{"id":"valid","name":"中文😀","layer":"prose","valid":true},{"id":"invalid","valid":false}]),
        );
        let items = catalog["items"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|item| item["id"] == "wstyle:valid" && item["available"] == true)
        );
        assert!(!items.iter().any(|item| item["id"] == "wstyle:invalid"));
    }
}
