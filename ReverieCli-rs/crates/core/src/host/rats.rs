use crate::rats::{CallOptions, RatsRuntime};
use serde_json::{Map, Value, json};
use std::{path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

const ENGINE_PROVIDER: &str = "reverie.engine";
const FALLBACK_CATALOG_LIMIT: u64 = 16;
const FALLBACK_CATALOG_RESULTS: u64 = 5;

pub(super) fn is_action(action: &str) -> bool {
    matches!(
        action,
        "ratsState"
            | "ratsStateCached"
            | "ratsDefineCustomProvider"
            | "ratsRemoveCustomProvider"
            | "ratsRegisterProvider"
            | "ratsSetProviderEnabled"
            | "ratsAddEngine"
            | "ratsRemoveRoot"
            | "ratsSetEnabled"
            | "ratsDescribe"
            | "ratsTasks"
            | "ratsTaskStatus"
            | "ratsTaskEvents"
            | "ratsTaskCancel"
            | "ratsTaskLogs"
    )
}

fn optional_text<'a>(payload: &'a Value, key: &str) -> crate::Result<&'a str> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(""),
        Some(Value::String(value)) => Ok(value.trim()),
        Some(_) => Err(format!("{key} must be a string.").into()),
    }
}

fn required_text<'a>(payload: &'a Value, key: &str) -> crate::Result<&'a str> {
    let value = optional_text(payload, key)?;
    if value.is_empty() {
        Err(format!("{key} is required.").into())
    } else {
        Ok(value)
    }
}

fn optional_u64(payload: &Value, key: &str) -> crate::Result<Option<u64>> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a non-negative integer.").into()),
    }
}

fn task_identity(payload: &Value) -> crate::Result<(&str, &str, &str)> {
    Ok((
        required_text(payload, "serviceId")?,
        required_text(payload, "taskId")?,
        optional_text(payload, "providerId")?,
    ))
}

fn names(payload: &Value) -> crate::Result<Vec<String>> {
    match payload.get("names") {
        None => Ok(Vec::new()),
        Some(Value::Array(_)) => serde_json::from_value(payload["names"].clone())
            .map_err(|_| "names must be an array of strings.".into()),
        Some(_) => Err("names must be an array of strings.".into()),
    }
}

fn custom_provider_definition(payload: &Value) -> crate::Result<Value> {
    if let Some(definition) = payload.get("definition").filter(|value| !value.is_null()) {
        return Ok(definition.clone());
    }
    let object = payload
        .as_object()
        .ok_or("Custom provider definition must be an object.")?;
    let inline = object
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "action" | "id" | "requestId"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<String, Value>>();
    if inline.is_empty() {
        return Err("Custom provider definition is required.".into());
    }
    Ok(Value::Object(inline))
}

fn state_reply(value: Value) -> (&'static str, Value) {
    ("rats.state", json!({"rats":value}))
}

pub(super) fn handle_action(
    runtime: &RatsRuntime,
    action: &str,
    payload: &Value,
    cancel: &impl Fn() -> bool,
) -> crate::Result<(&'static str, Value)> {
    if !is_action(action) {
        return Err("Unsupported RATS action.".into());
    }
    match action {
        "ratsState" => Ok(state_reply(runtime.refresh(cancel)?)),
        "ratsStateCached" => Ok(state_reply(runtime.state_cached()?)),
        "ratsDefineCustomProvider" => Ok(state_reply(
            runtime.define_custom_provider(&custom_provider_definition(payload)?, cancel)?,
        )),
        "ratsRemoveCustomProvider" => Ok(state_reply(
            runtime.remove_custom_provider(required_text(payload, "providerId")?, cancel)?,
        )),
        "ratsRegisterProvider" => {
            let executable = Path::new(required_text(payload, "executable")?);
            let provider = optional_text(payload, "providerId")?;
            let provider = if provider.is_empty() {
                ENGINE_PROVIDER
            } else {
                provider
            };
            Ok(state_reply(
                runtime.register_provider(provider, executable, cancel)?,
            ))
        }
        "ratsAddEngine" => Ok(state_reply(runtime.register_provider(
            ENGINE_PROVIDER,
            Path::new(required_text(payload, "executable")?),
            cancel,
        )?)),
        "ratsRemoveRoot" => Ok(state_reply(
            runtime.remove_root(Path::new(required_text(payload, "root")?), cancel)?,
        )),
        "ratsSetProviderEnabled" | "ratsSetEnabled" => {
            let enabled = payload
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or("enabled must be a boolean.")?;
            let provider = if action == "ratsSetEnabled" {
                ENGINE_PROVIDER
            } else {
                let value = optional_text(payload, "providerId")?;
                if value.is_empty() {
                    ENGINE_PROVIDER
                } else {
                    value
                }
            };
            let permissions = payload
                .get("permissions")
                .cloned()
                .unwrap_or_else(|| json!([]));
            Ok(state_reply(runtime.set_provider_enabled(
                provider,
                Path::new(required_text(payload, "executable")?),
                enabled,
                &permissions,
                cancel,
            )?))
        }
        "ratsDescribe" => {
            let service = required_text(payload, "serviceId")?;
            let provider = optional_text(payload, "providerId")?;
            let definitions = runtime.describe(service, &names(payload)?, provider, cancel)?;
            Ok((
                "rats.definitions",
                json!({
                    "provider_id":provider,
                    "service_id":service,
                    "definitions":definitions
                }),
            ))
        }
        "ratsTasks" => {
            let service = optional_text(payload, "serviceId")?;
            let provider = optional_text(payload, "providerId")?;
            let tasks = runtime.sync_tasks(service, provider, cancel)?;
            Ok((
                "rats.tasks",
                json!({
                    "provider_id":provider,
                    "service_id":service,
                    "tasks":tasks
                }),
            ))
        }
        "ratsTaskStatus" => {
            let (service, task, provider) = task_identity(payload)?;
            let deadline = optional_u64(payload, "deadlineMs")?;
            let result = runtime.task_status(service, task, provider, deadline, cancel)?;
            Ok((
                "rats.task.status",
                json!({"service_id":service,"task_id":task,"result":result}),
            ))
        }
        "ratsTaskEvents" => {
            let (service, task, provider) = task_identity(payload)?;
            let cursor = optional_u64(payload, "cursor")?;
            let limit = optional_u64(payload, "limit")?.unwrap_or(32);
            let deadline = optional_u64(payload, "deadlineMs")?;
            let result =
                runtime.task_events(service, task, provider, cursor, limit, deadline, cancel)?;
            Ok((
                "rats.task.events",
                json!({"service_id":service,"task_id":task,"result":result}),
            ))
        }
        "ratsTaskCancel" => {
            let (service, task, provider) = task_identity(payload)?;
            let deadline = optional_u64(payload, "deadlineMs")?;
            let result = runtime.cancel_task(service, task, provider, deadline, cancel)?;
            Ok((
                "rats.task.cancelled",
                json!({"service_id":service,"task_id":task,"result":result}),
            ))
        }
        "ratsTaskLogs" => {
            let (service, task, provider) = task_identity(payload)?;
            let cursor = optional_u64(payload, "cursor")?;
            let limit = optional_u64(payload, "limit")?.unwrap_or(65_536);
            let deadline = optional_u64(payload, "deadlineMs")?;
            let result =
                runtime.task_logs(service, task, provider, cursor, limit, deadline, cancel)?;
            Ok((
                "rats.task.logs",
                json!({"service_id":service,"task_id":task,"result":result}),
            ))
        }
        _ => Err("Unsupported RATS action.".into()),
    }
}

pub(super) fn catalog_tool_definition() -> Value {
    json!({
        "type":"function",
        "function":{
            "name":"rats_catalog",
            "description":"Search compact catalogs of enabled RATS provider services. Search reports matching native tools without spending their schemas; load discloses full schemas, and those tools become directly callable on the next agent step.",
            "parameters":{
                "type":"object",
                "properties":{
                    "operation":{"type":"string","enum":["list","search","load"],"description":"List compact entries, search for relevant tools, or load exact names."},
                    "query":{"type":"string","description":"Task keywords for search."},
                    "service_id":{"type":"string","description":"Optional exact connected RATS service id."},
                    "provider_id":{"type":"string","description":"Optional exact allowlisted RATS provider id."},
                    "names":{"type":"array","items":{"type":"string"},"maxItems":FALLBACK_CATALOG_LIMIT,"description":"Exact native provider tool names for load."},
                    "load":{"type":"boolean","default":false,"description":"Search only: also disclose the full schema of matches that have one. Matches without a schema stay uncallable. Leave off and load only names you need."},
                    "max_results":{"type":"integer","minimum":1,"maximum":FALLBACK_CATALOG_LIMIT,"default":FALLBACK_CATALOG_RESULTS}
                },
                "required":["operation"]
            }
        }
    })
}

pub(super) fn tool_definitions(runtime: &RatsRuntime) -> crate::Result<(u64, Vec<Value>)> {
    Ok(runtime.tool_definitions_snapshot()?)
}

pub(super) fn call_tool(
    runtime: &RatsRuntime,
    provider_id: &str,
    service_id: &str,
    name: &str,
    arguments: &Value,
    options: CallOptions,
    cancel: &impl Fn() -> bool,
) -> crate::Result<Value> {
    if name == "rats_catalog" {
        return Ok(runtime.catalog(arguments, cancel)?);
    }
    Ok(runtime.call_tool(service_id, name, arguments, provider_id, options, cancel)?)
}

pub(super) async fn dispatch_action(
    runtime: Arc<RatsRuntime>,
    action: String,
    payload: Value,
    cancel: CancellationToken,
) -> crate::Result<(&'static str, Value)> {
    tokio::task::spawn_blocking(move || {
        handle_action(&runtime, &action, &payload, &|| cancel.is_cancelled())
    })
    .await
    .map_err(|_| "RATS action worker failed.")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_table_is_exact_and_closed() {
        let actions = [
            "ratsState",
            "ratsStateCached",
            "ratsDefineCustomProvider",
            "ratsRemoveCustomProvider",
            "ratsRegisterProvider",
            "ratsSetProviderEnabled",
            "ratsAddEngine",
            "ratsRemoveRoot",
            "ratsSetEnabled",
            "ratsDescribe",
            "ratsTasks",
            "ratsTaskStatus",
            "ratsTaskEvents",
            "ratsTaskCancel",
            "ratsTaskLogs",
        ];
        assert_eq!(actions.len(), 15);
        assert!(actions.iter().all(|action| is_action(action)));
        for action in ["rats", "ratsTask", "ratsCatalog", "shutdown"] {
            assert!(!is_action(action));
        }
    }

    #[test]
    fn validation_trims_required_text_and_rejects_bad_numbers() {
        let payload = json!({"serviceId": "  service  ", "limit": 32});
        assert_eq!(required_text(&payload, "serviceId").unwrap(), "service");
        assert_eq!(optional_u64(&payload, "limit").unwrap(), Some(32));
        for value in [json!(-1), json!(1.5), json!("32"), json!([])] {
            let bad = json!({"limit": value});
            assert!(optional_u64(&bad, "limit").is_err());
        }
        assert!(required_text(&json!({"serviceId": "  "}), "serviceId").is_err());
        assert!(required_text(&json!({"serviceId": 7}), "serviceId").is_err());
    }

    #[test]
    fn custom_provider_payload_prefers_nested_definition_and_strips_envelope() {
        let inline = json!({
            "action": "ratsDefineCustomProvider",
            "id": "request-1",
            "requestId": "reply-1",
            "providerId": "fixture.provider",
            "product": "Fixture"
        });
        let value = custom_provider_definition(&inline).unwrap();
        assert_eq!(value["providerId"], "fixture.provider");
        assert!(value.get("action").is_none());
        assert!(value.get("id").is_none());
        assert!(value.get("requestId").is_none());

        let nested =
            json!({"definition": {"providerId": "nested.provider"}, "providerId": "ignored"});
        assert_eq!(
            custom_provider_definition(&nested).unwrap()["providerId"],
            "nested.provider"
        );
        assert!(
            custom_provider_definition(&json!({"action": "ratsDefineCustomProvider"})).is_err()
        );
    }

    #[test]
    fn names_errors_are_bounded_and_catalog_schema_has_shipped_limits() {
        let bad = json!({"names": ["ok", 3]});
        assert_eq!(
            names(&bad).unwrap_err().to_string(),
            "names must be an array of strings."
        );
        let definition = catalog_tool_definition();
        assert_eq!(definition["function"]["name"], "rats_catalog");
        assert_eq!(
            definition["function"]["parameters"]["properties"]["names"]["maxItems"],
            FALLBACK_CATALOG_LIMIT
        );
        assert_eq!(
            definition["function"]["parameters"]["properties"]["max_results"]["default"],
            FALLBACK_CATALOG_RESULTS
        );
    }

    #[test]
    fn state_reply_keeps_the_rats_state_envelope() {
        let (kind, fields) = state_reply(json!({"connected": true}));
        assert_eq!(kind, "rats.state");
        assert_eq!(fields["rats"]["connected"], true);
    }
}
