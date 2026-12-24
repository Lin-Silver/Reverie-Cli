use super::*;

pub enum HookAction {
    Command {
        /// A shell template when args is None; it is never evaluated by this parser.
        command: String,
        /// Exec form, with one literal argument per element, when present.
        args: Option<Vec<String>>,
        environment: BTreeMap<String, String>,
    },
    Prompt {
        prompt: String,
        requested_model: Option<String>,
    },
}
pub struct HookPlan {
    pub owner: Arc<PluginLease>,
    pub identity: ComponentIdentity,
    pub event: String,
    pub matcher: String,
    pub entry_index: usize,
    pub action: HookAction,
    pub input: Value,
    pub timeout_ms: Option<u64>,
    pub configuration: Value,
    pub diagnostics: Vec<Diagnostic>,
}
impl HookPlan {
    /// Readiness is host plumbing only, never permission or approval to execute.
    pub fn requires_host(&self) -> bool {
        self.diagnostics.iter().any(|diagnostic| {
            diagnostic.code.starts_with("requires_host")
                || diagnostic.code.starts_with("unsupported")
        })
    }
}
#[derive(Default)]
pub struct HookBatch {
    pub plans: Vec<HookPlan>,
    pub diagnostics: Vec<Diagnostic>,
}

fn event_known(event: &str) -> bool {
    [
        "PreToolUse",
        "PostToolUse",
        "PostToolUseFailure",
        "PermissionRequest",
        "PermissionDenied",
        "UserPromptSubmit",
        "UserPromptExpansion",
        "Stop",
        "StopFailure",
        "SubagentStart",
        "SubagentStop",
        "SessionStart",
        "SessionEnd",
        "Notification",
        "PreCompact",
        "PostCompact",
        "Setup",
        "ConfigChange",
        "CwdChanged",
        "DirectoryAdded",
        "FileChanged",
        "InstructionsLoaded",
        "MessageDisplay",
        "PreModelSwitch",
        "PostModelSwitch",
        "PreSkillShellCommand",
        "PostToolBatch",
        "TaskCreated",
        "TaskCompleted",
        "TeammateIdle",
        "WorktreeCreate",
        "WorktreeRemove",
        "Elicitation",
        "ElicitationResult",
    ]
    .contains(&event)
}
// Parser support and a saved opt-in are not installed host triggers. These
// read-only projections must never expand templates or disclose private fields.
pub(in crate::plugins) fn hook_availability(component: &Component) -> Value {
    let known = component.configuration["event"]
        .as_str()
        .is_some_and(event_known);
    json!({
        "status": "unavailable",
        "reason": if known { "requires_host_event" } else { "unsupported_hook_event" },
        "message": if known {
            "This Hook has no installed host trigger. Enabling Hooks only saves the preference."
        } else {
            "This Hook event is not supported."
        }
    })
}

pub(in crate::plugins) fn hook_summary(components: &[Component]) -> Option<Value> {
    let mut events = BTreeSet::new();
    let (mut rules, mut entries, mut unknown_rules) = (0usize, 0usize, 0usize);
    for component in components.iter().filter(|item| item.kind == "hook") {
        rules += 1;
        entries += component.configuration["rule"]["hooks"]
            .as_array()
            .map_or(0, Vec::len);
        match component.configuration["event"].as_str() {
            Some(event) if event_known(event) => {
                events.insert(event);
            }
            _ => unknown_rules += 1,
        }
    }
    (rules > 0).then(|| {
        json!({
            "available": false,
            "reason": if events.is_empty() { "unsupported_hook_event" } else { "requires_host_event" },
            "events": events,
            "rules": rules,
            "entries": entries,
            "unknown_rules": unknown_rules
        })
    })
}

fn prompt_event(event: &str) -> bool {
    [
        "PermissionDenied",
        "PostToolBatch",
        "PostToolUse",
        "PostToolUseFailure",
        "PreToolUse",
        "Stop",
        "SubagentStop",
        "TaskCompleted",
        "TaskCreated",
        "TeammateIdle",
        "UserPromptExpansion",
        "UserPromptSubmit",
        "PermissionRequest",
    ]
    .contains(&event)
}
fn no_matcher(event: &str) -> bool {
    [
        "UserPromptSubmit",
        "PostToolBatch",
        "Stop",
        "TeammateIdle",
        "TaskCreated",
        "TaskCompleted",
        "WorktreeCreate",
        "WorktreeRemove",
        "MessageDisplay",
        "CwdChanged",
    ]
    .contains(&event)
}
fn matches(event: &str, matcher: &str, subject: &str) -> Result<bool> {
    if no_matcher(event) || matcher.is_empty() || matcher == "*" {
        return Ok(true);
    }
    if matcher.len() > 4096 || subject.len() > 65536 {
        return Err("Hook matcher/input exceeds its bounded parser limit.".into());
    }
    let narrow = ["FileChanged", "StopFailure"].contains(&event);
    if matcher.chars().all(|character| {
        character.is_ascii_alphanumeric()
            || character == '_'
            || character == '|'
            || (!narrow && "- ,".contains(character))
    }) {
        return Ok(matcher
            .split(if narrow { &['|'][..] } else { &['|', ','][..] })
            .any(|part| part.trim() == subject));
    }
    let regex = regex::RegexBuilder::new(matcher).size_limit(1024 * 1024).dfa_size_limit(2 * 1024 * 1024).build()
        .map_err(|_| "Unsupported Hook matcher regular expression; JavaScript-only constructs are not approximated.")?;
    Ok(regex.is_match(subject))
}
fn prompt(template: &str, input: &Value) -> String {
    let input = input.to_string();
    let mut result = String::new();
    let mut start = 0;
    while let Some(offset) = template[start..].find("$ARGUMENTS") {
        let offset = start + offset;
        let escaped = offset > 0
            && template.as_bytes()[offset - 1] == b'\\'
            && (offset < 2 || template.as_bytes()[offset - 2] != b'\\');
        if escaped {
            result.push_str(&template[start..offset - 1]);
            result.push_str("$ARGUMENTS");
        } else {
            result.push_str(&template[start..offset]);
            result.push_str(&input);
        }
        start = offset + 10;
    }
    result.push_str(&template[start..]);
    result
}
fn known_fields(value: &Value, names: &[&str], diagnostics: &mut Vec<Diagnostic>) {
    if let Some(object) = value.as_object() {
        for name in object.keys().filter(|name| !names.contains(&name.as_str())) {
            diagnostics.push(Diagnostic::new("unsupported_hook_field", format!("Hook field {name} is preserved and unavailable until its exact semantics are implemented.")));
        }
    }
}
fn timeout(value: Option<&Value>) -> Result<Option<u64>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let seconds = value
        .as_f64()
        .filter(|value| *value > 0.0 && *value <= u64::MAX as f64 / 1000.0)
        .ok_or("Hook timeout must be positive seconds representable as milliseconds.")?;
    Ok(Some((seconds * 1000.0).ceil() as u64))
}
fn action(entry: &Value, event: &str, owner: &PluginLease, input: &Value) -> Result<HookAction> {
    match entry["type"].as_str() {
        Some("command") => {
            let command = entry["command"].as_str().filter(|command| !command.trim().is_empty()).ok_or("Command Hook requires a nonempty command template.")?;
            let args = entry.get("args").map(|args| {
                args.as_array().ok_or("Exec Hook args must be a string array.")?.iter().map(|value| value.as_str().map(str::to_owned).ok_or_else(|| "Exec Hook args must contain strings.".into())).collect::<Result<Vec<_>>>()
            }).transpose()?;
            let mut environment = BTreeMap::new();
            if let Some(env) = entry.get("env") {
                for (name, value) in env.as_object().ok_or("Hook env must be a string map.")? {
                    if name.is_empty() || name.contains(['=', '\0']) { return Err("Hook environment names are invalid.".into()); }
                    environment.insert(name.clone(), value.as_str().ok_or("Hook environment values must be strings.")?.to_owned());
                }
            }
            environment.insert("CLAUDE_PLUGIN_ROOT".into(), owner.root.to_string_lossy().into_owned());
            Ok(HookAction::Command { command: command.into(), args, environment })
        }
        Some("prompt") if prompt_event(event) => {
            let text = entry["prompt"].as_str().filter(|text| !text.trim().is_empty()).ok_or("Prompt Hook requires a nonempty prompt.")?;
            let requested_model = entry.get("model").map(|model| model.as_str().map(str::to_owned).ok_or("Prompt Hook model must be a string.")).transpose()?;
            Ok(HookAction::Prompt { prompt: prompt(text, input), requested_model })
        }
        Some("prompt") => Err("Prompt Hooks are not supported on this documented event.".into()),
        Some("agent" | "http" | "mcp_tool") => Err("This recognized Hook action requires its separate host executor adapter; no fallback was chosen.".into()),
        _ => Err("Unsupported Hook action type.".into()),
    }
}

pub fn plan_hooks(
    owners: &[Arc<PluginLease>],
    event: &str,
    matcher_subject: &str,
    input: &Value,
    scope: &ComponentScope,
) -> Result<HookBatch> {
    check_scope(scope)?;
    if !input.is_object() || serde_json::to_vec(input)?.len() > 16 * 1024 * 1024 {
        return Err("Hook input must be a bounded host-owned object.".into());
    }
    let mut batch = HookBatch::default();
    for owner in leases(owners)?
        .into_iter()
        .filter(|owner| owner.hooks_enabled)
    {
        for component in owner
            .metadata()
            .components
            .iter()
            .filter(|component| component.kind == "hook")
        {
            let declared_event = component.configuration["event"]
                .as_str()
                .unwrap_or_default();
            if declared_event != event {
                continue;
            }
            if !event_known(event) {
                batch.diagnostics.push(Diagnostic::new(
                    "unsupported_hook_event",
                    format!(
                        "Plugin {} Hook {} has an unknown event: {event}.",
                        owner.id, component.name
                    ),
                ));
                continue;
            }
            let path = if component.path.is_empty() {
                &owner.metadata().manifest_path
            } else {
                &component.path
            };
            if !path.is_empty() {
                owner.text(path)?;
            }
            let rule = &component.configuration["rule"];
            let mut common = Vec::new();
            known_fields(&component.configuration, &["event", "rule"], &mut common);
            known_fields(rule, &["matcher", "hooks"], &mut common);
            let matcher = match rule.get("matcher") {
                None => "",
                Some(Value::String(matcher)) => matcher,
                _ => {
                    batch.diagnostics.push(Diagnostic::new(
                        "unsupported_hook_matcher",
                        "Hook matcher must be a string.",
                    ));
                    continue;
                }
            };
            match matches(event, matcher, matcher_subject) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(error) => {
                    batch.diagnostics.push(Diagnostic::new(
                        "unsupported_hook_matcher",
                        error.to_string(),
                    ));
                    continue;
                }
            }
            if no_matcher(event) && !matcher.is_empty() {
                common.push(Diagnostic::new("matcher_ignored", "This documented event has no matcher; its matcher field does not filter events."));
            }
            if !scope.hook_events.contains(event) {
                common.push(Diagnostic::new(
                    "requires_host_event",
                    format!("The host has no installed fixed owner point for {event}."),
                ));
            }
            let Some(entries) = rule["hooks"].as_array() else {
                batch.diagnostics.push(Diagnostic::new(
                    "unsupported_hook_entries",
                    "Hook rule must contain its hooks array.",
                ));
                continue;
            };
            if entries.len() > 1024 {
                return Err("Hook rule contains too many entries.".into());
            }
            for (entry_index, entry) in entries.iter().enumerate() {
                let mut diagnostics = common.clone();
                if !entry.is_object() {
                    batch.diagnostics.push(Diagnostic::new(
                        "unsupported_hook_entry",
                        "Hook entry must be an object.",
                    ));
                    continue;
                }
                let fields: &[&str] = if entry["type"] == "command" {
                    &[
                        "type",
                        "command",
                        "args",
                        "timeout",
                        "env",
                        "permissions",
                        "statusMessage",
                        "async",
                        "once",
                    ]
                } else {
                    &[
                        "type",
                        "prompt",
                        "model",
                        "timeout",
                        "permissions",
                        "statusMessage",
                        "once",
                    ]
                };
                known_fields(entry, fields, &mut diagnostics);
                for field in ["permissions", "async", "once"] {
                    if entry.get(field).is_some() {
                        diagnostics.push(Diagnostic::new("requires_host_hook_field", format!("Hook field {field} is preserved; the host must implement its approved lifecycle/permission semantics before execution.")));
                    }
                }
                let action = match action(entry, event, &owner, input) {
                    Ok(action) => action,
                    Err(error) => {
                        batch.diagnostics.push(Diagnostic::new(
                            "unsupported_hook_action",
                            format!(
                                "{} {} entry {entry_index}: {error}",
                                owner.id, component.name
                            ),
                        ));
                        continue;
                    }
                };
                if matches!(action, HookAction::Command { .. })
                    && !scope.available_tools.contains("command_exec")
                {
                    diagnostics.push(Diagnostic::new("requires_host_command_tool", "The current mode/tool ceiling does not expose command_exec; a Hook cannot add it."));
                }
                if matches!(action, HookAction::Prompt { .. }) {
                    diagnostics.push(Diagnostic::new("approval_required", "The unified host must authorize the model and apply normal review; plugin trust is not inference authorization."));
                }
                let timeout_ms = match timeout(entry.get("timeout")) {
                    Ok(timeout) => timeout,
                    Err(error) => {
                        batch.diagnostics.push(Diagnostic::new(
                            "unsupported_hook_timeout",
                            error.to_string(),
                        ));
                        continue;
                    }
                };
                batch.plans.push(HookPlan {
                    owner: owner.clone(),
                    identity: ComponentIdentity::new(
                        &owner,
                        component,
                        &serde_json::to_vec(&component.configuration)?,
                    ),
                    event: event.into(),
                    matcher: matcher.into(),
                    entry_index,
                    action,
                    input: input.clone(),
                    timeout_ms,
                    configuration: entry.clone(),
                    diagnostics,
                });
            }
        }
    }
    batch.plans.sort_by(|left, right| {
        (
            &left.identity.plugin_id,
            &left.identity.name,
            left.entry_index,
        )
            .cmp(&(
                &right.identity.plugin_id,
                &right.identity.name,
                right.entry_index,
            ))
    });
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_hook_summary_omits_empty_and_private_event_names() {
        assert!(hook_summary(&[]).is_none());
        let component = Component {
            kind: "hook".into(),
            name: "private-name".into(),
            path: "private-path".into(),
            description: "private-description".into(),
            configuration: json!({
                "event": "private-event",
                "rule": {"hooks": [{"type":"prompt","prompt":"private-template"}]}
            }),
        };
        let summary = hook_summary(std::slice::from_ref(&component)).unwrap();
        assert_eq!(
            summary,
            json!({
                "available": false, "reason": "unsupported_hook_event", "events": [],
                "rules": 1, "entries": 1, "unknown_rules": 1
            })
        );
        let status = &component.public()["policy"]["availability"];
        assert_eq!(status["reason"], "unsupported_hook_event");
        assert!(!status.to_string().contains("private-"));
    }

    #[test]
    fn matching_is_exact_or_bounded_regex_and_never_guesses_js_syntax() {
        assert!(matches("PreToolUse", "Edit|Write", "Write").unwrap());
        assert!(!matches("PreToolUse", "Edit|Write", "NotebookEdit").unwrap());
        assert!(matches("PreToolUse", "^mcp__.*__write", "mcp__source__write_file").unwrap());
        assert!(matches("Stop", "does-not-filter", "").unwrap());
        assert!(matches("PreToolUse", "(?=Write)Write", "Write").is_err());
    }
    #[test]
    fn prompt_input_substitution_is_literal_and_not_recursive() {
        let input = json!({"text":"$ARGUMENTS"});
        assert_eq!(
            prompt("Input=$ARGUMENTS escaped=\\$ARGUMENTS", &input),
            "Input={\"text\":\"$ARGUMENTS\"} escaped=$ARGUMENTS"
        );
        assert!(timeout(Some(&json!(-1))).is_err());
        assert_eq!(timeout(Some(&json!(0.025))).unwrap(), Some(25));
    }
}
