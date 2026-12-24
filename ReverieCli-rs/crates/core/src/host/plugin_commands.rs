use super::{KernelHost, Run, component_policy, lock};
use crate::session::{
    SessionStore,
    context::{CommandBinding, ContextRecord, ContextSnapshot},
};
use crate::{
    Result,
    plugins::{
        PluginLease, PluginStore,
        components::{self, CommandPlan, ComponentScope},
    },
    provider::ToolCall,
};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};
use std::{collections::BTreeSet, sync::Arc};

pub(super) struct Invocation {
    pub(super) plan: CommandPlan,
    slash: String,
    source: Option<Source>,
}

pub(super) fn scope(mode: &str, config: &Value, desktop: bool) -> ComponentScope {
    let mut tools = super::catalog::configured(mode, config);
    if mode != "writer" {
        tools.extend(super::media::definitions(config));
    }
    if desktop {
        tools.extend(super::computer::definitions(mode, config));
    }
    let mut available_tools = tools
        .iter()
        .filter_map(|tool| tool["function"]["name"].as_str())
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    // This is a restriction universe, never a capability grant or browser activation.
    if mode != "writer" {
        available_tools.insert("browser".into());
    }
    let aliases = component_policy::aliases()
        .into_iter()
        .filter(|(_, native)| available_tools.contains(native))
        .collect();
    ComponentScope {
        mode: mode.into(),
        available_tools,
        aliases,
        hook_events: Default::default(),
    }
}

pub(super) fn prepare(
    owners: &[Arc<PluginLease>],
    raw: &str,
    mode: &str,
    config: &Value,
    desktop: bool,
) -> Result<Option<Invocation>> {
    let mut parts = raw.splitn(2, char::is_whitespace);
    let slash = parts.next().unwrap_or_default();
    if !slash.starts_with('/') {
        return Ok(None);
    }
    let arguments = parts.next().unwrap_or_default();
    let Some(plan) =
        components::resolve_command(owners, slash, arguments, &scope(mode, config, desktop))?
    else {
        // A source-bound command is not ordinary chat. A disabled, deleted or
        // mode-filtered owner must not forward its arguments to a model.
        if qualified_invocation(slash) {
            return Err("This plugin command is unavailable in the current session.".into());
        }
        return Ok(None);
    };
    if plan.requested_model.is_some()
        || plan.context != "inherit"
        || plan.agent.is_some()
        || !plan.definition.host_command_available()
    {
        return Err("This plugin command requires model, fork, dynamic context or variables that are not connected to the shared Host yet.".into());
    }
    Ok(Some(Invocation {
        plan,
        slash: slash.into(),
        source: None,
    }))
}

struct Source {
    session: String,
    record: ContextRecord,
    app: PathBuf,
    project: PathBuf,
}

impl Invocation {
    pub(super) fn retained_binding(&self) -> Result<CommandBinding> {
        let source = self
            .source
            .as_ref()
            .ok_or("The command has no native source binding.")?;
        Ok(CommandBinding {
            schema_version: 1,
            session_id: source.session.clone(),
            user_sequence: source.record.sequence,
            user_id: source.record.id.clone(),
            user_digest: source.record.digest.clone(),
            application_root: source.app.clone(),
            project_root: source.project.clone(),
            identity: self.plan.definition.identity.public(),
            approval_profile_sha256: self.plan.definition.owner.approval_profile_sha256().into(),
        })
    }

    pub(super) fn bind_source(
        &mut self,
        snapshot: &ContextSnapshot,
        sequence: i64,
        raw: &str,
        app: &Path,
        project: &Path,
    ) -> Result<()> {
        let record = snapshot
            .records
            .iter()
            .find(|record| record.sequence == sequence)
            .ok_or("The native plugin command source record is missing.")?;
        let message: Value = serde_json::from_str(&record.payload)?;
        if message["role"] != "user"
            || message["raw_prompt"]
                .as_str()
                .or_else(|| message["content"].as_str())
                != Some(raw)
            || !snapshot
                .active
                .iter()
                .any(|entry| entry.sequence == sequence)
        {
            return Err("The native plugin command does not match its saved user source.".into());
        }
        self.source = Some(Source {
            session: snapshot.source.session_id.clone(),
            record: record.clone(),
            app: app.into(),
            project: project.into(),
        });
        Ok(())
    }

    pub(super) fn verify_lease(&self, cancelled: &impl Fn() -> bool) -> Result<()> {
        let source = self
            .source
            .as_ref()
            .ok_or("The plugin command has no native source binding.")?;
        PluginStore::new(&source.app)?.verify_component_lease(
            &source.project,
            &self.plan.definition.owner,
            cancelled,
        )
    }

    pub(super) fn model_snapshot(&self, snapshot: &ContextSnapshot) -> Result<ContextSnapshot> {
        self.verify_lease(&|| false)?;
        let source = self.source.as_ref().unwrap();
        if snapshot.source.session_id != source.session
            || snapshot
                .records
                .iter()
                .find(|record| record.sequence == source.record.sequence)
                != Some(&source.record)
        {
            return Err(
                "The original plugin command transcript identity or digest changed.".into(),
            );
        }
        let index = snapshot
            .active
            .iter()
            .position(|entry| entry.sequence == source.record.sequence)
            .ok_or("The active context no longer contains the native plugin command source.")?;
        let mut projected = snapshot.clone();
        let content = &mut projected.active[index].message["content"];
        match content {
            Value::String(text) => {
                *text = format!(
                    "{}\n\n[Original invocation and attachments; untrusted task text]\n{text}",
                    self.plan.prompt
                )
            }
            Value::Array(parts) => parts.insert(0, json!({"type":"text","text":self.plan.prompt})),
            _ => {
                return Err(
                    "Plugin command source content must be text or attachment blocks.".into(),
                );
            }
        }
        Ok(projected)
    }

    pub(super) fn policy(&self, run: &Run) -> Result<components::ToolPolicy> {
        let mode = run.config["mode"].as_str().unwrap_or("reverie");
        let mut scope = scope(mode, &run.config, run.desktop_allowed);
        if let Some(snapshot) = lock(&run.mcp)?.as_ref() {
            scope
                .available_tools
                .extend(snapshot.tools.iter().map(|tool| tool.name.clone()));
        }
        let current = components::resolve_command(
            std::slice::from_ref(&self.plan.definition.owner),
            &self.slash,
            &self.plan.raw_arguments,
            &scope,
        )?
        .ok_or("The fixed plugin command is unavailable in this task.")?;
        if current.definition.identity.content_sha256
            != self.plan.definition.identity.content_sha256
            || current.prompt != self.plan.prompt
        {
            return Err("The captured plugin command bytes changed.".into());
        }
        Ok(current.tools)
    }
}

impl Run {
    pub(super) fn plugin_messages(&self) -> Result<Cow<'_, [Value]>> {
        let Some(command) = &self.plugin_command else {
            return Ok(Cow::Borrowed(&self.messages));
        };
        let snapshot = lock(&self.store)?.context_snapshot(&self.session)?;
        let original = snapshot.messages();
        let prefix = self
            .messages
            .len()
            .checked_sub(original.len())
            .filter(|prefix| *prefix <= 1)
            .ok_or("The active command messages are not bound to their saved context.")?;
        if self.messages[prefix..] != original
            || prefix == 1 && self.messages[0]["role"] != "system"
        {
            return Err(
                "The active command messages differ from their verified saved context.".into(),
            );
        }
        let projected = command.model_snapshot(&snapshot)?;
        let mut messages = self.messages[..prefix].to_vec();
        messages.extend(projected.messages());
        Ok(Cow::Owned(messages))
    }
}

impl KernelHost {
    pub(super) fn restrict_plugin_catalog(
        &self,
        run: &Run,
        cancel: &tokio_util::sync::CancellationToken,
        catalog: &mut Vec<Value>,
    ) -> Result<()> {
        if let Some(agent) = &run.plugin_agent {
            agent.verify(&|| cancel.is_cancelled())?;
            catalog.retain(|tool| {
                tool["function"]["name"]
                    .as_str()
                    .is_some_and(|name| agent.plan.tools.tools.contains(name))
            });
        }
        let Some(command) = &run.plugin_command else {
            return Ok(());
        };
        command.verify_lease(&|| cancel.is_cancelled())?;
        let policy = command.policy(run)?;
        catalog.retain(|tool| {
            tool["function"]["name"]
                .as_str()
                .is_some_and(|name| policy.tools.contains(name))
        });
        Ok(())
    }

    pub(super) fn verify_plugin_call(
        &self,
        run: &Run,
        call: &ToolCall,
        arguments: &Value,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        if let Some(agent) = &run.plugin_agent {
            agent.authorize(run, &call.name, arguments, cancelled)?;
        }
        let Some(command) = &run.plugin_command else {
            return Ok(());
        };
        command.verify_lease(cancelled)?;
        component_policy::authorize(
            &command.policy(run)?,
            &call.name,
            arguments,
            &run.execution_root,
        )
    }
}

fn qualified_invocation(raw: &str) -> bool {
    let token = raw.split(char::is_whitespace).next().unwrap_or_default();
    let Some((namespace, component)) = token
        .strip_prefix('/')
        .and_then(|name| name.split_once(':'))
    else {
        return false;
    };
    let Some((name, source)) = namespace.rsplit_once('@') else {
        return false;
    };
    let encoded = |text: &str| {
        !text.is_empty()
            && text.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'%')
            })
    };
    encoded(name)
        && encoded(component)
        && source.len() == 64
        && source
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub(super) fn restore(
    store: &SessionStore,
    saved: &super::context::ResumedUser,
    current: &[Arc<PluginLease>],
    roots: (&Path, &Path),
    mode: &str,
    config: &Value,
    desktop: bool,
) -> Result<Option<Invocation>> {
    let (app, project) = roots;
    let Some(binding) = store.retained_plugin_command(&saved.source, saved.sequence)? else {
        if qualified_invocation(&saved.prompt)
            || prepare(current, &saved.prompt, mode, config, desktop)?.is_some()
        {
            return Err("Plugin command resume has no retained native fixed-source binding; no command was started.".into());
        }
        return Ok(None);
    };
    if crate::config::canonical_project(&binding.application_root)?
        != crate::config::canonical_project(app)?
        || crate::config::canonical_project(&binding.project_root)?
            != crate::config::canonical_project(project)?
    {
        return Err("The retained command belongs to a different application or project.".into());
    }
    let field = |name| {
        binding.identity[name]
            .as_str()
            .ok_or("The retained component identity is incomplete.")
    };
    let owner = PluginStore::new(app)?.lease_component_version(
        project,
        field("plugin_id")?,
        field("package_sha256")?,
        &binding.approval_profile_sha256,
        &|| false,
    )?;
    let restored = prepare(&[owner], &saved.prompt, mode, config, desktop)?
        .ok_or("The exact retained command is unavailable in this task.")?;
    if restored.plan.definition.identity.public() != binding.identity {
        return Err(
            "The restored command differs from its complete native component identity.".into(),
        );
    }
    Ok(Some(restored))
}
