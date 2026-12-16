use super::{storage::*, *};
use crate::mcp_apps::canonical_json;
use serde_json::json;

const UNKNOWN_ERROR: &str = "Execution outcome is unknown. Check the authoritative tool state; this request will not be replayed.";

fn public_receipt(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        for key in [
            "fingerprint",
            "project_id",
            "session_id",
            "run_id",
            "view_id",
            "revision",
            "tool_name",
        ] {
            object.remove(key);
        }
    }
    value
}

fn unknown(call: &str) -> Value {
    json!({"callId":call,"status":"unknown","error":UNKNOWN_ERROR})
}

fn call_directory(session: &str, view: &str, number: u64) -> Result<PathBuf> {
    revision(number)?;
    Ok(view_path(session, view)?
        .join("calls")
        .join(number.to_string()))
}

impl ViewStore {
    /// This is an immutable narrowing check. It is not live authorization or execution.
    pub fn preflight_call(
        &self,
        session: &str,
        view: &str,
        number: Option<u64>,
        tool: &str,
        arguments: &Value,
    ) -> Result<ViewCallPlan> {
        text(tool, "toolName", MAX_VIEW_TOOL_NAME_BYTES, false)?;
        validate_arguments(arguments)?;
        let manifest = self.current_manifest(session, view, number)?;
        let (tool_name, app_binding) = match manifest.source["kind"].as_str() {
            Some("mcp") => {
                let tool_name = manifest.source["tool_bindings"]
                    .get(tool)
                    .and_then(Value::as_str)
                    .ok_or("MCP App tool is not bound to this view.")?
                    .to_owned();
                (tool_name, Some(manifest.source.clone()))
            }
            Some("model" | "generated") => (tool.into(), None),
            _ => return Err("View tool source is unsupported by this capability profile.".into()),
        };
        if !manifest.callable_tools.contains(&tool_name) {
            return Err("Tool is not callable from this view.".into());
        }
        Ok(ViewCallPlan {
            manifest,
            tool_name,
            app_binding,
        })
    }

    /// Call after live ownership, mode, tool and schema preflight, before invoking
    /// the ordinary executor and its reviewer/approval flow. Denials and Stop
    /// consume the call ID too. Execute is the durable no-replay boundary.
    pub fn begin_call(
        &self,
        identity: &ViewIdentity,
        view: &str,
        number: u64,
        call: &str,
        tool: &str,
        arguments: &Value,
    ) -> Result<BeginCall> {
        self.require_identity(identity)?;
        text(call, "callId", MAX_VIEW_PROVENANCE_BYTES, false)?;
        text(tool, "toolName", MAX_VIEW_TOOL_NAME_BYTES, false)?;
        validate_arguments(arguments)?;
        let _lock = self.lock()?;
        let manifest = self.current_manifest(&identity.session_id, view, Some(number))?;
        if !manifest.callable_tools.iter().any(|name| name == tool) {
            return Err("Tool is not callable from this view.".into());
        }
        let fingerprint = digest(&canonical_json(&json!([tool, arguments]))?);
        let path = call_directory(&identity.session_id, view, number)?
            .join(format!("{}.json", digest(call.as_bytes())));
        if let Some(bytes) = self.optional_bytes(&path, MAX_VIEW_CALL_BYTES)? {
            let Ok(recorded) = serde_json::from_slice::<Value>(&bytes) else {
                return Ok(BeginCall::Duplicate(unknown(call)));
            };
            if recorded.get("fingerprint").and_then(Value::as_str) != Some(fingerprint.as_str()) {
                return Err("Duplicate request has different tool arguments.".into());
            }
            if recorded["callId"] != call
                || !matches!(
                    recorded["status"].as_str(),
                    Some("unknown" | "success" | "error" | "cancelled")
                )
            {
                return Ok(BeginCall::Duplicate(unknown(call)));
            }
            return Ok(BeginCall::Duplicate(public_receipt(recorded)));
        }
        let directory = self.directory(path.parent().unwrap(), true)?;
        let (count, total) = receipt_usage(&directory)?;
        let mut payload = unknown(call);
        payload["fingerprint"] = json!(fingerprint);
        payload["project_id"] = json!(self.project_id);
        payload["session_id"] = json!(identity.session_id);
        payload["view_id"] = json!(view);
        payload["revision"] = json!(number);
        payload["run_id"] = json!(identity.run_id);
        payload["tool_name"] = json!(tool);
        let bytes = serde_json::to_vec(&payload)?;
        if count >= 1024 || total.saturating_add(bytes.len()) > MAX_VIEW_BUNDLE_BYTES {
            return Err(
                "View request receipt limit reached. Create a new view before new operations."
                    .into(),
            );
        }
        write_new_cancellable(
            &directory,
            Path::new(path.file_name().unwrap()),
            &bytes,
            &self.cancel,
        )?;
        Ok(BeginCall::Execute(CallTicket {
            session_id: identity.session_id.clone(),
            view_id: view.into(),
            revision: number,
            call_id: call.into(),
            fingerprint,
            project_id: self.project_id.clone(),
        }))
    }

    /// Persist the final receipt before the caller sends a response. Tickets never execute tools.
    pub fn finish_call(&self, ticket: &CallTicket, outcome: &Value) -> Result<()> {
        if ticket.project_id != self.project_id {
            return Err("View call ticket belongs to another project.".into());
        }
        let outcome = outcome
            .as_object()
            .ok_or("View call outcome must be an object.")?;
        if !matches!(
            outcome.get("status").and_then(Value::as_str),
            Some("success" | "error" | "cancelled")
        ) {
            return Err("View call outcome requires a terminal status.".into());
        }
        let _lock = self.lock()?;
        self.raw_manifest(&ticket.session_id, &ticket.view_id, ticket.revision)?;
        let path = call_directory(&ticket.session_id, &ticket.view_id, ticket.revision)?
            .join(format!("{}.json", digest(ticket.call_id.as_bytes())));
        let mut previous = self
            .optional_json(&path, MAX_VIEW_CALL_BYTES)?
            .ok_or("View call has no write-ahead receipt.")?;
        if previous["fingerprint"] != ticket.fingerprint
            || previous["callId"] != ticket.call_id
            || previous["status"] != "unknown"
        {
            return Err("View call receipt is corrupt, changed, or already terminal.".into());
        }
        let original = previous.clone();
        previous.as_object_mut().unwrap().remove("error");
        for (key, value) in outcome {
            if !matches!(
                key.as_str(),
                "id" | "fingerprint"
                    | "callId"
                    | "project_id"
                    | "session_id"
                    | "run_id"
                    | "view_id"
                    | "revision"
                    | "tool_name"
            ) {
                previous[key] = value.clone();
            }
        }
        let directory = self.directory(path.parent().unwrap(), false)?;
        let (_, total) = receipt_usage(&directory)?;
        let old_size = self
            .optional_bytes(&path, MAX_VIEW_CALL_BYTES)?
            .unwrap()
            .len();
        let mut encoded = serde_json::to_vec(&previous)?;
        if encoded.len() > MAX_VIEW_CALL_BYTES
            || total.saturating_sub(old_size).saturating_add(encoded.len()) > MAX_VIEW_BUNDLE_BYTES
        {
            previous = original;
            previous["status"] = json!("error");
            previous["error"] = json!(
                "Tool completed; result exceeds bridge limit. Inspect the authoritative result before any new operation."
            );
            encoded = serde_json::to_vec(&previous)?;
        }
        atomic_bytes_cancellable(
            &directory,
            Path::new(path.file_name().unwrap()),
            &encoded,
            &self.cancel,
        )
    }

    pub fn call_receipts(&self, session: &str, view: &str, number: u64) -> Result<Vec<Value>> {
        self.manifest(session, view, Some(number))?;
        let directory = match self.directory(&call_directory(session, view, number)?, false) {
            Ok(directory) => directory,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        let mut files = Vec::new();
        for entry in directory.entries()? {
            let entry = entry?;
            let name = entry.file_name();
            if Path::new(&name)
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                let metadata = entry.metadata()?;
                files.push((metadata.modified()?, name));
            }
        }
        files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut result = Vec::new();
        for (_, name) in files.into_iter().take(32) {
            let parsed = read_bytes(&directory, Path::new(&name), MAX_VIEW_CALL_BYTES)
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(Into::into));
            result.push(match parsed {
                Ok(receipt)
                    if receipt["callId"].is_string()
                        && matches!(
                            receipt["status"].as_str(),
                            Some("unknown" | "success" | "error" | "cancelled")
                        ) =>
                {
                    json!({"callId":receipt["callId"],"status":receipt["status"]})
                }
                _ => json!({"callId":"unknown","status":"unknown"}),
            });
        }
        Ok(result)
    }
}

fn validate_arguments(arguments: &Value) -> Result<()> {
    if !arguments.is_object() || serde_json::to_vec(arguments)?.len() > MAX_VIEW_CALL_BYTES {
        return Err("View tool arguments must be a JSON object within 256 KiB.".into());
    }
    Ok(())
}

fn receipt_usage(directory: &Dir) -> Result<(usize, usize)> {
    let mut count = 0usize;
    let mut total = 0usize;
    for entry in directory.entries()? {
        let entry = entry?;
        if Path::new(&entry.file_name())
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let metadata = entry.metadata()?;
            if !entry.file_type()?.is_file() {
                return Err("View receipt must be a regular file.".into());
            }
            count = count.saturating_add(1);
            total = total.saturating_add(usize::try_from(metadata.len()).unwrap_or(usize::MAX));
        }
    }
    Ok((count, total))
}
