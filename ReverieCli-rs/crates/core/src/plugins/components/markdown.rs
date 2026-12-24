use super::*;

pub struct CommandPlan {
    pub definition: MarkdownDefinition,
    pub raw_arguments: String,
    pub prompt: String,
    pub tools: ToolPolicy,
    pub requested_model: Option<String>,
    pub context: String,
    pub agent: Option<String>,
}
pub struct AgentPlan {
    pub definition: MarkdownDefinition,
    pub system_prompt: String,
    pub tools: ToolPolicy,
    pub requested_model: Option<String>,
}
fn load(owner: &Arc<PluginLease>, component: &Component) -> Result<MarkdownDefinition> {
    let text = owner.text(&component.path)?;
    let (configuration, body) = crate::skills::frontmatter(&text)?;
    if configuration != component.configuration || body.trim().is_empty() {
        return Err("Plugin Markdown metadata/body differs from its frozen component.".into());
    }
    let mut diagnostics = Vec::new();
    let agent = component.kind == "agent";
    let common = [
        "name",
        "description",
        "model",
        "allowed-tools",
        "allowed_tools",
        "disallowed-tools",
        "disallowed_tools",
        "include_modes",
        "exclude_modes",
        "includeModes",
        "excludeModes",
    ];
    let fields: &[&str] = if agent {
        &[
            "tools",
            "disallowedTools",
            "color",
            "maxTurns",
            "skills",
            "memory",
            "permissionMode",
            "mcpServers",
            "hooks",
            "isolation",
            "background",
            "effort",
        ]
    } else {
        &[
            "argument-hint",
            "arguments",
            "context",
            "agent",
            "disable-model-invocation",
            "user-invocable",
        ]
    };
    for (name, value) in configuration.as_object().unwrap() {
        if !common.contains(&name.as_str()) && !fields.contains(&name.as_str()) {
            diagnostics.push(Diagnostic::new(
                "unsupported_frontmatter",
                format!("Unsupported {} frontmatter field: {name}.", component.kind),
            ));
        }
        if [
            "name",
            "description",
            "model",
            "argument-hint",
            "context",
            "agent",
            "color",
            "effort",
        ]
        .contains(&name.as_str())
            && !value.is_string()
        {
            diagnostics.push(Diagnostic::new(
                "unsupported_frontmatter_type",
                format!("Component field {name} must be a string."),
            ));
        }
        if ["disable-model-invocation", "user-invocable", "background"].contains(&name.as_str())
            && !value.is_boolean()
        {
            diagnostics.push(Diagnostic::new(
                "unsupported_frontmatter_type",
                format!("Component field {name} must be a boolean."),
            ));
        }
    }
    if !agent {
        if let Err(error) = substitution::names(&configuration["arguments"]) {
            diagnostics.push(Diagnostic::new("unsupported_arguments", error.to_string()));
        }
        if model(&configuration).is_some() {
            diagnostics.push(Diagnostic::new(
                "requires_host_model",
                "The current command runner cannot override the conversation model.",
            ));
        }
        if configuration["user-invocable"] == false {
            diagnostics.push(Diagnostic::new(
                "not_user_invocable",
                "This component disables user slash invocation.",
            ));
        }
        if let Some(context) = configuration["context"].as_str() {
            if context == "fork" {
                diagnostics.push(Diagnostic::new(
                    "requires_host_fork",
                    "Fork commands require the existing bounded child runner.",
                ));
            } else {
                diagnostics.push(Diagnostic::new(
                    "unsupported_context",
                    "Only the documented fork context is accepted when context is present.",
                ));
            }
        }
        if configuration.get("agent").is_some() && configuration["context"] != "fork" {
            diagnostics.push(Diagnostic::new(
                "unsupported_agent_context",
                "Command agent selection requires context: fork.",
            ));
        }
    } else {
        for field in [
            "permissionMode",
            "mcpServers",
            "hooks",
            "memory",
            "skills",
            "isolation",
            "maxTurns",
            "background",
            "effort",
        ] {
            if configuration.get(field).is_some() {
                diagnostics.push(Diagnostic::new("requires_host_agent_field", format!("Agent field {field} is preserved and requires the existing approved runner interface; it is never applied by parsing.")));
            }
        }
    }
    if body.contains("!`")
        || body
            .lines()
            .any(|line| line.trim_start().starts_with("```!"))
    {
        diagnostics.push(Diagnostic::new("requires_host_dynamic_context", "Embedded dynamic command syntax was preserved; no command ran. The unified executor must approve/resolve it before prompt submission."));
    }
    if body.contains("${user_config.")
        || body.contains("${CLAUDE_PLUGIN_DATA}")
        || body.contains("${CLAUDE_PROJECT_DIR}")
        || body.contains("${CLAUDE_SKILL_DIR}")
    {
        diagnostics.push(Diagnostic::new("requires_host_variables", "Project/data/config variables need the host's approved scope; ambient values were not expanded."));
    }
    let syntax_scope = ComponentScope {
        mode: "reverie".into(),
        ..ComponentScope::default()
    };
    if let Err(error) = policy::compile(&configuration, agent, &syntax_scope) {
        diagnostics.push(Diagnostic::new(
            "unsupported_tool_selector",
            error.to_string(),
        ));
    }
    Ok(MarkdownDefinition {
        owner: owner.clone(),
        identity: ComponentIdentity::new(owner, component, text.as_bytes()),
        qualified_name: qualified(owner, component),
        description: component.description.clone(),
        body: body.into(),
        configuration,
        diagnostics,
    })
}
fn definitions(
    owners: &[Arc<PluginLease>],
    kind: &str,
    mode: &str,
) -> Result<Vec<MarkdownDefinition>> {
    crate::modes::normalize(mode)?;
    let mut result = Vec::new();
    for owner in leases(owners)? {
        for component in owner
            .metadata()
            .components
            .iter()
            .filter(|component| component.kind == kind)
        {
            match mode_allowed(&component.configuration, mode) {
                Ok(true) => result.push(load(&owner, component)?),
                Ok(false) => {}
                Err(error) => {
                    let mut definition = load(&owner, component)?;
                    definition.diagnostics.push(Diagnostic::new(
                        "unsupported_mode_filter",
                        error.to_string(),
                    ));
                    result.push(definition);
                }
            }
        }
    }
    result.sort_by(|left, right| left.qualified_name.cmp(&right.qualified_name));
    if result
        .windows(2)
        .any(|pair| pair[0].qualified_name == pair[1].qualified_name)
    {
        return Err("Plugin Markdown components have conflicting qualified identities.".into());
    }
    Ok(result)
}
pub fn command_definitions(
    leases: &[Arc<PluginLease>],
    mode: &str,
) -> Result<Vec<MarkdownDefinition>> {
    definitions(leases, "command", mode)
}
pub fn agent_definitions(
    leases: &[Arc<PluginLease>],
    mode: &str,
) -> Result<Vec<MarkdownDefinition>> {
    definitions(leases, "agent", mode)
}

impl MarkdownDefinition {
    // Valid Markdown can still require a host adapter we do not implement yet.
    // Keep the parsed plan for inspection, but do not advertise it as runnable.
    pub(crate) fn host_command_available(&self) -> bool {
        self.identity.kind == "command"
            && self.supported()
            && !self
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code.starts_with("requires_host_"))
    }
}

pub fn augment_commands(catalog: &mut Value, leases: &[Arc<PluginLease>]) -> Result<()> {
    let mode = catalog["mode"]
        .as_str()
        .ok_or("Command catalogue must carry its active mode.")?;
    let definitions = command_definitions(leases, mode)?;
    let sections = catalog
        .get("sections")
        .map(|sections| {
            sections
                .as_array()
                .filter(|sections| sections.iter().all(Value::is_string))
                .cloned()
                .ok_or("Command catalogue sections must be a string array.")
        })
        .transpose()?;
    let has_plugins = !definitions.is_empty();
    let original = catalog["items"]
        .as_array()
        .ok_or("Command catalogue must contain its items array.")?;
    let mut items = original
        .iter()
        .filter(|item| item["component_catalog"] != "reverie.plugin-markdown.v1")
        .cloned()
        .collect::<Vec<_>>();
    for definition in definitions {
        let command = format!("/{}", definition.qualified_name);
        let collision = items.iter().any(|item| item["command"] == command);
        let mut diagnostics = definition.diagnostics.clone();
        if collision {
            diagnostics.push(Diagnostic::new("core_command_collision", "An existing catalogue row owns this exact command; it was preserved and the plugin component is unavailable."));
        }
        let available = definition.host_command_available() && !collision;
        items.push(json!({"id":format!("plugin:{}:command:{}",definition.identity.plugin_id,encoded(&definition.identity.name)),
            "command":command,"section":"Plugins","summary":definition.description,
            "overview":definition.configuration["argument-hint"].as_str().unwrap_or_default(),
            "detail":"Plugin Markdown is untrusted task text. Invocation requires the normal host runner, tool ceilings and approval policy.",
            "available":available,"status":if available {"plugin_markdown"} else {"unsupported"},"surface":"terminal",
            "source":"plugin-markdown","component_catalog":"reverie.plugin-markdown.v1",
            "identity":definition.identity.public(),"diagnostics":diagnostics.iter().map(Diagnostic::public).collect::<Vec<_>>()}));
    }
    catalog["items"] = json!(items);
    if has_plugins {
        let mut sections = sections.unwrap_or_default();
        if !sections.iter().any(|section| section == "Plugins") {
            sections.push(json!("Plugins"));
        }
        catalog["sections"] = json!(sections);
    }
    Ok(())
}
fn supported(definition: &MarkdownDefinition) -> Result<()> {
    if !definition.supported() {
        return Err(format!(
            "Unsupported plugin {}: {}",
            definition.identity.kind,
            definition
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into());
    }
    Ok(())
}
fn model(configuration: &Value) -> Option<String> {
    configuration["model"]
        .as_str()
        .filter(|model| *model != "inherit" && !model.is_empty())
        .map(str::to_owned)
}
fn prompt(body: &str, owner: &PluginLease) -> String {
    body.replace("${CLAUDE_PLUGIN_ROOT}", &owner.root.to_string_lossy())
}
pub fn resolve_command(
    leases: &[Arc<PluginLease>],
    slash: &str,
    arguments: &str,
    scope: &ComponentScope,
) -> Result<Option<CommandPlan>> {
    check_scope(scope)?;
    let Some(name) = slash
        .strip_prefix('/')
        .filter(|name| !name.chars().any(char::is_whitespace))
    else {
        return Ok(None);
    };
    let Some(definition) = command_definitions(leases, &scope.mode)?
        .into_iter()
        .find(|definition| definition.qualified_name == name)
    else {
        return Ok(None);
    };
    supported(&definition)?;
    let tools = policy::compile(&definition.configuration, false, scope)?;
    let prompt = prompt(
        &substitution::named_arguments(
            &definition.body,
            arguments,
            &substitution::names(&definition.configuration["arguments"])?,
        )?,
        &definition.owner,
    );
    let requested_model = model(&definition.configuration);
    let context = definition.configuration["context"]
        .as_str()
        .unwrap_or("inherit")
        .into();
    let agent = definition.configuration["agent"]
        .as_str()
        .map(str::to_owned);
    Ok(Some(CommandPlan {
        definition,
        raw_arguments: arguments.into(),
        prompt,
        tools,
        requested_model,
        context,
        agent,
    }))
}
pub fn resolve_agent(
    leases: &[Arc<PluginLease>],
    id: &str,
    scope: &ComponentScope,
) -> Result<Option<AgentPlan>> {
    check_scope(scope)?;
    let Some(definition) = agent_definitions(leases, &scope.mode)?
        .into_iter()
        .find(|definition| definition.qualified_name == id)
    else {
        return Ok(None);
    };
    supported(&definition)?;
    let tools = policy::compile(&definition.configuration, true, scope)?;
    let system_prompt = prompt(&definition.body, &definition.owner);
    let requested_model = model(&definition.configuration);
    Ok(Some(AgentPlan {
        definition,
        system_prompt,
        tools,
        requested_model,
    }))
}
