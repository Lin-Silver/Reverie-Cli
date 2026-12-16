//! Client identity is independent of credentials. References are recorded in this batch's report.
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Value, json};

pub(crate) const PRESETS: &[&str] = &["reverie", "opencode", "codex", "claude-code"];

pub(crate) fn parent_session(metadata: &serde_json::Map<String, Value>) -> Option<&str> {
    ["parent", "forked_from"].iter().find_map(|name| {
        metadata
            .get(*name)
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
    })
}

pub(crate) fn context(
    session: Option<&str>,
    project: &std::path::Path,
    parent: Option<&str>,
) -> Value {
    json!({"session_id":session,"parent_session_id":parent,
        "project_id":uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL,
            project.to_string_lossy().as_bytes()).to_string()})
}

pub(crate) fn preset(cfg: &Value) -> &str {
    cfg["client_preset"]
        .as_str()
        .filter(|name| PRESETS.contains(name))
        .unwrap_or("opencode")
}

fn protected(name: &str) -> bool {
    [
        "authorization",
        "x-api-key",
        "x-goog-api-key",
        "anthropic-version",
        "content-type",
        "host",
        "content-length",
        "transfer-encoding",
        "x-opencode-session-id",
        "x-opencode-session",
        "x-opencode-request",
        "x-opencode-project",
        "x-opencode-parent-session-id",
        "x-parent-session-id",
    ]
    .contains(&name.to_ascii_lowercase().as_str())
}

pub(crate) fn validate_custom(value: &Value) -> crate::Result<()> {
    let fields = value
        .as_object()
        .ok_or("Custom headers must be an object.")?;
    let mut names = std::collections::HashSet::new();
    for (name, value) in fields {
        HeaderName::from_bytes(name.as_bytes()).map_err(|_| "Invalid custom header name.")?;
        HeaderValue::from_str(value.as_str().ok_or("Custom header values must be text.")?)
            .map_err(|_| "Invalid custom header value.")?;
        if protected(name) {
            return Err(format!("Protocol header {name} is managed by the transport.").into());
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err("Custom header names conflict ignoring case.".into());
        }
    }
    Ok(())
}

pub(crate) fn connection_identity(cfg: &Value) -> String {
    let custom = cfg["custom_headers"]
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .map(|(key, value)| (key.to_ascii_lowercase(), value.clone()))
                .collect::<serde_json::Map<_, _>>()
        })
        .unwrap_or_default();
    json!({"preset":preset(cfg),"client_name":cfg["client_name"],"user_agent":cfg["user_agent"],
        "custom_headers":custom})
    .to_string()
}

pub(crate) fn headers(cfg: &Value, context: &Value) -> crate::Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    let mut put = |name: &str, value: &str| -> crate::Result<()> {
        headers.insert(
            HeaderName::from_bytes(name.as_bytes())?,
            HeaderValue::from_str(value).map_err(|_| "Invalid client metadata header value.")?,
        );
        Ok(())
    };
    let default_client = match preset(cfg) {
        "reverie" => "reverie-cli",
        "codex" => "codex_cli_rs",
        "claude-code" => "cli",
        _ => "cli",
    };
    let client = cfg["client_name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_client);
    let ua = match preset(cfg) {
        "reverie" => format!("Reverie-Cli/{}", env!("CARGO_PKG_VERSION")),
        // Published opencode-ai 1.19.6: session/llm/request.ts.
        "opencode" => "opencode/1.19.6".into(),
        // Codex default_client.rs includes originator/version and the runtime platform.
        "codex" => format!(
            "{client}/0.174.0 ({} unknown; {}) unknown",
            if cfg!(windows) {
                "Windows"
            } else {
                std::env::consts::OS
            },
            std::env::consts::ARCH
        ),
        // Published @anthropic-ai/claude-code 2.1.336.
        "claude-code" => "claude-cli/2.1.336 (external, cli)".into(),
        _ => unreachable!(),
    };
    put(
        "user-agent",
        cfg["user_agent"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&ua),
    )?;
    if matches!(preset(cfg), "opencode" | "reverie") {
        let generated = uuid::Uuid::new_v4().to_string();
        let session = context["session_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&generated);
        put("x-opencode-session-id", session)?;
        put("x-opencode-session", session)?;
        put("x-opencode-client", client)?;
        put("x-opencode-request", &uuid::Uuid::new_v4().to_string())?;
        if let Some(project) = context["project_id"].as_str().filter(|s| !s.is_empty()) {
            put("x-opencode-project", project)?;
        }
        if let Some(parent) = context["parent_session_id"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            put("x-opencode-parent-session-id", parent)?;
            put("x-parent-session-id", parent)?;
        }
    } else if preset(cfg) == "codex" {
        put("originator", client)?;
    } else {
        put("x-app", client)?;
    }
    if let Some(custom) = cfg.get("custom_headers").filter(|v| !v.is_null()) {
        validate_custom(custom)?;
        for (name, value) in custom.as_object().unwrap() {
            put(name, value.as_str().unwrap())?;
        }
    }
    Ok(headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_obey_explicit_overrides_case_folding_and_dynamic_metadata() {
        assert_eq!(
            headers(&json!({}), &json!({})).unwrap()["x-opencode-client"],
            "cli"
        );
        let cfg = json!({"client_preset":"opencode","client_name":"explicit","user_agent":"explicit-ua",
            "custom_headers":{"User-Agent":"custom-ua","X-OpenCode-Client":"custom-client"}});
        let context = json!({"session_id":"s","project_id":"p"});
        let first = headers(&cfg, &context).unwrap();
        let second = headers(&cfg, &context).unwrap();
        assert_eq!(first["user-agent"], "custom-ua");
        assert_eq!(first["x-opencode-client"], "custom-client");
        assert_eq!(first["x-opencode-session"], "s");
        assert_eq!(first["x-opencode-project"], "p");
        assert_ne!(first["x-opencode-request"], second["x-opencode-request"]);
        assert_eq!(first.get_all("user-agent").iter().count(), 1);
        for name in [
            "Authorization",
            "X-Api-Key",
            "X-Goog-Api-Key",
            "Anthropic-Version",
        ] {
            assert!(validate_custom(&json!({name:"forbidden"})).is_err());
        }
        assert!(validate_custom(&json!({"User-Agent":"one","user-agent":"two"})).is_err());
        for name in [
            "X-OpenCode-Session-Id",
            "X-OpenCode-Session",
            "X-OpenCode-Request",
            "X-OpenCode-Project",
            "X-OpenCode-Parent-Session-Id",
            "X-Parent-Session-Id",
        ] {
            assert!(
                validate_custom(&json!({name:"fixed"})).is_err(),
                "dynamic metadata header {name} must not be overridden"
            );
        }
    }
}
