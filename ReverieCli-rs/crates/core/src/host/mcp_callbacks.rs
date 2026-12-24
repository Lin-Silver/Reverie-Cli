use super::*;
use crate::mcp::client_requests::{
    ClientRequest, ClientRequestCapabilities, ClientRequestDecision, ClientRequestKind,
    ClientRequestSupport, ElicitationAction,
};
use tokio::sync::mpsc;

struct PendingRequest {
    request: ClientRequest,
    reply: oneshot::Sender<ClientRequestDecision>,
}

type Routes = Arc<Mutex<HashMap<(String, String), mpsc::UnboundedSender<PendingRequest>>>>;

pub(super) struct Callbacks {
    support: ClientRequestSupport,
    routes: Routes,
}

impl Default for Callbacks {
    fn default() -> Self {
        let routes: Routes = Default::default();
        let target = routes.clone();
        let support = ClientRequestSupport::new(
            ClientRequestCapabilities {
                sampling: true,
                elicitation: true,
            },
            Arc::new(move |request| {
                let sender = target.lock().ok().and_then(|routes| {
                    routes
                        .get(&(
                            request.binding.run_id.clone(),
                            request.binding.call_id.clone(),
                        ))
                        .cloned()
                });
                Box::pin(async move {
                    let Some(sender) = sender else {
                        return ClientRequestDecision::Cancel;
                    };
                    let cancel = request.cancel.clone();
                    let (reply, receiver) = oneshot::channel();
                    if sender.send(PendingRequest { request, reply }).is_err() {
                        return ClientRequestDecision::Cancel;
                    }
                    tokio::select! { biased;
                        _ = cancel.cancelled() => ClientRequestDecision::Cancel,
                        reply = receiver => reply.unwrap_or(ClientRequestDecision::Cancel),
                    }
                })
            }),
        );
        Self { support, routes }
    }
}

struct Route<'a> {
    callbacks: &'a Callbacks,
    key: (String, String),
}
impl Drop for Route<'_> {
    fn drop(&mut self) {
        if let Ok(mut routes) = self.callbacks.routes.lock() {
            routes.remove(&self.key);
        }
    }
}

impl Callbacks {
    pub(super) fn support(&self) -> ClientRequestSupport {
        self.support.clone()
    }
    fn listen(
        &self,
        run: &str,
        call: &str,
    ) -> Result<(Route<'_>, mpsc::UnboundedReceiver<PendingRequest>)> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let key = (run.to_owned(), call.to_owned());
        let mut routes = lock(&self.routes)?;
        if routes.contains_key(&key) {
            return Err("This MCP parent call already has an active callback route.".into());
        }
        routes.insert(key.clone(), sender);
        Ok((
            Route {
                callbacks: self,
                key,
            },
            receiver,
        ))
    }
}

impl KernelHost {
    pub(super) async fn call_mcp(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
        lease: &crate::mcp::McpCallLease,
        emit: &impl Fn(Value),
    ) -> Result<(ToolResult, Vec<Value>, Option<Value>)> {
        let (_route, mut requests) = self.mcp_callbacks.listen(&run.id, &call.id)?;
        let owner = crate::mcp::client_requests::ClientRequestOwner {
            project: run.execution_root.clone(),
            session_id: run.session.clone(),
            run_id: run.id.clone(),
            call_id: call.id.clone(),
        };
        let options = Default::default();
        let rpc =
            lease.call_approved_for_app(args.clone(), &options, Some(&owner), &control.cancel);
        tokio::pin!(rpc);
        loop {
            tokio::select! { biased;
                result = &mut rpc => return Ok((result.result,result.model_content,result.app_result)),
                pending = requests.recv() => {
                    let Some(pending) = pending else { return Err("MCP callback route closed.".into()); };
                    let cancel = pending.request.cancel.clone();
                    let response = self.mcp_client_request(run, control, call, lease, &pending.request, emit);
                    tokio::pin!(response);
                    let decision = tokio::select! { biased;
                        result = &mut rpc => return Ok((result.result,result.model_content,result.app_result)),
                        _ = control.cancel.cancelled() => ClientRequestDecision::Cancel,
                        _ = cancel.cancelled() => ClientRequestDecision::Cancel,
                        result = &mut response => match result {
                            Ok(decision) => decision,
                            Err(error) if error.is::<questions::CancelledQuestion>() => ClientRequestDecision::Cancel,
                            Err(_) if control.cancel.is_cancelled() || cancel.is_cancelled() => ClientRequestDecision::Cancel,
                            Err(error) => {
                                emit(json!({"type":"mcp.client_request","status":"failed","server_id":lease.tool.server_id,
                                    "call_id":call.id,"server_request_id":pending.request.binding.server_request_id,"error":error.to_string()}));
                                ClientRequestDecision::Decline
                            }
                        },
                    };
                    let _ = pending.reply.send(decision);
                },
            }
        }
    }

    async fn mcp_client_request(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        lease: &crate::mcp::McpCallLease,
        request: &ClientRequest,
        emit: &impl Fn(Value),
    ) -> Result<ClientRequestDecision> {
        let binding = &request.binding;
        if binding.project != run.execution_root
            || binding.session_id != run.session
            || binding.run_id != run.id
            || binding.call_id != call.id
            || binding.server_id != lease.tool.server_id
            || binding.generation != lease.tool.generation
            || control.cancel.is_cancelled()
            || request.cancel.is_cancelled()
        {
            return Err(
                "MCP client request no longer belongs to this live approved parent call.".into(),
            );
        }
        match &request.kind {
            ClientRequestKind::Sampling { params } => {
                self.mcp_sampling(run, control, request, params, emit).await
            }
            ClientRequestKind::Elicitation {
                message,
                requested_schema,
            } => {
                let answer = self.user_question(run, control, &json!({
                    "question":format!("MCP server {} requests form data: {}\nEnter a JSON object matching this schema, or choose Decline/Cancel.",binding.server_id,message),
                    "reason":serde_json::to_string_pretty(requested_schema)?,
                    "options":["Decline","Cancel"],
                }),emit).await?;
                if !answer.success {
                    return Ok(ClientRequestDecision::Cancel);
                }
                let content: Value = match serde_json::from_str(&answer.output) {
                    Ok(content) => content,
                    Err(_) if answer.output == "Cancel" => {
                        return Ok(ClientRequestDecision::Cancel);
                    }
                    Err(_) => return Ok(ClientRequestDecision::Decline),
                };
                let validator = crate::mcp::client_requests::compile_elicitation_schema(
                    requested_schema,
                    &binding.protocol_version,
                )?;
                if !validator.is_valid(&content)
                    || !content.as_object().is_some_and(|fields| {
                        fields
                            .keys()
                            .all(|key| requested_schema["properties"].get(key).is_some())
                    })
                {
                    return Err("The form answer does not satisfy the requested schema.".into());
                }
                let approved = self
                    .mcp_review(
                        run,
                        control,
                        request,
                        (
                            "Send these exact form answers to the MCP server?",
                            &content,
                            "send_form",
                        ),
                        emit,
                    )
                    .await?;
                Ok(ClientRequestDecision::Elicitation {
                    action: approved,
                    content: (approved == ElicitationAction::Accept).then_some(content),
                })
            }
        }
    }

    async fn mcp_review(
        &self,
        run: &Run,
        control: &RunControl,
        request: &ClientRequest,
        review: (&str, &Value, &str),
        emit: &impl Fn(Value),
    ) -> Result<ElicitationAction> {
        let (question, reviewed, option) = review;
        let ids = vec![option.to_owned(), "decline".to_owned(), "cancel".to_owned()];
        let binding = &request.binding;
        let reason = json!({"server_id":binding.server_id,"generation":binding.generation,
            "parent_call_id":binding.call_id,"server_request_id":binding.server_request_id,
            "reviewed":reviewed});
        let answer = self
            .user_question_with_options(
                run,
                control,
                &json!({
                    "question":question,"reason":serde_json::to_string_pretty(&reason)?,
                    "options":["Approve","Decline","Cancel"],
                }),
                Some(&ids),
                emit,
            )
            .await?;
        Ok(
            if !answer.success
                || control.cancel.is_cancelled()
                || request.cancel.is_cancelled()
                || answer.data["selectedOptionId"] == "cancel"
            {
                ElicitationAction::Cancel
            } else if answer.data["selectedOptionId"] == option {
                ElicitationAction::Accept
            } else {
                ElicitationAction::Decline
            },
        )
    }

    async fn mcp_sampling(
        &self,
        run: &Run,
        control: &RunControl,
        request: &ClientRequest,
        params: &Value,
        emit: &impl Fn(Value),
    ) -> Result<ClientRequestDecision> {
        let transport = crate::provider::transport_name(
            run.model["provider"].as_str().unwrap_or("openai-chat"),
        )?;
        let mut messages = Vec::new();
        if let Some(prompt) = params["systemPrompt"].as_str() {
            messages.push(json!({"role":"system","content":prompt}));
        }
        for message in params["messages"]
            .as_array()
            .ok_or("Sampling messages are required.")?
        {
            let parts = crate::mcp::result::sampling_content(&message["content"], transport)?;
            if !parts.is_empty() {
                messages.push(json!({"role":message["role"],"content":parts}));
            }
        }
        let mut model = run.model.clone();
        let requested = params["maxTokens"]
            .as_u64()
            .ok_or("Sampling maxTokens is required.")?;
        let cap = ["max_tokens", "max_output_tokens", "max_completion_tokens"]
            .iter()
            .filter_map(|key| model[*key].as_u64())
            .chain(
                (transport == "gemini")
                    .then(|| model["extra_body"]["generationConfig"]["maxOutputTokens"].as_u64())
                    .flatten(),
            )
            .filter(|value| *value > 0)
            .fold(requested, u64::min);
        model["max_tokens"] = json!(cap);
        model["max_output_tokens"] = json!(cap);
        if !model["max_completion_tokens"].is_null() {
            model["max_completion_tokens"] = json!(cap);
        }
        if let Some(value) = params.get("temperature") {
            model["temperature"] = value.clone();
        }
        if let Some(value) = params.get("stopSequences") {
            model["stop"] = value.clone();
            model["stop_sequences"] = value.clone();
        }
        if transport == "gemini"
            && let Some(generation) = model
                .get_mut("extra_body")
                .and_then(|extra| extra.get_mut("generationConfig"))
                .and_then(Value::as_object_mut)
        {
            generation.insert("maxOutputTokens".into(), json!(cap));
            for key in ["temperature", "stopSequences"] {
                if let Some(value) = params.get(key) {
                    generation.insert(key.into(), value.clone());
                }
            }
        }
        let mut config = run.config.clone();
        config["stream_responses"] = json!(false);
        let usage = model_context::request_usage(&messages, &[], &model, &config)?;
        let review = json!({"model":{"source":model["model_source"],"id":model["model"],"transport":transport},"messages":messages,
            "max_tokens":cap,"usage":usage,"additional_history_included":false});
        match self
            .mcp_review(
                run,
                control,
                request,
                (
                    "Allow this MCP sampling request to use the selected session model?",
                    &review,
                    "allow_sampling",
                ),
                emit,
            )
            .await?
        {
            ElicitationAction::Accept => {}
            ElicitationAction::Cancel => return Ok(ClientRequestDecision::Cancel),
            ElicitationAction::Decline => return Ok(ClientRequestDecision::Decline),
        }
        let proxy = config["api_proxy"].as_str().unwrap_or_default().to_owned();
        let client = {
            let mut clients = lock(&self.clients)?;
            if !clients.contains_key(&proxy) {
                clients.insert(proxy.clone(), Arc::new(ProviderClient::new(Some(&proxy))?));
            }
            clients[&proxy].clone()
        };
        emit(
            json!({"type":"mcp.sampling","phase":"inference","server_id":request.binding.server_id,"call_id":request.binding.call_id,"usage":usage}),
        );
        let turn = client
            .chat(&model, &config, &messages, &[], &request.cancel, |_| {})
            .await?;
        // Inference is already complete, even if forwarding is later declined.
        // Never bill the preflight context estimate or trigger a retry on a
        // ledger error. Match ordinary chat's child and review exclusions.
        if run.child.is_none()
            && !run.acceptance_review
            && !turn.usage.is_null()
            && lock(&run.store)?
                .record_mcp_sampling_usage(&request.binding, &model, &turn.usage)
                .is_err()
        {
            emit(
                json!({"type":"token.statistics.warning","source":"mcp_sampling",
                "message":"Could not preserve provider usage for this request."}),
            );
        }
        if !turn.tool_calls.is_empty() {
            return Err(
                "MCP sampling returned unadvertised tool calls; no tool was executed.".into(),
            );
        }
        if !turn.usage.is_null() {
            emit(json!({"type":"model.usage","usage":turn.usage,"source":"mcp_sampling"}));
        }
        let stop_reason = match turn.finish_reason.as_deref() {
            Some("stop" | "end_turn") => Some("endTurn"),
            Some("stop_sequence") => Some("stopSequence"),
            reason => reason,
        };
        let mut result = json!({"role":"assistant","content":{"type":"text","text":turn.content},
            "model":model["model"]});
        if let Some(reason) = stop_reason {
            result["stopReason"] = json!(reason);
        }
        match self
            .mcp_review(
                run,
                control,
                request,
                (
                    "Send this exact sampled response to the MCP server?",
                    &result,
                    "send_sampling",
                ),
                emit,
            )
            .await?
        {
            ElicitationAction::Accept => {}
            ElicitationAction::Cancel => return Ok(ClientRequestDecision::Cancel),
            ElicitationAction::Decline => return Ok(ClientRequestDecision::Decline),
        }
        Ok(ClientRequestDecision::Sampling {
            result,
            prompt_approved: true,
            response_approved: true,
        })
    }
}
