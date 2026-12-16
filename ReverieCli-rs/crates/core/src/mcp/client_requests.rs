//! Opt-in, owner-bound MCP sampling and form elicitation. A handler is not authorization.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MAX_REQUESTS: usize = 64;
const MAX_PENDING: usize = 8;
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientRequestCapabilities {
    pub sampling: bool,
    /// The common form capability; URL navigation is not offered.
    pub elicitation: bool,
}
impl ClientRequestCapabilities {
    pub fn public(self) -> Value {
        let mut value = json!({"roots":{"listChanged":false}});
        if self.sampling {
            value["sampling"] = json!({});
        }
        if self.elicitation {
            value["elicitation"] = json!({});
        }
        value
    }
}

pub type ClientRequestFuture = Pin<Box<dyn Future<Output = ClientRequestDecision> + Send>>;
pub type ClientRequestHandler = Arc<dyn Fn(ClientRequest) -> ClientRequestFuture + Send + Sync>;

#[derive(Clone)]
pub struct ClientRequestSupport {
    identity: String,
    capabilities: ClientRequestCapabilities,
    handler: ClientRequestHandler,
}
impl ClientRequestSupport {
    pub fn new(capabilities: ClientRequestCapabilities, handler: ClientRequestHandler) -> Self {
        Self {
            identity: Uuid::new_v4().simple().to_string(),
            capabilities,
            handler,
        }
    }
    pub fn capabilities(&self) -> ClientRequestCapabilities {
        self.capabilities
    }
    pub(super) fn identity(&self) -> &str {
        &self.identity
    }
}

#[derive(Clone, Debug)]
pub struct ClientRequestOwner {
    pub project: PathBuf,
    pub session_id: String,
    pub run_id: String,
    pub call_id: String,
}
#[derive(Clone, Debug)]
pub struct ClientRequestBinding {
    pub project: PathBuf,
    pub session_id: String,
    pub run_id: String,
    pub call_id: String,
    pub server_id: String,
    pub generation: String,
    pub protocol_version: String,
    pub parent_request_id: Value,
    pub server_request_id: Value,
}
pub struct ClientRequest {
    pub binding: ClientRequestBinding,
    pub kind: ClientRequestKind,
    pub cancel: CancellationToken,
}
#[derive(Clone, Debug)]
pub enum ClientRequestKind {
    Sampling {
        params: Value,
    },
    Elicitation {
        message: String,
        requested_schema: Value,
    },
}
#[derive(Debug)]
pub enum ClientRequestDecision {
    /// Both flags represent actual human decisions, before inference and before delivery.
    Sampling {
        result: Value,
        prompt_approved: bool,
        response_approved: bool,
    },
    Elicitation {
        action: ElicitationAction,
        content: Option<Value>,
    },
    Decline,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElicitationAction {
    Accept,
    Decline,
    Cancel,
}

#[derive(Clone, Copy)]
pub(super) struct ClientRequestCall<'a> {
    pub support: &'a ClientRequestSupport,
    pub owner: &'a ClientRequestOwner,
    pub server_id: &'a str,
    pub generation: &'a str,
}

pub(super) enum Dispatch {
    Immediate(Value),
    Pending(
        CancellationToken,
        Pin<Box<dyn Future<Output = Option<Value>> + Send>>,
    ),
}
struct Claim {
    cancel: CancellationToken,
    replied: AtomicBool,
}
struct Active {
    support: ClientRequestSupport,
    binding: ClientRequestBinding,
    cancel: CancellationToken,
    claims: Mutex<HashMap<String, Arc<Claim>>>,
}
pub(super) struct ClientRequestRouter {
    active: Mutex<Option<Arc<Active>>>,
    protocol: Mutex<String>,
    seen: Mutex<HashSet<String>>,
}
pub(super) struct ActiveGuard {
    router: Arc<ClientRequestRouter>,
    active: Arc<Active>,
}
impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.active.cancel.cancel();
        if let Ok(mut current) = self.router.active.lock()
            && current
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &self.active))
        {
            *current = None;
        }
    }
}
impl ClientRequestRouter {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            active: Mutex::new(None),
            protocol: Mutex::new(super::config::PROTOCOL_VERSION.into()),
            seen: Mutex::new(HashSet::new()),
        })
    }
    pub(super) fn set_protocol(&self, protocol: &str) {
        if let Ok(mut current) = self.protocol.lock() {
            *current = protocol.into();
        }
    }
    pub(super) fn protocol(&self) -> String {
        self.protocol
            .lock()
            .map(|value| value.clone())
            .unwrap_or_else(|_| super::config::PROTOCOL_VERSION.into())
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn activate(
        self: &Arc<Self>,
        support: &ClientRequestSupport,
        owner: &ClientRequestOwner,
        server: &str,
        generation: &str,
        protocol: &str,
        parent_id: Value,
        cancel: &CancellationToken,
    ) -> crate::Result<ActiveGuard> {
        if cancel.is_cancelled()
            || !valid_id(&parent_id)
            || [
                owner.session_id.as_str(),
                owner.run_id.as_str(),
                owner.call_id.as_str(),
                server,
                generation,
            ]
            .iter()
            .any(|value| value.is_empty())
        {
            return Err(
                "MCP client requests require a live, fully identified approved owner.".into(),
            );
        }
        let mut current = self
            .active
            .lock()
            .map_err(|_| "MCP client request owner lock was poisoned.")?;
        if current.is_some() {
            return Err("An MCP client request owner is already active.".into());
        }
        let active = Arc::new(Active {
            support: support.clone(),
            binding: ClientRequestBinding {
                project: owner.project.clone(),
                session_id: owner.session_id.clone(),
                run_id: owner.run_id.clone(),
                call_id: owner.call_id.clone(),
                server_id: server.into(),
                generation: generation.into(),
                protocol_version: protocol.into(),
                parent_request_id: parent_id,
                server_request_id: Value::Null,
            },
            cancel: cancel.child_token(),
            claims: Mutex::new(HashMap::new()),
        });
        *current = Some(active.clone());
        Ok(ActiveGuard {
            router: self.clone(),
            active,
        })
    }
    pub(super) fn close(&self) {
        if let Ok(mut active) = self.active.lock()
            && let Some(active) = active.take()
        {
            active.cancel.cancel();
        }
    }
    pub(super) fn complete_parent(&self, message: &Value) {
        if message.get("method").is_none()
            && let Ok(mut current) = self.active.lock()
            && current
                .as_ref()
                .is_some_and(|active| message.get("id") == Some(&active.binding.parent_request_id))
            && let Some(active) = current.take()
        {
            active.cancel.cancel();
        }
    }
    pub(super) fn cancel(&self, message: &Value) -> bool {
        if message.get("id").is_some() || message["method"] != "notifications/cancelled" {
            return false;
        }
        if let Some(active) = self.active.lock().ok().and_then(|active| active.clone())
            && let Some(id) = message["params"].get("requestId").filter(|id| valid_id(id))
            && let Ok(claims) = active.claims.lock()
            && let Some(claim) = claims.get(&id.to_string())
        {
            claim.cancel.cancel();
        }
        true
    }
    pub(super) fn dispatch(&self, message: &Value) -> Dispatch {
        let id = message
            .get("id")
            .filter(|id| valid_id(id))
            .cloned()
            .unwrap_or(Value::Null);
        if id.is_null()
            || message["jsonrpc"] != "2.0"
            || !message["method"].is_string()
            || message.get("result").is_some()
            || message.get("error").is_some()
        {
            return Dispatch::Immediate(error_reply(&id, -32600, "Invalid MCP client request."));
        }
        let current = self.active.lock().ok().and_then(|active| active.clone());
        {
            let Ok(mut seen) = self.seen.lock() else {
                return Dispatch::Immediate(error_reply(
                    &id,
                    -32603,
                    "MCP client request state is unavailable.",
                ));
            };
            let key = id.to_string();
            if seen.contains(&key) {
                if let Some(active) = current.as_ref()
                    && let Ok(claims) = active.claims.lock()
                    && let Some(previous) = claims.get(&key)
                {
                    previous.replied.store(true, Ordering::Release);
                    previous.cancel.cancel();
                }
                return Dispatch::Immediate(error_reply(
                    &id,
                    -32600,
                    "Duplicate MCP server request identity.",
                ));
            }
            if seen.len() >= 65_536 {
                return Dispatch::Immediate(error_reply(
                    &id,
                    -32000,
                    "MCP client request identity budget exhausted; reconnect before further requests.",
                ));
            }
            seen.insert(key);
        }
        let Some(active) = current.filter(|active| !active.cancel.is_cancelled()) else {
            return Dispatch::Immediate(error_reply(
                &id,
                -32000,
                "No live approved tool call owns this client request.",
            ));
        };
        let method = message["method"].as_str().unwrap();
        if !match method {
            "sampling/createMessage" => active.support.capabilities.sampling,
            "elicitation/create" => active.support.capabilities.elicitation,
            _ => false,
        } {
            return Dispatch::Immediate(error_reply(
                &id,
                -32601,
                "This client capability was not advertised.",
            ));
        }
        let claim = {
            let Ok(mut claims) = active.claims.lock() else {
                return Dispatch::Immediate(error_reply(
                    &id,
                    -32603,
                    "MCP client request state is unavailable.",
                ));
            };
            let key = id.to_string();
            if claims.len() >= MAX_REQUESTS
                || claims
                    .values()
                    .filter(|claim| !claim.replied.load(Ordering::Acquire))
                    .count()
                    >= MAX_PENDING
            {
                return Dispatch::Immediate(error_reply(
                    &id,
                    -32000,
                    "MCP client request limit reached for this tool call.",
                ));
            }
            let claim = Arc::new(Claim {
                cancel: active.cancel.child_token(),
                replied: AtomicBool::new(false),
            });
            claims.insert(key, claim.clone());
            claim
        };
        let kind = match parse_kind(method, &message["params"], &active.binding.protocol_version) {
            Ok(kind) => kind,
            Err(reason) => {
                claim.replied.store(true, Ordering::Release);
                return Dispatch::Immediate(error_reply(&id, -32602, reason));
            }
        };
        let mut binding = active.binding.clone();
        binding.server_request_id = id.clone();
        let request = ClientRequest {
            binding,
            kind: kind.clone(),
            cancel: claim.cancel.clone(),
        };
        let reply_owner = active.cancel.clone();
        Dispatch::Pending(
            reply_owner,
            Box::pin(async move {
                if active.cancel.is_cancelled() || claim.replied.load(Ordering::Acquire) {
                    return None;
                }
                let future = catch_unwind(AssertUnwindSafe(|| (active.support.handler)(request)));
                let response = match future {
                    Err(_) => error_reply(&id, -32603, "MCP client request handler failed."),
                    Ok(mut future) => {
                        let decision = tokio::select! {
                            biased;
                            _ = claim.cancel.cancelled() => Ok(ClientRequestDecision::Cancel),
                            decision = std::future::poll_fn(|context| {
                                match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(context))) {
                                    Ok(Poll::Ready(value)) => Poll::Ready(Ok(value)),
                                    Ok(Poll::Pending) => Poll::Pending,
                                    Err(_) => Poll::Ready(Err(())),
                                }
                            }) => decision,
                        };
                        match decision {
                            Ok(_) if claim.cancel.is_cancelled() => decision_reply(
                                &id,
                                &kind,
                                &active.binding.protocol_version,
                                ClientRequestDecision::Cancel,
                            ),
                            Ok(decision) => decision_reply(
                                &id,
                                &kind,
                                &active.binding.protocol_version,
                                decision,
                            ),
                            Err(_) => {
                                error_reply(&id, -32603, "MCP client request handler failed.")
                            }
                        }
                    }
                };
                if active.cancel.is_cancelled() || claim.replied.swap(true, Ordering::AcqRel) {
                    None
                } else {
                    Some(response)
                }
            }),
        )
    }
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}
fn error_reply(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn keys(object: &Map<String, Value>, allowed: &[&str]) -> bool {
    object.keys().all(|key| allowed.contains(&key.as_str()))
}
fn optional_string(object: &Map<String, Value>, field: &str) -> bool {
    object.get(field).is_none_or(Value::is_string)
}
fn bounded(value: &Value, limit: usize) -> bool {
    serde_json::to_vec(value).is_ok_and(|bytes| bytes.len() <= limit)
}
fn valid_content(content: &Value, protocol: &str) -> bool {
    if let Some(contents) = content.as_array() {
        return protocol == "2025-11-25"
            && !contents.is_empty()
            && contents.len() <= 64
            && contents.iter().all(valid_block);
    }
    valid_block(content)
}
fn valid_block(content: &Value) -> bool {
    let Some(object) = content.as_object() else {
        return false;
    };
    if !keys(
        object,
        &["type", "text", "data", "mimeType", "annotations", "_meta"],
    ) || object.get("_meta").is_some_and(|value| !value.is_object())
        || object.get("annotations").is_some_and(|value| {
            !value.as_object().is_some_and(|annotations| {
                keys(annotations, &["audience", "priority", "lastModified"])
                    && optional_string(annotations, "lastModified")
                    && annotations.get("audience").is_none_or(|audience| {
                        audience.as_array().is_some_and(|audience| {
                            audience
                                .iter()
                                .all(|role| matches!(role.as_str(), Some("user" | "assistant")))
                        })
                    })
                    && annotations.get("priority").is_none_or(|priority| {
                        priority
                            .as_f64()
                            .is_some_and(|priority| (0.0..=1.0).contains(&priority))
                    })
            })
        })
    {
        return false;
    }
    match object.get("type").and_then(Value::as_str) {
        Some("text") => {
            object.get("text").is_some_and(Value::is_string)
                && !object.contains_key("data")
                && !object.contains_key("mimeType")
        }
        Some(kind @ ("image" | "audio")) => {
            !object.contains_key("text")
                && object
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .is_some_and(|mime| {
                        mime.starts_with(&format!("{kind}/")) && mime.len() > kind.len() + 1
                    })
                && object
                    .get("data")
                    .and_then(Value::as_str)
                    .is_some_and(|data| !data.is_empty() && STANDARD.decode(data).is_ok())
        }
        _ => false,
    }
}
fn parse_kind(
    method: &str,
    params: &Value,
    protocol: &str,
) -> std::result::Result<ClientRequestKind, &'static str> {
    if !["2025-06-18", "2025-11-25"].contains(&protocol) {
        return Err("Unsupported MCP client request protocol.");
    }
    let Some(object) = params.as_object().filter(|_| bounded(params, MAX_BYTES)) else {
        return Err("MCP client request params must be a bounded object.");
    };
    if object.get("_meta").is_some_and(|value| !value.is_object()) {
        return Err("MCP request metadata must be an object.");
    }
    match method {
        "sampling/createMessage" => {
            if !keys(
                object,
                &[
                    "messages",
                    "modelPreferences",
                    "systemPrompt",
                    "includeContext",
                    "temperature",
                    "maxTokens",
                    "stopSequences",
                    "metadata",
                    "_meta",
                ],
            ) || !object
                .get("messages")
                .and_then(Value::as_array)
                .is_some_and(|messages| {
                    messages.len() <= 256
                        && messages.iter().all(|message| {
                            message.as_object().is_some_and(|object| {
                                keys(object, &["role", "content"])
                                    && matches!(
                                        message["role"].as_str(),
                                        Some("user" | "assistant")
                                    )
                                    && valid_content(&message["content"], protocol)
                            })
                        })
                })
                || !object
                    .get("maxTokens")
                    .and_then(Value::as_u64)
                    .is_some_and(|tokens| tokens > 0 && tokens <= i32::MAX as u64)
                || !optional_string(object, "systemPrompt")
                || object
                    .get("temperature")
                    .is_some_and(|value| !value.is_number())
                || object
                    .get("metadata")
                    .is_some_and(|value| !value.is_object())
                || object.get("stopSequences").is_some_and(|value| {
                    !value.as_array().is_some_and(|values| {
                        values.len() <= 64 && values.iter().all(Value::is_string)
                    })
                })
            {
                return Err(
                    "Invalid or unsupported sampling parameters/content; tool use is not advertised.",
                );
            }
            if let Some(context) = object.get("includeContext")
                && (!matches!(context.as_str(), Some("none" | "thisServer" | "allServers"))
                    || (protocol == "2025-11-25" && context != "none"))
            {
                return Err("Unsupported sampling context request.");
            }
            if let Some(preferences) = object.get("modelPreferences") {
                let Some(preferences) = preferences.as_object() else {
                    return Err("Invalid sampling model preferences.");
                };
                if !keys(
                    preferences,
                    &[
                        "hints",
                        "costPriority",
                        "speedPriority",
                        "intelligencePriority",
                    ],
                ) || ["costPriority", "speedPriority", "intelligencePriority"]
                    .iter()
                    .any(|field| {
                        preferences.get(*field).is_some_and(|value| {
                            !value
                                .as_f64()
                                .is_some_and(|value| (0.0..=1.0).contains(&value))
                        })
                    })
                    || preferences.get("hints").is_some_and(|value| {
                        !value.as_array().is_some_and(|hints| {
                            hints.len() <= 64
                                && hints.iter().all(|hint| {
                                    hint.as_object().is_some_and(|hint| {
                                        keys(hint, &["name"]) && optional_string(hint, "name")
                                    })
                                })
                        })
                    })
                {
                    return Err("Invalid sampling model preferences.");
                }
            }
            Ok(ClientRequestKind::Sampling {
                params: params.clone(),
            })
        }
        "elicitation/create" => {
            if !keys(object, &["message", "requestedSchema", "mode", "_meta"])
                || !object.get("message").is_some_and(Value::is_string)
                || object
                    .get("mode")
                    .is_some_and(|mode| mode != "form" || protocol != "2025-11-25")
            {
                return Err("Only form elicitation is advertised for this protocol.");
            }
            let schema = &params["requestedSchema"];
            compile_elicitation_schema(schema, protocol)?;
            Ok(ClientRequestKind::Elicitation {
                message: params["message"].as_str().unwrap().into(),
                requested_schema: schema.clone(),
            })
        }
        _ => Err("Unknown MCP client request method."),
    }
}

pub(crate) fn compile_elicitation_schema(
    schema: &Value,
    protocol: &str,
) -> std::result::Result<jsonschema::Validator, &'static str> {
    let Some(object) = schema.as_object().filter(|_| bounded(schema, 128 * 1024)) else {
        return Err("Elicitation schema must be a bounded flat object schema.");
    };
    if !keys(
        object,
        &[
            "type",
            "properties",
            "required",
            "title",
            "description",
            "additionalProperties",
        ],
    ) || schema["type"] != "object"
        || !optional_string(object, "title")
        || !optional_string(object, "description")
        || object
            .get("additionalProperties")
            .is_some_and(|value| !value.is_boolean())
    {
        return Err(
            "Elicitation schema must use the supported flat schema subset; references are disabled.",
        );
    }
    let Some(properties) = schema["properties"]
        .as_object()
        .filter(|properties| properties.len() <= 256)
    else {
        return Err("Elicitation properties must be a bounded object.");
    };
    if let Some(required) = object.get("required")
        && !required.as_array().is_some_and(|fields| {
            fields.iter().all(|field| {
                field
                    .as_str()
                    .is_some_and(|name| properties.contains_key(name))
            })
        })
    {
        return Err("Elicitation required fields must name declared properties.");
    }
    for property in properties.values() {
        primitive_schema(property, protocol)?;
    }
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .offline()
        .build(schema)
        .map_err(|_| "Elicitation schema is invalid; external retrieval is disabled.")?;
    for property in properties.values() {
        if let Some(default) = property.get("default") {
            let property_validator = jsonschema::options()
                .should_validate_formats(true)
                .offline()
                .build(property)
                .map_err(|_| "Elicitation property schema is invalid.")?;
            if !property_validator.is_valid(default) {
                return Err("Elicitation default does not satisfy its property schema.");
            }
        }
    }
    Ok(validator)
}
fn enum_choices(value: &Value, key: &str) -> bool {
    value[key].as_array().is_some_and(|choices| {
        !choices.is_empty()
            && choices.len() <= 256
            && choices.iter().all(|choice| {
                choice.as_object().is_some_and(|object| {
                    keys(object, &["const", "title"])
                        && choice["const"].is_string()
                        && optional_string(object, "title")
                })
            })
    })
}
fn primitive_schema(schema: &Value, protocol: &str) -> std::result::Result<(), &'static str> {
    let Some(object) = schema.as_object() else {
        return Err("Elicitation property schema must be an object.");
    };
    let common = ["type", "title", "description", "default"];
    let extra: &[&str] = match schema["type"].as_str() {
        Some("string") => &[
            "minLength",
            "maxLength",
            "format",
            "enum",
            "enumNames",
            "pattern",
            "oneOf",
        ],
        Some("number" | "integer") => &["minimum", "maximum"],
        Some("boolean") => &[],
        Some("array") if protocol == "2025-11-25" => &["items", "minItems", "maxItems"],
        _ => return Err("Elicitation properties must use supported primitive or enum types."),
    };
    if object
        .keys()
        .any(|key| !common.contains(&key.as_str()) && !extra.contains(&key.as_str()))
        || !optional_string(object, "title")
        || !optional_string(object, "description")
    {
        return Err(
            "Unsupported elicitation schema keyword; references and nested objects are disabled.",
        );
    }
    if let Some(format) = object.get("format")
        && !matches!(
            format.as_str(),
            Some("email" | "uri" | "date" | "date-time")
        )
    {
        return Err("Unsupported elicitation string format.");
    }
    if let Some(values) = object.get("enum") {
        if !values.as_array().is_some_and(|values| {
            !values.is_empty() && values.len() <= 256 && values.iter().all(Value::is_string)
        }) || object.get("enumNames").is_some_and(|names| {
            !names.as_array().is_some_and(|names| {
                Some(names.len()) == values.as_array().map(Vec::len)
                    && names.iter().all(Value::is_string)
            })
        }) {
            return Err("Invalid elicitation enum choices.");
        }
    } else if object.contains_key("enumNames") {
        return Err("Elicitation enumNames requires enum choices.");
    }
    if object.contains_key("oneOf") && (protocol != "2025-11-25" || !enum_choices(schema, "oneOf"))
    {
        return Err("Unsupported elicitation titled enum.");
    }
    if let Some(pattern) = object.get("pattern")
        && (protocol != "2025-11-25" || pattern.as_str().is_none_or(|pattern| pattern.len() > 1024))
    {
        return Err("Unsupported elicitation string pattern.");
    }
    if schema["type"] == "array" {
        let items = &schema["items"];
        let valid = items.as_object().is_some_and(|items_object| {
            (keys(items_object, &["type", "enum"])
                && items["type"] == "string"
                && items["enum"].as_array().is_some_and(|values| {
                    !values.is_empty() && values.len() <= 256 && values.iter().all(Value::is_string)
                }))
                || (keys(items_object, &["anyOf"]) && enum_choices(items, "anyOf"))
        });
        if !valid {
            return Err("Elicitation arrays must contain string enum choices only.");
        }
    }
    Ok(())
}
fn decision_reply(
    id: &Value,
    kind: &ClientRequestKind,
    protocol: &str,
    decision: ClientRequestDecision,
) -> Value {
    match (kind, decision) {
        (
            ClientRequestKind::Sampling { .. },
            ClientRequestDecision::Sampling {
                result,
                prompt_approved: true,
                response_approved: true,
            },
        ) => {
            if result.as_object().is_some_and(|object| {
                keys(object, &["role", "content", "model", "stopReason"])
                    && matches!(result["role"].as_str(), Some("user" | "assistant"))
                    && result["model"]
                        .as_str()
                        .is_some_and(|model| !model.is_empty())
                    && optional_string(object, "stopReason")
                    && result["stopReason"] != "toolUse"
                    && valid_content(&result["content"], protocol)
            }) && bounded(&result, MAX_BYTES)
            {
                json!({"jsonrpc":"2.0","id":id,"result":result})
            } else {
                error_reply(
                    id,
                    -32603,
                    "Sampling response is invalid or uses an unadvertised capability.",
                )
            }
        }
        (ClientRequestKind::Sampling { .. }, ClientRequestDecision::Cancel) => {
            error_reply(id, -32800, "Sampling request cancelled.")
        }
        (
            ClientRequestKind::Sampling { .. },
            ClientRequestDecision::Decline | ClientRequestDecision::Sampling { .. },
        ) => error_reply(id, -1, "User declined sampling or its required reviews."),
        (
            ClientRequestKind::Elicitation {
                requested_schema, ..
            },
            ClientRequestDecision::Elicitation {
                action: ElicitationAction::Accept,
                content: Some(content),
            },
        ) => {
            let declared = requested_schema["properties"].as_object();
            if content.as_object().is_some_and(|object| {
                object
                    .keys()
                    .all(|name| declared.is_some_and(|properties| properties.contains_key(name)))
            }) && bounded(&content, MAX_BYTES)
                && compile_elicitation_schema(requested_schema, protocol)
                    .is_ok_and(|validator| validator.is_valid(&content))
            {
                json!({"jsonrpc":"2.0","id":id,"result":{"action":"accept","content":content}})
            } else {
                error_reply(
                    id,
                    -32603,
                    "Elicitation answer does not satisfy the requested schema.",
                )
            }
        }
        (
            ClientRequestKind::Elicitation { .. },
            ClientRequestDecision::Decline
            | ClientRequestDecision::Elicitation {
                action: ElicitationAction::Decline,
                ..
            },
        ) => json!({"jsonrpc":"2.0","id":id,"result":{"action":"decline"}}),
        (
            ClientRequestKind::Elicitation { .. },
            ClientRequestDecision::Cancel
            | ClientRequestDecision::Elicitation {
                action: ElicitationAction::Cancel,
                ..
            },
        ) => json!({"jsonrpc":"2.0","id":id,"result":{"action":"cancel"}}),
        _ => error_reply(
            id,
            -32603,
            "MCP client request handler returned an incompatible decision.",
        ),
    }
}

#[cfg(test)]
mod tests;
