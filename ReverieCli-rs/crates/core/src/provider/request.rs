use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Transport {
    Chat,
    Responses,
    Anthropic,
    Gemini,
}

impl Transport {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "openai" | "openai-chat" | "request" | "curl" => Ok(Self::Chat),
            "openai-responses" | "responses" | "codex" => Ok(Self::Responses),
            "anthropic" | "anthropic-messages" | "claude" => Ok(Self::Anthropic),
            "gemini" => Ok(Self::Gemini),
            name => Err(format!("Transport {name} is not yet migrated.").into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Chat => "openai-chat",
            Self::Responses => "openai-responses",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
        }
    }

    pub fn address(self, model: &Value, stream: bool) -> Result<reqwest::Url> {
        if model["model_source"] == "codex" {
            return Ok(reqwest::Url::parse(
                model["wire_url"]
                    .as_str()
                    .ok_or("Codex wire URL is unavailable.")?,
            )?);
        }
        let base = model["base_url"]
            .as_str()
            .ok_or("Model base_url is required.")?
            .trim_end_matches('/');
        let endpoint = model["endpoint"].as_str().filter(|value| !value.is_empty());
        let default = match self {
            Self::Chat => "/chat/completions",
            Self::Responses => "/responses",
            Self::Anthropic => "/messages",
            Self::Gemini => "",
        };
        let mut address = if self == Self::Gemini && endpoint.is_none() {
            let mut address = reqwest::Url::parse(base)?;
            let model = model["model"]
                .as_str()
                .ok_or("Model ID is required.")?
                .trim_start_matches("models/");
            if model.is_empty() {
                return Err("Model ID is required.".into());
            }
            let version = address
                .path()
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("");
            let has_version = version.starts_with('v')
                && version.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
            let mut segments = address
                .path_segments_mut()
                .map_err(|_| "Model URL must support path segments.")?;
            segments.pop_if_empty();
            if !has_version {
                segments.push("v1beta");
            }
            segments.push("models").push(&format!(
                "{model}:{}",
                if stream {
                    "streamGenerateContent"
                } else {
                    "generateContent"
                }
            ));
            drop(segments);
            address
        } else {
            let endpoint = endpoint.unwrap_or(default);
            reqwest::Url::parse(&if endpoint.starts_with("http://")
                || endpoint.starts_with("https://")
            {
                endpoint.to_owned()
            } else if base.ends_with(endpoint) {
                base.to_owned()
            } else {
                format!("{base}/{}", endpoint.trim_start_matches('/'))
            })?
        };
        if !["http", "https"].contains(&address.scheme()) {
            return Err("Model endpoint must use HTTP or HTTPS.".into());
        }
        if self == Self::Gemini && stream {
            address.query_pairs_mut().append_pair("alt", "sse");
        }
        Ok(address)
    }

    pub fn authenticate(
        self,
        mut request: reqwest::RequestBuilder,
        model: &Value,
    ) -> Result<reqwest::RequestBuilder> {
        let (_, key) = crate::models::api_key(model);
        if let Some(key) = key {
            request = match self {
                Self::Anthropic if model["auth_scheme"] == "bearer" => request.bearer_auth(key),
                Self::Anthropic => request.header("x-api-key", key),
                Self::Gemini => request.header("x-goog-api-key", key),
                _ => request.bearer_auth(key),
            };
        }
        if self == Self::Anthropic {
            request = request.header("anthropic-version", "2023-06-01");
        }
        Ok(request)
    }

    pub fn body(
        self,
        model: &Value,
        messages: &[Value],
        tools: &[Value],
        stream: bool,
    ) -> Result<Value> {
        let mut body = match self {
            Self::Chat => {
                let messages: Vec<Value> = messages
                    .iter()
                    .map(|message| {
                        let fields = [
                            "role",
                            "content",
                            "tool_calls",
                            "tool_call_id",
                            "name",
                            "reasoning_content",
                            "audio",
                        ];
                        Value::Object(
                            fields
                                .iter()
                                .filter(|key| {
                                    **key != "reasoning_content"
                                        || model["model_source"] != "nvidia"
                                        || model["preserve_reasoning_history"] == true
                                })
                                .filter_map(|key| {
                                    message
                                        .get(*key)
                                        .map(|value| (key.to_string(), value.clone()))
                                })
                                .collect(),
                        )
                    })
                    .collect();
                let mut body = json!({"model":model["model"],"messages":messages,"stream":stream});
                if !tools.is_empty() {
                    body["tools"] = json!(tools);
                    body["tool_choice"] = json!("auto");
                }
                body
            }
            Self::Responses => responses::body(model, messages, tools, stream)?,
            Self::Anthropic => anthropic::body(model, messages, tools, stream)?,
            Self::Gemini => gemini::body(model, messages, tools)?,
        };
        if let Some(extra) = model["extra_body"].as_object() {
            for (key, value) in extra {
                if [
                    "model",
                    "messages",
                    "input",
                    "contents",
                    "system",
                    "systemInstruction",
                    "tools",
                    "stream",
                ]
                .contains(&key.as_str())
                {
                    return Err(format!("Extra model parameters cannot replace {key}.").into());
                }
                body[key] = value.clone();
            }
        }
        if self != Self::Gemini {
            let options: &[&str] = match self {
                Self::Chat => &[
                    "temperature",
                    "top_p",
                    "stop",
                    "seed",
                    "presence_penalty",
                    "frequency_penalty",
                    "reasoning_effort",
                    "thinking",
                    "max_completion_tokens",
                ],
                Self::Responses => &[
                    "temperature",
                    "top_p",
                    "reasoning",
                    "include",
                    "parallel_tool_calls",
                ],
                Self::Anthropic => &[
                    "temperature",
                    "top_p",
                    "top_k",
                    "stop_sequences",
                    "thinking",
                    "output_config",
                    "metadata",
                ],
                Self::Gemini => unreachable!(),
            };
            for key in options {
                if let Some(value) = model.get(*key) {
                    body[*key] = value.clone();
                }
            }
            if self == Self::Responses {
                if body["reasoning"].is_null()
                    && let Some(effort) = model["reasoning_effort"].as_str()
                {
                    body["reasoning"] = json!({"effort":effort});
                }
                if body["include"].is_null() {
                    body["include"] = json!(["reasoning.encrypted_content"]);
                }
            }
            let output = model
                .get("max_output_tokens")
                .or_else(|| model.get("max_tokens"));
            if let Some(output) = output {
                body[if self == Self::Responses {
                    "max_output_tokens"
                } else {
                    "max_tokens"
                }] = output.clone();
            }
            if self == Self::Anthropic && body["max_tokens"].is_null() {
                body["max_tokens"] = json!(16_384);
            }
        }
        if self == Self::Chat
            && model["model_source"] == "nvidia"
            && model["model"] == "nvidia/nemotron-3.5-super-vl-120b-a12b"
        {
            let visual = messages.iter().any(|message| {
                message["content"].as_array().is_some_and(|parts| {
                    parts.iter().any(|part| {
                        matches!(part["type"].as_str(), Some("image_url" | "video_url"))
                    })
                })
            });
            body["temperature"] = json!(if visual { 0.6 } else { 1.0 });
            body["top_p"] = json!(0.95);
        }
        if self == Self::Chat && stream {
            if body["stream_options"].is_null() {
                body["stream_options"] = json!({});
            }
            body["stream_options"]
                .as_object_mut()
                .ok_or("Chat stream_options must be an object.")?
                .insert("include_usage".into(), json!(true));
        }
        Ok(body)
    }
}

pub(super) fn native(message: &Value, transport: &str, model: &Value) -> Option<Vec<Value>> {
    let native = &message["provider_content"];
    let mut blocks = (native["transport"] == transport && native["model"] == model["model"])
        .then(|| native["content"].as_array())
        .flatten()
        .cloned()?;
    if message["host_followup"]["kind"] == "writer_direct_prose"
        && let Some(calls) = message["tool_calls"].as_array()
    {
        for call in calls.iter().filter(|call| {
            call["id"] == message["host_followup"]["call_id"]
                && call["function"]["name"] == "serial_novel"
        }) {
            let arguments = call["function"]["arguments"].as_str()?;
            let input: Value = serde_json::from_str(arguments).ok()?;
            blocks.push(match transport {
                "anthropic" => json!({"type":"tool_use","id":call["id"],"name":"serial_novel","input":input}),
                "gemini" => json!({"functionCall":{"id":call["id"],"name":"serial_novel","args":input}}),
                "openai-responses" => json!({"type":"function_call","call_id":call["id"],"name":"serial_novel","arguments":arguments}),
                _ => return None,
            });
        }
    }
    Some(blocks)
}

pub(super) fn content(value: &Value) -> Result<Vec<Value>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    if let Some(text) = value.as_str() {
        return Ok(if text.is_empty() {
            Vec::new()
        } else {
            vec![json!({"type":"text","text":text})]
        });
    }
    value
        .as_array()
        .cloned()
        .ok_or_else(|| "Message content must be text or a content array.".into())
}

pub(super) fn image_url(block: &Value) -> Result<&str> {
    block["image_url"]["url"]
        .as_str()
        .or_else(|| block["image_url"].as_str())
        .or_else(|| block["image_url"].get("image_url").and_then(Value::as_str))
        .ok_or_else(|| "Image URL is missing.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_bearer_and_host_writer_call_preserve_the_raw_signed_reply() {
        let model = json!({"model":"fixture","api_key":"synthetic-key","auth_scheme":"bearer"});
        let request = Transport::Anthropic
            .authenticate(
                reqwest::Client::new().post("http://127.0.0.1:1/v1/messages"),
                &model,
            )
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(request.headers()["authorization"], "Bearer synthetic-key");
        assert!(!request.headers().contains_key("x-api-key"));
        assert_eq!(request.headers()["anthropic-version"], "2023-06-01");
        let blocks = json!([{"type":"thinking","thinking":"original thought","signature":"original-signature"},{"type":"text","text":"original chapter"}]);
        let message = json!({"role":"assistant","content":"original chapter","provider_content":{"transport":"anthropic","model":"fixture","content":blocks},"host_followup":{"kind":"writer_direct_prose","call_id":"host-call"},"tool_calls":[{"id":"host-call","type":"function","function":{"name":"serial_novel","arguments":"{\"action\":\"commit_chapter\"}"}}]});
        let original = message.clone();
        let body = Transport::Anthropic.body(&model, &[message.clone(),json!({"role":"tool","name":"serial_novel","tool_call_id":"host-call","content":"result"})], &[], false).unwrap();
        assert_eq!(body["messages"][0]["content"][0], blocks[0]);
        assert_eq!(body["messages"][0]["content"][1], blocks[1]);
        assert_eq!(body["messages"][0]["content"][2]["id"], "host-call");
        assert_eq!(
            body["messages"][1]["content"][0]["tool_use_id"],
            "host-call"
        );
        assert_eq!(message, original);
    }

    fn nvidia(id: &str) -> Value {
        crate::nvidia::runtime(&json!({"api_key":"wire-fixture","selected_model_id":id})).unwrap()
    }

    #[test]
    fn nvidia_reasoning_history_follows_each_profile_without_changing_manual_transport() {
        let messages = vec![
            json!({"role":"assistant","content":"","reasoning_content":"required thought",
            "tool_calls":[{"id":"call-1","type":"function","function":{"name":"list_files","arguments":"{}"}}]}),
            json!({"role":"tool","tool_call_id":"call-1","content":"result"}),
        ];
        for (id, keep) in [
            ("meta/muse-glimmer-30b", false),
            ("minimaxai/minimax-m3.1-flash", true),
            ("mistralai/mistral-large-4-1t-a52b", true),
            ("stepfun-ai/step-5-preview", true),
        ] {
            let body = Transport::Chat
                .body(&nvidia(id), &messages, &[], false)
                .unwrap();
            assert_eq!(
                body["messages"][0].get("reasoning_content").is_some(),
                keep,
                "{id}"
            );
            assert_eq!(body["messages"][0]["tool_calls"], messages[0]["tool_calls"]);
            assert_eq!(body["messages"][1], messages[1]);
        }
        let manual = json!({"model":"manual"});
        assert_eq!(
            Transport::Chat
                .body(&manual, &messages, &[], false)
                .unwrap()["messages"][0]["reasoning_content"],
            "required thought"
        );
    }

    #[test]
    fn nvidia_super_vl_uses_actual_visual_history_for_sampling_after_extra_parameters() {
        let mut model = nvidia("nvidia/nemotron-3.5-super-vl-120b-a12b");
        model["extra_body"]["temperature"] = json!(9);
        model["extra_body"]["top_p"] = json!(0.1);
        for kind in ["image_url", "video_url"] {
            let messages = vec![
                json!({"role":"user","content":[{"type":kind,kind:{"url":"https://example.test/media"}}]}),
                json!({"role":"assistant","content":"history"}),
                json!({"role":"user","content":"now just text"}),
            ];
            let body = Transport::Chat.body(&model, &messages, &[], true).unwrap();
            assert_eq!(body["temperature"], 0.6, "{kind}");
            assert_eq!(body["top_p"], 0.95);
            assert_eq!(body["messages"], json!(messages));
        }
        let text =
            [json!({"role":"user","content":"the words image_url and video_url are not media"})];
        assert_eq!(
            Transport::Chat.body(&model, &text, &[], false).unwrap()["temperature"],
            1.0
        );
        model["model"] = json!("minimaxai/minimax-m3.1-flash");
        assert_eq!(Transport::Chat.body(&model,&[json!({"role":"user","content":[{"type":"image_url","image_url":{"url":"image"}}]})],&[],false).unwrap()["temperature"],1.0);
    }

    #[test]
    fn nvidia_step5_and_sdk_profiles_resolve_distinct_endpoint_contracts() {
        for (endpoint, expected) in [
            ("", "http://localhost:8242/v1/chat/completions"),
            ("/custom/chat", "http://localhost:8242/v1/custom/chat"),
            ("custom/chat", "http://localhost:8242/v1/custom/chat"),
            ("https://example.test/custom", "https://example.test/custom"),
        ] {
            let cfg = json!({"api_key":"fixture","api_url":"http://localhost:8242/v1","endpoint":endpoint,"selected_model_id":"stepfun-ai/step-5-preview"});
            let model = crate::nvidia::runtime(&cfg).unwrap();
            assert_eq!(
                Transport::Chat.address(&model, false).unwrap().as_str(),
                expected
            );
            let mut sdk = cfg;
            sdk["selected_model_id"] = json!("minimaxai/minimax-m3.1-flash");
            assert_eq!(
                Transport::Chat
                    .address(&crate::nvidia::runtime(&sdk).unwrap(), false)
                    .unwrap()
                    .as_str(),
                "http://localhost:8242/v1/chat/completions"
            );
        }
    }
}
