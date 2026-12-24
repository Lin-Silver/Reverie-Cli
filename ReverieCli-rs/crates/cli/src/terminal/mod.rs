mod connectors;
mod context;
mod cursor_backend;
mod input;
mod input_events;
mod lsp;
mod markets;
mod media;
mod memory;
mod models;
mod plugins;
mod question;
mod recovery;
mod screen;
mod skills;
mod statistics;
mod transcript;
mod writer;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use input::{Input, display_text};
use input_events::InputEvents;
use reverie_core::{
    Kernel, Result,
    host::{EventSink, KernelHost},
};
use reverie_protocol::{Reply, Request, VERSION};
use screen::Screen;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc;

const TERMINAL_HELP: &str = concat!(
    "/model [id] · /model add <id> <base_url> [api_key_env] [--provider <transport>]\n",
    "/model delete <number> · /model remove <number>\n",
    "/model headers <number> · /opencode headers · /codex headers (masked replacement or explicit clear)\n",
    "Transports: openai-chat (default), openai-responses, anthropic, gemini\n",
    "/modelscope [status | key | activate | model [id [reasoning]] | thinking [choice] | key-env <name> | endpoint [URL] | refresh]\n",
    "/nvidia [status | key | activate | model [id [reasoning]] | thinking [choice] | key-env <name> | url [URL] | endpoint [override] | refresh]\n",
    "/opencode [status | key | activate | model [id] | key-env <name> | url [URL] | refresh] · /opencode preset reverie|opencode|codex|claude-code\n",
    "/compaction mode on|off · /compaction threshold <N>\n",
    "/session new [name] · /sessions · /settings · /statistics [session] [models|daily [page]] [from YYYY-MM-DD] [to YYYY-MM-DD] (current project or active conversation; UTC inclusive)\n",
    "/tti help · /ttv help (independent image/video defaults)\n",
    "/fork [message-count] · /rewind <message-count> · /export [json|markdown] [path]\n",
    "/checkpoints · /rollback <checkpoint-id> (native disk recovery, explicit confirmation)\n",
    "/mode [reverie | atlas | writer] · /wstyle help\n",
    "/permission strict|normal|auto|full_access · /permission fallback wait|deny · /context index · /context usage · /compact [focus] · /resume\n",
    "/skills help · /markets help · /plugins help · /mcp help · /stop · /quit\n",
    "Enter sends; Shift+Enter, Alt+Enter or Ctrl+J inserts a newline. Paste is intended to fill the editor only; sending should require explicit submission. Physical keyboard, IME and Windows ConPTY behavior still need native verification.\n",
    "Arrow keys edit; Up/Down recalls prompts on one line. Native terminal scrollback and copy remain available.\n",
    "Outside input dialogs, Ctrl+C stops active work. When idle, Ctrl+C exits without saving an unsent draft.\n",
    "In model and conversation pickers, press Esc to cancel.",
);

// Connector account integration is deferred until after 3.0; ordinary MCP remains available.
const CONNECTORS_IN_RELEASE: bool = false;

const APPROVAL_OPTIONS: [(&str, &str); 6] = [
    ("once", "Allow once"),
    ("session", "Allow for this conversation"),
    ("project", "Allow for this project"),
    ("global", "Allow globally"),
    ("deny", "Deny"),
    ("message", "Reply with your own instructions"),
];

fn approval_options(event: &Value) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    APPROVAL_OPTIONS.into_iter().filter(move |(scope, _)| {
        if !matches!(*scope, "session" | "project" | "global") {
            return true;
        }
        match event.get("scopes") {
            None => true, // Preserve old approval events that omitted scopes.
            Some(scopes) => scopes.as_array().is_some_and(|scopes| {
                scopes
                    .iter()
                    .any(|allowed| allowed.as_str() == Some(*scope))
            }),
        }
    })
}

#[cfg(test)]
mod approval_options_tests {
    use super::*;

    #[test]
    fn once_only_scope_does_not_offer_persistent_approval() {
        let event = json!({"scopes":["once"]});
        assert_eq!(
            approval_options(&event)
                .map(|(scope, _)| scope)
                .collect::<Vec<_>>(),
            ["once", "deny", "message"]
        );
    }

    #[test]
    fn selected_rows_match_permission_scopes_and_legacy_order() {
        for (event, expected) in [
            (
                json!({"scopes":["once","project"]}),
                vec!["once", "project", "deny", "message"],
            ),
            (
                json!({}),
                vec!["once", "session", "project", "global", "deny", "message"],
            ),
            (json!({"scopes":"invalid"}), vec!["once", "deny", "message"]),
        ] {
            assert_eq!(
                approval_options(&event)
                    .map(|(scope, _)| scope)
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}

enum PanelKind {
    Question,
    Approval,
    Models,
    ModelRemoval,
    RequestHeaders,
    RequestHeadersConfirmation,
    MediaKey,
    MediaConfirmation,
    MemoryCorrectionInput,
    MemoryConfirmation,
    ProviderKey {
        source: &'static str,
        activate: bool,
    },
    ProviderUrl {
        source: &'static str,
        field: &'static str,
    },
    Sessions,
    TranscriptRewind,
    RecoveryConfirmation,
    ContextRemoval,
    LspConfirmation,
    PluginConfirmation,
    ConnectorChoice,
    ConnectorInput,
    ConnectorSecret,
    ConnectorConfirmation,
}
impl PanelKind {
    fn is_secret(&self) -> bool {
        matches!(
            self,
            Self::ConnectorSecret
                | Self::ProviderKey { .. }
                | Self::RequestHeaders
                | Self::MediaKey
        )
    }
    fn is_provider_input(&self) -> bool {
        matches!(
            self,
            Self::ProviderKey { .. }
                | Self::ProviderUrl { .. }
                | Self::RequestHeaders
                | Self::MediaKey
        )
    }
    fn is_connector(&self) -> bool {
        matches!(
            self,
            Self::ConnectorChoice
                | Self::ConnectorInput
                | Self::ConnectorSecret
                | Self::ConnectorConfirmation
        )
    }
    fn is_memory(&self) -> bool {
        matches!(self, Self::MemoryCorrectionInput | Self::MemoryConfirmation)
    }
    fn accepts_input(&self) -> bool {
        self.is_provider_input()
            || matches!(
                self,
                Self::Question
                    | Self::Approval
                    | Self::ConnectorInput
                    | Self::ConnectorSecret
                    | Self::MemoryCorrectionInput
            )
    }
}
pub(super) struct Panel {
    title: String,
    options: Vec<String>,
    selected: usize,
    multiple: bool,
    checked: HashSet<usize>,
    kind: PanelKind,
    source: Value,
    draft: Input,
}
struct Tui {
    input_events: InputEvents,
    host: Arc<KernelHost>,
    screen: Screen,
    events: mpsc::UnboundedReceiver<Value>,
    sink: EventSink,
    session: String,
    state: Value,
    input: Input,
    panel: Option<Panel>,
    active: Option<tokio::task::JoinHandle<Reply>>,
    active_owner: Option<context::RunOwner>,
    background: Option<tokio::task::JoinHandle<Reply>>,
    background_id: String,
    background_control: Option<Value>,
    plugin_startup: Option<tokio::task::JoinHandle<()>>,
    plugin_startup_id: String,
    compaction_owner: Option<context::RunOwner>,
    context_usage: Value,
    memory_ui: memory::MemoryUiState,
    connectors: connectors::ConnectorUiState,
    queue: VecDeque<String>,
    pending: String,
    status: String,
    history: Vec<String>,
    history_cursor: usize,
    history_draft: Input,
    quitting: bool,
    no_index: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum SessionCatalogText {
    Choices(Vec<String>),
    Notice(&'static str),
}

fn session_catalog_text<'a>(
    entries: Option<impl Iterator<Item = (Option<&'a str>, Option<&'a str>)>>,
    current_session: &str,
) -> SessionCatalogText {
    let Some(entries) = entries else {
        return SessionCatalogText::Notice(
            "Conversation list unavailable: the response did not contain a list.",
        );
    };
    let labels: Vec<_> = entries
        .map(|(name, id)| {
            let title = name
                .filter(|title| !title.trim().is_empty())
                .unwrap_or("Untitled chat");
            // Give inactive rows a distinct leading token, so a title that
            // starts with '*' cannot be mistaken for the current indicator.
            let marker = if current_session.is_empty() {
                ""
            } else if id == Some(current_session) {
                "* "
            } else {
                "- "
            };
            format!("{marker}{title} · {}", id.unwrap_or_default())
        })
        .collect();
    if labels.is_empty() {
        SessionCatalogText::Notice("No conversations were returned.")
    } else {
        SessionCatalogText::Choices(labels)
    }
}

fn settings_receipt_text<E>(
    has_items: bool,
    render: impl FnOnce() -> std::result::Result<String, E>,
) -> std::result::Result<String, E> {
    if !has_items {
        return Ok(
            "Settings unavailable: the response did not contain a settings item list.".into(),
        );
    }
    render()
}

// The read-only native `listSettings` receipt carries one object with an
// `items` array. Keep the full original JSON on that path, not a summary.
fn format_settings_receipt(reply: &Value) -> Result<String> {
    let settings = &reply["settings"];
    settings_receipt_text(settings.get("items").is_some_and(Value::is_array), || {
        serde_json::to_string_pretty(settings).map_err(Into::into)
    })
}

fn history_view_header(name: &str, before: Option<i64>) -> String {
    let mut header = format!("Conversation: {name}");
    // A positive pagination cursor is authoritative; do not infer older
    // entries from the number or roles of messages shown in this view.
    if before.is_some_and(|cursor| cursor > 0) {
        header.push_str("\nEarlier conversation entries are not loaded in this history view.");
    }
    header
}

fn should_navigate_history(
    text: &str,
    cursor: usize,
    history: &[String],
    history_cursor: usize,
    down: bool,
) -> bool {
    if !text.contains('\n') {
        return !history.is_empty();
    }
    // Down at the end of an untouched recalled prompt cannot move the
    // caret further, but can advance history and restore the saved draft.
    down && cursor == text.len()
        && history
            .get(history_cursor)
            .is_some_and(|entry| entry == text)
}

// Historical conversation content is plain prose, not terminal output.
// Normalize line endings only for its displayed copy; history storage
// and the editable recalled value retain the original content.
fn history_display_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

// A stored history message may be a string or a sequence of content blocks.
// Render only explicit public text; never stringify attachment or internal fields.
fn history_message_text(content: &Value) -> String {
    const NOT_SHOWN: &str = "[Content not shown in terminal history]";
    let blocks = match content {
        Value::String(text) => return history_display_text(text),
        Value::Array(parts) if !parts.is_empty() => parts.as_slice(),
        Value::Object(_) => std::slice::from_ref(content),
        _ => return NOT_SHOWN.into(),
    };
    let mut rendered = String::new();
    for (index, part) in blocks.iter().enumerate() {
        if index != 0 {
            rendered.push('\n');
        }
        match (
            part.get("type").and_then(Value::as_str),
            part.get("text").and_then(Value::as_str),
        ) {
            (Some("text" | "input_text" | "output_text"), Some(text)) => {
                rendered.push_str(&history_display_text(text));
            }
            _ => rendered.push_str(NOT_SHOWN),
        }
    }
    rendered
}

impl Tui {
    async fn request(&self, action: &str, payload: Value) -> Result<Value> {
        let reply = self
            .host
            .dispatch(
                Request {
                    id: json!("terminal-control"),
                    action: action.into(),
                    payload,
                },
                self.sink.clone(),
            )
            .await;
        if reply.kind == "error" {
            return Err(reply.fields["error"]
                .as_str()
                .unwrap_or("Request failed.")
                .into());
        }
        Ok(json!(reply.fields))
    }
    async fn refresh(&mut self) -> Result<()> {
        self.state = self.request("getState", json!({})).await?["state"].clone();
        if self.active_owner.is_none() && self.compaction_owner.is_none() {
            self.context_usage = self
                .request("getContextUsage", json!({"sessionId":self.session}))
                .await
                .map(|reply| reply["usage"].clone())
                .unwrap_or(Value::Null);
        }
        self.status = format!(
            "Reverie {VERSION} · {} · {}",
            self.state["workspace"]["active_model"]["display_name"]
                .as_str()
                .unwrap_or("Choose a model with /model"),
            self.state["sessions"]["items"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|item| item["id"] == self.session)
                .and_then(|item| item["name"].as_str())
                .unwrap_or("Conversation")
        );
        Ok(())
    }
    async fn show_history(&mut self) -> Result<()> {
        let session = self
            .request("getSession", json!({"sessionId":self.session}))
            .await?["session"]
            .clone();
        self.screen.print(&history_view_header(
            session["name"].as_str().unwrap_or_default(),
            session["before"].as_i64(),
        ))?;
        self.history.clear();
        for message in session["messages"].as_array().into_iter().flatten() {
            if matches!(message["role"].as_str(), Some("user" | "assistant")) {
                self.screen.print(&format!(
                    "{}\n{}",
                    message["role"].as_str().unwrap(),
                    history_message_text(&message["content"])
                ))?;
            }
            if message["role"] == "user"
                && let Some(text) = message["content"].as_str()
            {
                self.history.push(text.into());
            }
        }
        self.history_cursor = self.history.len();
        Ok(())
    }
    fn panel(
        &mut self,
        kind: PanelKind,
        title: String,
        options: Vec<String>,
        source: Value,
        multiple: bool,
    ) {
        let draft = std::mem::take(&mut self.input);
        let selected = if matches!(kind, PanelKind::Question) && source["option_ids"].is_array() {
            options.len() - 1
        } else {
            0
        };
        self.panel = Some(Panel {
            title,
            options,
            selected,
            multiple,
            checked: HashSet::new(),
            kind,
            source,
            draft,
        });
    }
    async fn submit_panel(&mut self, cancelled: bool) -> Result<()> {
        let Some(panel) = &self.panel else {
            return Ok(());
        };
        if panel.kind.is_connector() {
            return self.submit_connector_panel(cancelled).await;
        }
        if panel.kind.is_memory() {
            return self.submit_memory_panel(cancelled);
        }
        if matches!(panel.kind, PanelKind::RecoveryConfirmation) {
            return self.submit_recovery_panel(cancelled).await;
        }
        if matches!(
            panel.kind,
            PanelKind::MediaKey | PanelKind::MediaConfirmation
        ) {
            return self.submit_media_panel(cancelled).await;
        }
        if panel.kind.is_provider_input() {
            return self.submit_provider_input(cancelled).await;
        }
        let index = panel.selected;
        match panel.kind {
            PanelKind::RequestHeadersConfirmation => {
                let panel = self.panel.take().unwrap();
                self.input = panel.draft;
                if !cancelled && index == 1 {
                    let action = panel.source["action"]
                        .as_str()
                        .ok_or("Missing header action.")?;
                    self.request(action, panel.source["payload"].clone())
                        .await?;
                    self.screen.print("Custom request headers saved.")?;
                }
                return self.refresh().await;
            }
            PanelKind::TranscriptRewind => {
                let panel = self.panel.take().unwrap();
                self.input = panel.draft;
                if !cancelled && index == 1 {
                    self.finish_rewind(panel.source).await?;
                }
                return Ok(());
            }
            PanelKind::ModelRemoval => {
                let panel = self.panel.take().unwrap();
                self.input = panel.draft;
                if !cancelled && index == 1 {
                    self.request("deleteStandardModel", panel.source).await?;
                    self.screen.print("Standard model profile deleted.")?;
                }
                return self.refresh().await;
            }
            PanelKind::PluginConfirmation => {
                if !cancelled && index == 1 {
                    let action = panel.source["action"]
                        .as_str()
                        .ok_or("Missing inspected plugin action.")?
                        .to_owned();
                    let payload = panel.source["payload"].clone();
                    self.start_plugin_operation(&action, payload)?;
                }
            }
            PanelKind::ContextRemoval => {
                if !cancelled && index == 1 {
                    let payload = panel.source.clone();
                    self.start_context_operation("removeSemanticResources", payload)?;
                }
            }
            PanelKind::LspConfirmation => {
                if !cancelled && index == 1 {
                    let reply = self.request("setLspTrust", panel.source.clone()).await?;
                    self.screen
                        .print(&display_text(&serde_json::to_string_pretty(&reply)?))?;
                }
            }
            PanelKind::Approval => {
                let decision = if cancelled {
                    "deny"
                } else {
                    approval_options(&panel.source)
                        .nth(index)
                        .map(|(scope, _)| scope)
                        .ok_or("The selected approval option is no longer available.")?
                };
                self.request("resolveApproval", json!({"approvalId":panel.source["approval_id"],"runId":panel.source["run_id"],"sessionId":panel.source["session_id"],"decision":decision,"message":self.input.text})).await?;
            }
            PanelKind::Question => {
                let payload = question::response(panel, &self.input.text, cancelled)?;
                self.request("resolveUserInput", payload).await?;
            }
            PanelKind::Models if !cancelled => {
                let row = &panel.source[index];
                self.request("selectModel", json!({"sessionId":self.session,"source":row["source"],"modelId":row["id"],"profileId":row["profile_id"],"reasoning":row["reasoning"]})).await?;
                let source = match row["source"].as_str() {
                    Some("nvidia") => Some("nvidia"),
                    Some("modelscope") => Some("modelscope"),
                    Some("opencode") => Some("opencode"),
                    _ => None,
                };
                if row.get("reasoning").is_none()
                    && let Some(source) = source
                {
                    self.input = self.panel.take().unwrap().draft;
                    self.refresh().await?;
                    return self.show_provider_reasoning(source).await;
                }
            }
            PanelKind::Sessions if !cancelled => {
                self.session = panel.source[index]["id"]
                    .as_str()
                    .ok_or("Invalid session identity.")?
                    .into();
                self.show_history().await?;
            }
            _ => {}
        }
        self.input = self.panel.take().unwrap().draft;
        self.refresh().await
    }
    fn start_prompt(&mut self, prompt: String) -> Result<()> {
        if self.active.is_some()
            || self.compaction_owner.is_some()
            || self.background_id.starts_with("terminal-recovery-")
            || self.background_id.starts_with("terminal-memory-mutation-")
        {
            return Err("Finish or stop the active conversation operation first.".into());
        }
        let owner = self.new_run_owner("prompt")?;
        let mut payload = owner.payload();
        payload["prompt"] = json!(prompt);
        payload["noIndex"] = json!(self.no_index);
        self.screen.print(&format!("\nYou\n{prompt}\n"))?;
        let pending = self.host.begin_prompt(&payload)?;
        self.active_owner = Some(owner);
        self.pending.clear();
        self.status = "Reverie is working · Ctrl+C to stop".into();
        let host = self.host.clone();
        let sink = self.sink.clone();
        self.active = Some(tokio::spawn(async move {
            host.complete_prompt(json!("terminal-prompt"), pending, sink)
                .await
        }));
        Ok(())
    }
    async fn stop(&mut self) -> Result<()> {
        self.queue.clear();
        if self.active.as_ref().is_some_and(|task| !task.is_finished()) {
            let payload = self
                .active_owner
                .as_ref()
                .ok_or("The active run has no owner.")?
                .payload();
            if let Err(error) = self.request("stopPrompt", payload).await
                && self.active.as_ref().is_some_and(|task| !task.is_finished())
            {
                return Err(error);
            }
            self.status = "Stopping · preserving completed work".into();
        }
        if self.connectors.background {
            self.stop_connector_operation().await?;
        } else {
            self.stop_context_operation().await?;
        }
        self.stop_plugin_startup().await?;
        Ok(())
    }
    async fn command(&mut self, text: &str) -> Result<()> {
        if (self.background_id.starts_with("terminal-recovery-")
            || self.background_id.starts_with("terminal-memory-mutation-"))
            && !matches!(
                text.split_whitespace().next(),
                Some("/stop" | "/cancel" | "/quit" | "/exit" | "/q" | "/help" | "/h")
            )
            && !(self.background_id.starts_with("terminal-memory-mutation-")
                && memory::permits_pending_control(text))
        {
            if self.background_id.starts_with("terminal-memory-mutation-") {
                return Err("Memory management is pending; wait for its original result before another command.".into());
            }
            return Err("Checkpoint recovery is pending; wait for its original result before another command.".into());
        }
        if let Some(args) = text
            .strip_prefix("/wstyle")
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            return self.wstyle(args.trim()).await;
        }
        if let Some(focus) = text
            .strip_prefix("/compact")
            .filter(|rest| rest.is_empty() || rest.chars().next().is_some_and(char::is_whitespace))
        {
            return self.start_compaction(focus.trim());
        }
        let args = shlex::split(text).ok_or("Command contains an unclosed quote.")?;
        match args.first().map(String::as_str) {
            Some("/quit" | "/exit" | "/q") => {
                self.stop().await?;
                self.quitting = true;
            }
            Some("/stop" | "/cancel") => self.stop().await?,
            Some("/help" | "/h") => self.screen.print(TERMINAL_HELP)?,
            Some("/mode") => self.mode_command(&args[1..]).await?,
            Some("/fork" | "/rewind" | "/export") => self.transcript_command(&args).await?,
            Some("/checkpoints" | "/rollback") => self.recovery_command(&args).await?,
            Some("/resume") => {
                if args.len() != 1 {
                    return Err("Use /resume without replacement prompt text.".into());
                }
                self.start_resume()?;
            }
            Some("/model")
                if matches!(args.get(1).map(String::as_str), Some("delete" | "remove")) =>
            {
                self.confirm_model_removal(&args[2..]).await?;
            }
            Some("/model") if args.get(1).is_some_and(|value| value == "headers") => {
                self.standard_headers(&args[2..]).await?
            }
            Some("/codex") if args.len() == 2 && args[1] == "headers" => {
                self.provider_headers("codex").await?
            }
            Some("/model") if args.get(1).is_some_and(|value| value == "add") => {
                let (fields, provider) = match args[2..].split_last_chunk::<2>() {
                    Some((fields, [flag, name])) if flag == "--provider" => {
                        (fields, reverie_core::provider::transport_name(name)?)
                    }
                    _ => (&args[2..], "openai-chat"),
                };
                let (model, base, key) = match fields {
                    [model, base] if !base.starts_with("--") => (model, base, None),
                    [model, base, key] if !base.starts_with("--") && !key.starts_with("--") => {
                        (model, base, Some(key))
                    }
                    _ => return Err(
                        "Use /model add <id> <base_url> [api_key_env] [--provider <transport>]."
                            .into(),
                    ),
                };
                let added = self.request("addStandardModel", json!({"model":{"model":model,"base_url":base,"provider":provider,"api_key_env":key}})).await?;
                self.request("selectModel", json!({"sessionId":self.session,"source":"standard","modelId":model,"profileId":added["profile_id"]})).await?;
                self.refresh().await?;
            }
            Some("/model") if args.len() > 1 => {
                self.request(
                    "selectModel",
                    json!({"sessionId":self.session,"source":"standard","modelId":args[1]}),
                )
                .await?;
                self.refresh().await?;
            }
            Some("/model" | "/models") => self.show_model_catalog(None).await?,
            Some("/modelscope") => self.provider_command("modelscope", &args[1..]).await?,
            Some("/nvidia") => self.provider_command("nvidia", &args[1..]).await?,
            Some("/opencode") => self.provider_command("opencode", &args[1..]).await?,
            Some("/session" | "/new")
                if args[0] == "/new" || args.get(1).is_some_and(|value| value == "new") =>
            {
                if self.active.is_some() || self.compaction_owner.is_some() {
                    return Err("Stop the active run before switching conversations.".into());
                }
                let name = if args[0] == "/new" {
                    &args[1..]
                } else {
                    &args[2..]
                };
                let session = self
                    .request("createSession", json!({"name":name.join(" ")}))
                    .await?["session"]
                    .clone();
                self.session = session["id"].as_str().unwrap().into();
                self.refresh().await?;
            }
            Some("/session" | "/sessions") => {
                if self.active.is_some() || self.compaction_owner.is_some() {
                    return Err("Stop the active run before switching conversations.".into());
                }
                let items =
                    self.request("listSessions", json!({})).await?["sessions"]["items"].clone();
                let entries = items.as_array().map(|rows| {
                    rows.iter()
                        .map(|item| (item["name"].as_str(), item["id"].as_str()))
                });
                match session_catalog_text(entries, &self.session) {
                    SessionCatalogText::Choices(labels) => {
                        self.panel(
                            PanelKind::Sessions,
                            "* current · Choose conversation".into(),
                            labels,
                            items,
                            false,
                        );
                    }
                    SessionCatalogText::Notice(message) => self.screen.print(message)?,
                }
            }
            Some("/statistics") => {
                let command = statistics::parse_command(&args[1..], &self.session)?;
                let project = self.host.project_root()?;
                let reply = self
                    .request(
                        "getTokenStatistics",
                        json!({"projectRoot":&project,"filters":command.filters()}),
                    )
                    .await?;
                self.screen
                    .print(&command.format(&reply["statistics"], &project)?)?;
            }
            Some("/settings") => {
                let settings = self
                    .request("listSettings", json!({"sessionId":self.session}))
                    .await?;
                self.screen.print(&format_settings_receipt(&settings)?)?;
            }
            Some("/compaction") => {
                let [_, option, value] = args.as_slice() else {
                    return Err("Use /compaction mode on|off or /compaction threshold <N>.".into());
                };
                let (key, value) = match option.as_str() {
                    "mode" => (
                        "compaction_message_mode",
                        match value.as_str() {
                            "on" | "true" => json!(true),
                            "off" | "false" => json!(false),
                            _ => return Err("计次模式: use on or off.".into()),
                        },
                    ),
                    "threshold" => (
                        "compaction_message_threshold",
                        json!(
                            value
                                .parse::<u64>()
                                .map_err(|_| "Enter a positive assistant message threshold.")?
                        ),
                    ),
                    _ => {
                        return Err(
                            "Use /compaction mode on|off or /compaction threshold <N>.".into()
                        );
                    }
                };
                self.request(
                    "setSetting",
                    json!({"sessionId":self.session,"key":key,"value":value}),
                )
                .await?;
                self.screen.print(&format!("计次模式 {key}: {value}"))?;
                self.refresh().await?;
            }
            Some("/browser-profile") => {
                let [_, value] = args.as_slice() else {
                    return Err("Use /browser-profile persistent|ephemeral.".into());
                };
                self.request(
                    "setSetting",
                    json!({"sessionId":self.session,"key":"browser_profile","value":value}),
                )
                .await?;
                self.screen.print(&format!("Browser profile: {value}"))?;
                self.refresh().await?;
            }
            Some("/permission") => {
                let (key, value) = match args.as_slice() {
                    [_, fallback, value] if fallback == "fallback" => ("auto_review_fallback", value.as_str()),
                    [_, mode] => ("permission_mode", match mode.as_str() { "default"=>"normal", "auto_check"=>"auto", other=>other }),
                    _ => return Err("Use /permission strict|normal|auto|full_access or /permission fallback wait|deny.".into()),
                };
                self.request(
                    "setSetting",
                    json!({"sessionId":self.session,"key":key,"value":value}),
                )
                .await?;
                self.screen.print(&format!("{key}: {value}"))?;
                self.refresh().await?;
            }
            Some("/context") => self.context_command(&args[1..]).await?,
            Some("/skills" | "/skill") => self.skills_command(&args[1..]).await?,
            Some("/markets" | "/market") => self.markets_command(&args[1..]).await?,
            Some("/plugins" | "/plugin") => self.plugins_command(&args[1..]).await?,
            Some("/mcp") => self.mcp_command(&args[1..]).await?,
            Some("/tti" | "/ttv") => self.media_command(&args[0], &args[1..]).await?,
            Some("/connectors" | "/connector") if CONNECTORS_IN_RELEASE => {
                self.connectors_command(&args[1..]).await?
            }
            _ => return Err("Unknown command. Use /help.".into()),
        }
        Ok(())
    }
    async fn key(&mut self, key: KeyEvent) -> Result<()> {
        if key.kind == KeyEventKind::Release {
            return Ok(());
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c')
                if control
                    && self.panel.as_ref().is_some_and(|panel| {
                        panel.kind.is_connector()
                            || panel.kind.is_provider_input()
                            || panel.kind.is_memory()
                    }) =>
            {
                self.submit_panel(true).await?
            }
            KeyCode::Char('d')
                if control
                    && self.input.text.is_empty()
                    && self.panel.as_ref().is_some_and(|panel| {
                        panel.kind.is_connector()
                            || panel.kind.is_provider_input()
                            || panel.kind.is_memory()
                    }) =>
            {
                self.submit_panel(true).await?
            }
            KeyCode::Char('c') if control => {
                if self.active.is_some()
                    || self.background.is_some()
                    || self.plugin_startup.is_some()
                {
                    self.stop().await?;
                } else {
                    self.quitting = true;
                }
            }
            KeyCode::Char('d') if control && self.input.text.is_empty() => {
                self.stop().await?;
                self.quitting = true;
            }
            KeyCode::Esc if self.panel.is_some() => self.submit_panel(true).await?,
            KeyCode::Enter
                if key.modifiers.intersects(
                    KeyModifiers::SHIFT | KeyModifiers::ALT | KeyModifiers::CONTROL,
                ) =>
            {
                self.input.insert("\n")
            }
            KeyCode::Char('j') if control => self.input.insert("\n"),
            KeyCode::Enter if self.panel.is_some() => self.submit_panel(false).await?,
            KeyCode::Enter => {
                if self.input.text.trim().is_empty() {
                    return Ok(());
                }
                let text = self.input.take();
                let private = connectors::private_command(&text)
                    || models::private_headers_command(&text)
                    || media::private_command(&text);
                if !private {
                    self.history.push(text.clone());
                    self.history_cursor = self.history.len();
                }
                if text.starts_with('/') || private {
                    if let Err(error) = self.command(&text).await {
                        if !private {
                            self.input = Input {
                                cursor: text.len(),
                                text,
                            };
                        }
                        return Err(error);
                    }
                } else if self.active.is_some() || self.compaction_owner.is_some() {
                    self.queue.push_back(text);
                    self.status = format!(
                        "Working · {} prompt(s) queued · Ctrl+C to stop",
                        self.queue.len()
                    );
                } else {
                    if let Err(error) = self.start_prompt(text.clone()) {
                        self.input = Input {
                            cursor: text.len(),
                            text,
                        };
                        return Err(error);
                    }
                }
            }
            KeyCode::Up | KeyCode::Down if self.panel.is_some() => {
                let panel = self.panel.as_mut().unwrap();
                panel.selected = if key.code == KeyCode::Up {
                    panel.selected.saturating_sub(1)
                } else {
                    (panel.selected + 1).min(panel.options.len() - 1)
                };
            }
            KeyCode::Char(' ')
                if self.panel.as_ref().is_some_and(|panel| {
                    panel.multiple && panel.selected < panel.options.len() - 1
                }) =>
            {
                let panel = self.panel.as_mut().unwrap();
                if !panel.checked.insert(panel.selected) {
                    panel.checked.remove(&panel.selected);
                }
            }
            KeyCode::Up | KeyCode::Down
                if should_navigate_history(
                    &self.input.text,
                    self.input.cursor,
                    &self.history,
                    self.history_cursor,
                    key.code == KeyCode::Down,
                ) =>
            {
                if self.history_cursor == self.history.len() {
                    self.history_draft = self.input.clone();
                }
                self.history_cursor = if key.code == KeyCode::Up {
                    self.history_cursor.saturating_sub(1)
                } else {
                    (self.history_cursor + 1).min(self.history.len())
                };
                self.input = if self.history_cursor == self.history.len() {
                    self.history_draft.clone()
                } else {
                    let text = self.history[self.history_cursor].clone();
                    Input {
                        cursor: text.len(),
                        text,
                    }
                };
            }
            KeyCode::Up => self.input.vertical(true),
            KeyCode::Down => self.input.vertical(false),
            KeyCode::Left => self.input.left(),
            KeyCode::Right => self.input.right(),
            KeyCode::Backspace => self.input.backspace(),
            KeyCode::Delete => self.input.delete(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            KeyCode::Char('u') if control => {
                let end = self.input.cursor;
                self.input.home();
                self.input.text.replace_range(self.input.cursor..end, "");
            }
            KeyCode::Char(ch) if !control && !key.modifiers.contains(KeyModifiers::ALT) => {
                if let Some(panel) = self.panel.as_mut()
                    && panel.kind.accepts_input()
                {
                    panel.selected = panel.options.len() - 1;
                }
                self.input.insert(&ch.to_string());
            }
            _ => {}
        }
        Ok(())
    }
    async fn event(&mut self, event: Value) -> Result<()> {
        if self.plugin_startup.is_some()
            && self.plugin_startup_id.is_empty()
            && event["automatic"] == true
            && event["type"] == "extension.progress"
            && event["phase"] == "started"
            && event["project_root"].as_str() == self.host.project_root()?.to_str()
            && let Some(id) = event["operation_id"].as_str().filter(|id| !id.is_empty())
        {
            self.plugin_startup_id = id.into();
        }
        if matches!(
            event["type"].as_str(),
            Some("context.usage" | "context.compaction.started" | "context.compaction.finished")
        ) && !event.as_object().is_some_and(|fields| {
            self.active_owner
                .as_ref()
                .into_iter()
                .chain(self.compaction_owner.as_ref())
                .any(|owner| owner.matches(fields))
        }) {
            return Ok(());
        }
        match event["type"].as_str() {
            Some("context.usage") => self.context_usage = event["usage"].clone(),
            Some("context.compaction.started") => {
                self.status = "Compacting context · Ctrl+C to stop".into()
            }
            Some("context.compaction.finished") => {
                self.status = if self.compaction_owner.is_some() {
                    "Context compaction finished"
                } else {
                    "Context compaction finished · continuing task"
                }
                .into()
            }
            Some("extension.progress")
                if (self.background_id.strip_prefix("plugin:")
                    == event["operation_id"].as_str()
                    || (!self.plugin_startup_id.is_empty()
                        && event["operation_id"] == self.plugin_startup_id))
                    && event["project_root"].as_str() == self.host.project_root()?.to_str() =>
            {
                let (domain, command) = if self.connectors.background {
                    ("MCP", "mcp")
                } else {
                    ("Plugin", "plugins")
                };
                self.status = format!(
                    "{domain} {} · /{command} stop",
                    event["phase"].as_str().unwrap_or("working")
                );
            }
            Some("plugin.update_check")
                if (self.background_id.strip_prefix("plugin:")
                    == event["operation_id"].as_str()
                    || (!self.plugin_startup_id.is_empty()
                        && event["operation_id"] == self.plugin_startup_id))
                    && event["project_root"].as_str() == self.host.project_root()?.to_str() =>
            {
                self.status = format!(
                    "Plugin {} · {} · /plugins stop",
                    display_text(event["plugin_id"].as_str().unwrap_or_default()),
                    event["status"]
                        .as_str()
                        .or(event["phase"].as_str())
                        .unwrap_or("working")
                );
                self.screen
                    .print(&display_text(&serde_json::to_string_pretty(&event)?))?;
            }
            Some("plugin.startup_check")
                if self.plugin_startup.is_some()
                    && event["automatic"] == true
                    && event["project_root"].as_str() == self.host.project_root()?.to_str() =>
            {
                let result = &event["result"];
                if result["type"] == "plugins" && result["operation_id"] == self.plugin_startup_id {
                    self.print_plugin_checks(result)?;
                } else {
                    self.screen
                        .print(&display_text(&serde_json::to_string_pretty(result)?))?;
                    self.status = "Plugin startup check failed".into();
                }
            }
            Some("mcp.notification")
                if CONNECTORS_IN_RELEASE
                    && self.active.is_none()
                    && event["authorization_id"].is_string()
                    && matches!(
                        event["status"].as_str(),
                        Some(
                            "awaiting_authorization" | "callback_received" | "denied" | "cancelled"
                        )
                    ) =>
            {
                self.status = format!(
                    "Connector {} · {} · /connectors list",
                    display_text(event["server_id"].as_str().unwrap_or_default()),
                    event["status"].as_str().unwrap()
                );
            }
            Some("recovery.progress") if event["operation_id"] == self.background_id => {
                self.status = format!(
                    "Checkpoint recovery {} · /stop requests cancellation; wait for the result",
                    event["phase"].as_str().unwrap_or("pending")
                );
            }
            Some("context.progress") if event["operation_id"] == self.background_id => {
                self.status = format!(
                    "Context {} · {}/{} · /context stop",
                    event["phase"].as_str().unwrap_or("working"),
                    event["completed"].as_u64().unwrap_or(0),
                    event["total"].as_u64().unwrap_or(0)
                );
            }
            Some("context.progress")
                if event["automatic"] == true
                    && self.active.is_none()
                    && self.background.is_none() =>
            {
                self.status = format!(
                    "Background context {} · /context watch off",
                    event["phase"].as_str().unwrap_or("working")
                );
            }
            Some("assistant.delta") => self.screen.feed(
                &mut self.pending,
                event["text"].as_str().unwrap_or_default(),
            )?,
            Some("approval.request") => {
                self.screen.flush(&mut self.pending)?;
                self.panel(
                    PanelKind::Approval,
                    format!(
                        "Approve {}?  {}",
                        event["tool"].as_str().unwrap_or("tool"),
                        event["arguments"]
                    ),
                    approval_options(&event)
                        .map(|(_, label)| label.to_owned())
                        .collect(),
                    event,
                    false,
                );
            }
            Some("user.question") => {
                self.screen.flush(&mut self.pending)?;
                if let Some(reason) = event["reason"].as_str().filter(|reason| !reason.is_empty()) {
                    self.screen.print(reason)?;
                }
                let mut options = event["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|option| option.as_str().map(str::to_owned))
                    .collect::<Vec<_>>();
                options.push("Write a custom answer".into());
                let multiple = event["multiple"] == true;
                self.panel(
                    PanelKind::Question,
                    event["question"].as_str().unwrap_or_default().into(),
                    options,
                    event,
                    multiple,
                );
            }
            Some("ui.event") if event["event"]["type"] == "tool_start" => {
                self.screen.flush(&mut self.pending)?;
                self.status = format!(
                    "Running {} · Ctrl+C to stop",
                    event["event"]["tool_name"].as_str().unwrap_or("tool")
                );
            }
            Some("ui.event") if event["event"]["type"] == "tool_progress" => {
                self.screen.feed(
                    &mut self.pending,
                    event["event"]["text"].as_str().unwrap_or_default(),
                )?;
            }
            _ => {}
        }
        Ok(())
    }
    async fn loop_events(&mut self) -> Result<()> {
        let mut waiting_dialogs = VecDeque::new();
        loop {
            if self.quitting && self.background_id.starts_with("media:") {
                self.host.shutdown();
            }
            // A run can request approval while the user is typing a credential.
            // Deliver that dialog after the form closes so its input never becomes a chat draft.
            let editing = self
                .panel
                .as_ref()
                .is_some_and(|p| p.kind.is_secret() || p.kind.is_provider_input());
            if self.panel.is_none()
                && let Some(event) = waiting_dialogs.pop_front()
            {
                self.event(event).await?;
            }
            while let Ok(event) = self.events.try_recv() {
                if editing
                    && matches!(
                        event["type"].as_str(),
                        Some("approval.request" | "user.question")
                    )
                {
                    waiting_dialogs.push_back(event);
                } else {
                    self.event(event).await?;
                }
            }
            if !editing
                && self
                    .plugin_startup
                    .as_ref()
                    .is_some_and(|task| task.is_finished())
            {
                while let Ok(event) = self.events.try_recv() {
                    self.event(event).await?;
                }
                let result = self.plugin_startup.take().unwrap().await;
                self.plugin_startup_id.clear();
                result?;
                self.refresh().await?;
            }
            if !editing
                && self
                    .background
                    .as_ref()
                    .is_some_and(|task| task.is_finished())
            {
                let reply = self.background.take().unwrap().await?;
                let media = self.background_id.starts_with("media:");
                let memory = self.background_id.starts_with("terminal-memory-");
                while let Ok(event) = self.events.try_recv() {
                    self.event(event).await?;
                }
                self.background_id.clear();
                let control = self.background_control.take();
                if memory {
                    self.print_memory_reply(&reply, control.as_ref())?;
                } else if media {
                    self.print_media_reply(&reply)?;
                } else if reply.kind == "rollback.result" {
                    self.print_recovery_reply(&reply).await?;
                } else if let Some(owner) = self.compaction_owner.take() {
                    self.print_compaction_reply(&reply, &owner)?;
                } else if self.connectors.background {
                    self.print_connector_reply(&reply)?;
                } else if reply.kind == "market.entries" {
                    self.print_market_reply(&reply)?;
                } else if matches!(
                    reply.kind.as_str(),
                    "plugin.prepared" | "plugin.updated" | "plugins"
                ) {
                    self.print_plugin_reply(&reply)?;
                } else {
                    self.print_context_reply(&reply)?;
                }
                self.refresh().await?;
            }
            if !editing && self.active.as_ref().is_some_and(|task| task.is_finished()) {
                let reply = self.active.take().unwrap().await?;
                waiting_dialogs.clear();
                while let Ok(event) = self.events.try_recv() {
                    self.event(event).await?;
                }
                self.active_owner = None;
                self.screen.flush(&mut self.pending)?;
                if let Some(panel) = self
                    .panel
                    .take_if(|p| matches!(p.kind, PanelKind::Approval | PanelKind::Question))
                {
                    self.input = panel.draft;
                }
                if reply.kind == "error" {
                    self.screen
                        .print(reply.fields["error"].as_str().unwrap_or("Run failed."))?;
                } else if reply.kind == "wstyle.result" {
                    self.print_wstyle(&reply)?;
                } else if reply.fields["result"]["success"] != true {
                    self.screen.print(
                        reply.fields["result"]["error"]
                            .as_str()
                            .unwrap_or("Run failed."),
                    )?;
                }
                self.refresh().await?;
            }
            if !self.quitting
                && self.active.is_none()
                && self.compaction_owner.is_none()
                && let Some(prompt) = self.queue.pop_front()
                && let Err(error) = self.start_prompt(prompt)
            {
                self.screen.print(&error.to_string())?;
            }
            if self.quitting
                && self.active.is_none()
                && self.background.is_none()
                && self.plugin_startup.is_none()
            {
                break;
            }
            let usage = self.context_usage_label();
            let status = if usage.is_empty() {
                self.status.clone()
            } else {
                format!("{} · {usage}", self.status)
            };
            self.screen
                .draw(&self.input, &status, &self.pending, self.panel.as_ref())?;
            if let Some(event) = self.input_events.poll(Duration::from_millis(20))? {
                let outcome = match event {
                    Event::Key(key) => self.key(key).await,
                    Event::Paste(text) => {
                        if let Some(panel) = self.panel.as_mut()
                            && panel.kind.accepts_input()
                        {
                            panel.selected = panel.options.len() - 1;
                        }
                        if self
                            .panel
                            .as_ref()
                            .is_some_and(|panel| panel.kind.is_secret())
                        {
                            self.input.insert(&text);
                        } else {
                            self.input.paste(&text);
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if let Err(error) = outcome {
                    self.status = error.to_string();
                }
            }
        }
        Ok(())
    }
}

pub fn run(project: PathBuf, session: Option<String>, no_index: bool) -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let host=Arc::new(KernelHost::for_cli(Kernel::new(project)?));
        let (sender,events)=mpsc::unbounded_channel();
        let sink: EventSink=Arc::new(move |event| { let _=sender.send(event); });
        let screen=Screen::new()?;
        let input_events=InputEvents::new()?;
        let mut tui=Tui { input_events, host, screen, events, sink, session:String::new(), state:Value::Null, input:Input::default(), panel:None, active:None,active_owner:None, background:None,background_id:String::new(),background_control:None,plugin_startup:None,plugin_startup_id:String::new(),compaction_owner:None,context_usage:Value::Null,memory_ui:memory::MemoryUiState::default(), connectors:connectors::ConnectorUiState::default(), queue:VecDeque::new(), pending:String::new(), status:String::new(), history:Vec::new(), history_cursor:0, history_draft:Input::default(), quitting:false, no_index };
        let initialized=tui.request("initialize",json!({})).await?["state"].clone();
        tui.plugin_startup=tui.host.start_plugin_updates(tui.sink.clone())?;
        let selected=session.filter(|id|!id.is_empty()).or_else(|| initialized["sessions"]["current_session_id"].as_str().filter(|id|!id.is_empty()).map(str::to_owned));
        tui.session=if let Some(session)=selected { tui.request("getSession",json!({"sessionId":session})).await?; session } else { tui.request("createSession",json!({})).await?["session"]["id"].as_str().ok_or("Conversation was not created.")?.into() };
        tui.refresh().await?;
        tui.screen.print(&format!("Reverie CLI {VERSION}\n{}\nUse /help for commands. Conversation history remains in terminal scrollback.",tui.host.project_root()?.display()))?;
        tui.show_history().await?;
        let result=tui.loop_events().await;
        tui.host.cancel_all();
        if let Some(task)=tui.active.take() { let _=task.await; }
        if let Some(task)=tui.background.take() { let _=task.await; }
        if let Some(task)=tui.plugin_startup.take() { let _=task.await; }
        tui.host.close_extensions().await;
        result
    })
}

#[cfg(test)]
mod session_catalog_text_tests {
    use super::{SessionCatalogText, session_catalog_text};

    type Entry<'a> = (Option<&'a str>, Option<&'a str>);

    fn present(rows: Option<&[Entry<'_>]>) -> SessionCatalogText {
        session_catalog_text(rows.map(|rows| rows.iter().copied()), "")
    }

    #[test]
    fn a_valid_empty_list_is_an_explicit_normal_result() {
        assert_eq!(
            present(Some(&[])),
            SessionCatalogText::Notice("No conversations were returned.")
        );
    }

    #[test]
    fn a_missing_or_non_list_receipt_is_not_reported_as_empty() {
        assert_eq!(
            present(None),
            SessionCatalogText::Notice(
                "Conversation list unavailable: the response did not contain a list."
            )
        );
        assert_ne!(present(None), present(Some(&[])));
    }

    #[test]
    fn legacy_blank_titles_get_a_display_name_without_replacing_the_id() {
        let rows = [
            (None, Some("A")),
            (Some(""), Some("B")),
            (Some(" \t\u{3000}"), Some("C")),
        ];
        assert_eq!(
            present(Some(&rows)),
            SessionCatalogText::Choices(vec![
                "Untitled chat · A".into(),
                "Untitled chat · B".into(),
                "Untitled chat · C".into()
            ])
        );
    }

    #[test]
    fn original_order_duplicate_titles_spacing_and_opaque_ids_are_unchanged() {
        let rows = [
            (Some(" Name "), Some(" z ")),
            (Some(" Name "), Some("a")),
            (Some("旧名"), None),
        ];
        assert_eq!(
            present(Some(&rows)),
            SessionCatalogText::Choices(vec![
                " Name  ·  z ".into(),
                " Name  · a".into(),
                "旧名 · ".into()
            ])
        );
    }

    #[test]
    fn equal_titles_mark_only_the_exact_current_session_without_moving_it() {
        let rows = [
            (Some("Shared title"), Some("current")),
            (Some("Shared title"), Some(" current ")),
            (Some("Shared title"), Some("CURRENT")),
        ];
        assert_eq!(
            session_catalog_text(Some(rows.iter().copied()), " current "),
            SessionCatalogText::Choices(vec![
                "- Shared title · current".into(),
                "* Shared title ·  current ".into(),
                "- Shared title · CURRENT".into(),
            ])
        );
    }

    #[test]
    fn empty_or_unlisted_current_session_does_not_mark_an_entry() {
        let rows = [
            (Some("A"), Some("")),
            (Some("B"), None),
            (Some("C"), Some("kept")),
        ];
        for current in ["", "different"] {
            let SessionCatalogText::Choices(labels) =
                session_catalog_text(Some(rows.iter().copied()), current)
            else {
                panic!("expected a list of sessions");
            };
            assert!(labels.iter().all(|label| !label.starts_with('*')));
            let original_labels = labels
                .iter()
                .map(|label| label.strip_prefix("- ").unwrap_or(label))
                .collect::<Vec<_>>();
            assert_eq!(original_labels, ["A · ", "B · ", "C · kept"]);
        }
    }

    #[test]
    fn titles_starting_with_a_star_keep_it_outside_the_current_indicator_column() {
        let rows = [
            (Some("* Starred title"), Some("other")),
            (Some("* Starred title"), Some("active")),
        ];
        assert_eq!(
            session_catalog_text(Some(rows.iter().copied()), "active"),
            SessionCatalogText::Choices(vec![
                "- * Starred title · other".into(),
                "* * Starred title · active".into()
            ])
        );
    }
}

#[cfg(test)]
mod history_display_tests {
    use super::{display_text, history_display_text};

    #[test]
    fn plain_history_keeps_lone_cr_and_crlf_line_separators() {
        let content = "\u{7532}\r\u{4e59}\r\nA\n\u{1f9ea}";
        assert_eq!(
            display_text(&history_display_text(content)),
            "\u{7532}\n\u{4e59}\nA\n\u{1f9ea}"
        );
        assert_eq!(content, "\u{7532}\r\u{4e59}\r\nA\n\u{1f9ea}");
    }

    #[test]
    fn history_preserves_empty_lines_and_existing_control_filter() {
        let content = "a\r\r\nb\t\n\x1b[31m\x03c\r";
        assert_eq!(
            display_text(&history_display_text(content)),
            "a\n\nb    \n[31mc\n"
        );
    }

    #[test]
    fn normal_lf_and_crlf_history_remain_equivalent() {
        for content in [
            "",
            "a",
            "\u{7532}\n\u{4e59}",
            "\u{7532}\r\n\u{4e59}",
            "\t\n\x1b",
        ] {
            assert_eq!(
                display_text(&history_display_text(content)),
                display_text(content)
            );
        }
    }
}

#[cfg(test)]
mod history_message_text_tests {
    use super::history_message_text;
    use serde_json::{Value, json};

    #[test]
    fn ordinary_strings_and_individual_text_objects_preserve_prose_and_line_endings() {
        for text in ["", "  文😀  ", "甲\r\n乙\r丙\n", "e\u{301}\t末"] {
            let expected = text.replace("\r\n", "\n").replace('\r', "\n");
            assert_eq!(history_message_text(&json!(text)), expected);
            for kind in ["text", "input_text", "output_text"] {
                assert_eq!(
                    history_message_text(&json!({"type":kind,"text":text})),
                    expected
                );
            }
        }
    }

    #[test]
    fn multipart_history_keeps_visible_block_positions_without_showing_attachment_fields() {
        let content = json!([
            {"type":"text","text":"first\r\n"},
            {"type":"local_image","file_path":"fixture-only","text":"hidden metadata"},
            {"type":"input_text","text":"第二段😀"},
            {"type":"output_text","text":"third\r"}
        ]);
        let original = content.clone();
        assert_eq!(
            history_message_text(&content),
            "first\n\n[Content not shown in terminal history]\n第二段😀\nthird\n"
        );
        assert_eq!(content, original);
        assert_eq!(
            history_message_text(&json!([{"type":"text","text":""},{"type":"text","text":"x"}])),
            "\nx"
        );
    }

    #[test]
    fn absent_non_text_and_malformed_shapes_never_print_unknown_payloads() {
        for content in [
            Value::Null,
            json!([]),
            json!(false),
            json!(0),
            json!({}),
            json!({"type":"thinking","text":"not public text"}),
            json!({"type":"text","text":{"nested":"not public text"}}),
            json!([{"type":"input_audio","source":{"data":"fixture-only"}}]),
            json!([["not a text block"]]),
            json!(["not an explicit text block"]),
        ] {
            assert_eq!(
                history_message_text(&content),
                "[Content not shown in terminal history]"
            );
        }
    }
}

#[cfg(test)]
mod history_view_header_tests {
    use super::history_view_header;

    #[test]
    fn a_positive_cursor_explains_that_earlier_entries_are_not_loaded() {
        for cursor in [1, 60, i64::MAX] {
            assert_eq!(
                history_view_header("Draft conversation", Some(cursor)),
                "Conversation: Draft conversation\nEarlier conversation entries are not loaded in this history view."
            );
        }
    }

    #[test]
    fn no_positive_cursor_preserves_the_original_heading_without_claiming_completeness() {
        for cursor in [None, Some(0), Some(-1)] {
            assert_eq!(
                history_view_header("Short chat", cursor),
                "Conversation: Short chat"
            );
        }
    }

    #[test]
    fn display_keeps_the_existing_title_verbatim() {
        for title in ["", "  draft  ", "\u{5bf9}\u{8bdd}"] {
            assert_eq!(
                history_view_header(title, None),
                format!("Conversation: {title}")
            );
        }
    }
}

#[cfg(test)]
mod terminal_help_tests {
    use super::TERMINAL_HELP;

    #[test]
    fn ctrl_c_help_distinguishes_stopping_work_from_idle_exit_with_an_unsent_draft() {
        assert!(TERMINAL_HELP.contains("Ctrl+C stops active work."));
        assert!(TERMINAL_HELP.contains("When idle, Ctrl+C exits without saving an unsent draft."));
    }

    #[test]
    fn escape_is_identified_as_the_picker_cancel_key() {
        assert!(TERMINAL_HELP.contains("In model and conversation pickers, press Esc to cancel."));
    }

    #[test]
    fn commands_and_existing_newline_and_paste_guidance_are_preserved() {
        assert!(TERMINAL_HELP.starts_with("/model [id]"));
        assert!(TERMINAL_HELP.contains("/stop"));
        assert!(TERMINAL_HELP.contains("/quit"));
        assert!(
            TERMINAL_HELP
                .contains("Enter sends; Shift+Enter, Alt+Enter or Ctrl+J inserts a newline.")
        );
        assert!(TERMINAL_HELP.contains("sending should require explicit submission."));
    }
}

#[cfg(test)]
mod history_navigation_guard_tests {
    use super::should_navigate_history;

    #[test]
    fn only_down_at_the_end_of_unchanged_recalled_multiline_text_advances_history() {
        let original = "one\r\ntwo";
        let history = vec![original.to_owned()];
        assert!(should_navigate_history(
            original,
            original.len(),
            &history,
            0,
            true
        ));
        assert!(!should_navigate_history(
            original,
            original.len(),
            &history,
            0,
            false
        ));
        assert!(!should_navigate_history(original, 1, &history, 0, true));
        assert!(!should_navigate_history(
            original,
            original.len(),
            &history,
            history.len(),
            true
        ));
        let edited = "one\r\ntwo!";
        assert!(!should_navigate_history(
            edited,
            edited.len(),
            &history,
            0,
            true
        ));
    }

    #[test]
    fn single_line_behavior_and_empty_history_are_unchanged() {
        let history = vec!["old prompt".to_owned()];
        for down in [false, true] {
            assert!(should_navigate_history(
                "draft",
                2,
                &history,
                history.len(),
                down
            ));
            assert!(!should_navigate_history("draft", 2, &[], 0, down));
            assert!(!should_navigate_history("one\ntwo", 7, &[], 0, down));
        }
    }
}

#[cfg(test)]
mod settings_receipt_text_tests {
    use super::settings_receipt_text;

    #[test]
    fn unknown_or_invalid_item_list_is_explicitly_unavailable() {
        for old_display in ["null", "{}", "[]", "{\"items\": null}"] {
            let output =
                settings_receipt_text(false, || Ok::<_, &str>(old_display.to_owned())).unwrap();
            assert_eq!(
                output,
                "Settings unavailable: the response did not contain a settings item list."
            );
        }
    }

    #[test]
    fn valid_even_empty_item_lists_retain_the_exact_old_rendering() {
        for pretty_json in [
            "{\n  \"items\": []\n}",
            "{\"items\":[{\"max_context_tokens\":0}],\"unknown_extension\":true}",
        ] {
            let output =
                settings_receipt_text(true, || Ok::<_, &str>(pretty_json.to_owned())).unwrap();
            assert_eq!(output, pretty_json);
        }
    }

    #[test]
    fn serialization_errors_for_valid_items_are_not_hidden() {
        assert_eq!(
            settings_receipt_text(true, || Err("fixture render failure")),
            Err("fixture render failure")
        );
    }
}

#[cfg(test)]
mod settings_receipt_json_tests {
    use super::format_settings_receipt;
    use serde_json::json;

    #[test]
    fn a_successful_envelope_without_an_array_does_not_print_null_as_settings() {
        for receipt in [
            json!({}),
            json!({"settings":null}),
            json!({"settings":[]}),
            json!({"settings":{"items":{}}}),
        ] {
            assert_eq!(
                format_settings_receipt(&receipt).unwrap(),
                "Settings unavailable: the response did not contain a settings item list."
            );
        }
    }

    #[test]
    fn an_explicit_empty_list_and_other_returned_json_are_preserved() {
        let receipt =
            json!({"settings":{"items":[],"workspace_mode":false,"future_metadata":{"value":0}}});
        assert_eq!(
            format_settings_receipt(&receipt).unwrap(),
            serde_json::to_string_pretty(&receipt["settings"]).unwrap()
        );
    }
}
