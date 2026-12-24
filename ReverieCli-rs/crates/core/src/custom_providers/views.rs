use super::*;

pub(crate) fn reasoning_options(model: &Value) -> Vec<Value> {
    if model["reasoning"] == false {
        return Vec::new();
    }
    let declared: Vec<_> = model["reasoning_levels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| reasoning_rank(text(value)))
        .filter(|rank| *rank > 0)
        .collect();
    ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
        .into_iter()
        .enumerate()
        .filter(|(rank, _)| {
            declared.is_empty() || *rank == 0 || *rank == 6 || declared.contains(rank)
        })
        .map(|(_, id)| json!({"id":id,"label":id,"description":""}))
        .collect()
}

pub(crate) fn model(record: &Value, raw: &Value) -> Value {
    let id = field(raw, "id");
    let saved = record["model_context_limits"][id.to_lowercase()]
        .as_u64()
        .unwrap_or(0);
    let options = reasoning_options(raw);
    json!({"id":id,"display_name":raw["display_name"].as_str().unwrap_or(id),
        "description":field(raw,"description"),"transport":field(record,"format"),
        "context_length":raw["context_length"],"max_output_tokens":raw["max_output_tokens"],
        "vision":raw["vision"]==true,"tool_calling":raw["tool_calling"]!=false,
        "thinking":raw["reasoning"]!=false,"reasoning":{"control":if options.is_empty(){"none"}else{"effort"},
            "options":options,"value":field(record,"reasoning_effort")},
        "context_limit":saved,"needs_context_limit":saved==0,
        "suggested_context_limit":raw["context_length"].as_u64().unwrap_or(128000)})
}

pub(crate) fn provider(config: &Value, record: &Value) -> Value {
    let (key_source, key) = api_key_with(record, |name| std::env::var(name).ok());
    let masked = key
        .as_ref()
        .map(|key| {
            let letters: Vec<_> = key.chars().collect();
            if letters.len() <= 8 {
                "*".repeat(letters.len())
            } else {
                format!(
                    "{}...{}",
                    letters[..4].iter().collect::<String>(),
                    letters[letters.len() - 4..].iter().collect::<String>()
                )
            }
        })
        .unwrap_or_default();
    let models: Vec<_> = record["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| model(record, row))
        .collect();
    crate::models::public_view(
        &json!({"id":record["id"],"name":record["name"],"base_url":record["base_url"],
        "models_url":models_url(record).unwrap_or_default(),"format":record["format"],"format_label":format_label(field(record,"format")),
        "enabled":record["enabled"]!=false,"active":config["active_model_source"]=="custom" && config["custom_providers"]["active_provider_id"]==record["id"],
        "api_key_masked":masked,"api_key_configured":key.is_some(),"api_key_source":key_source,"api_key_env":record["api_key_env"],
        "selected_model_id":record["selected_model_id"],"selected_model_display_name":record["selected_model_display_name"],
        "max_context_tokens":record["max_context_tokens"],"max_tokens":record["max_tokens"],"supports_vision":record["supports_vision"],
        "thinking":record["thinking"],"reasoning_effort":record["reasoning_effort"],"model_context_limits":record["model_context_limits"],
        "models_synced_at":record["models_synced_at"],"models":models}),
    )
}

fn format_label(format: &str) -> &'static str {
    match format {
        "anthropic" => "Anthropic Messages",
        "gemini" => "Gemini",
        "openai-responses" => "OpenAI Responses",
        _ => "OpenAI Chat Completions",
    }
}

pub(crate) fn source(config: &Value) -> Value {
    let section = &config["custom_providers"];
    let records: Vec<_> = section["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| provider(config, row))
        .collect();
    let active = records
        .iter()
        .find(|row| row["id"] == section["active_provider_id"]);
    let selected_reasoning = active
        .and_then(|row| {
            row["models"]
                .as_array()?
                .iter()
                .find(|model| model["id"] == row["selected_model_id"])
        })
        .map(|model| model["reasoning"].clone())
        .unwrap_or_else(|| json!({"control":"none","options":[],"value":""}));
    let formats: Vec<_> = ["openai-chat", "openai-responses", "anthropic", "gemini"]
        .into_iter()
        .map(|id| json!({"id":id,"label":format_label(id),"description":""}))
        .collect();
    json!({"id":"custom","display_name":"Custom Provider","active":config["active_model_source"]=="custom",
        "selected_model_id":active.map(|row|&row["selected_model_id"]),"selected_provider_id":section["active_provider_id"],
        "models":active.map(|row|&row["models"]).cloned().unwrap_or_else(||json!([])),"config_fields":[],"catalog_live":false,
        "selected_reasoning":selected_reasoning,
        "custom_providers":records,"custom_provider_formats":formats})
}

pub(crate) fn choose(
    record: &mut Value,
    wanted: &str,
    context: Option<u64>,
    effort: Option<&str>,
) -> io::Result<()> {
    let matches: Vec<_> = record["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| field(row, "id").eq_ignore_ascii_case(wanted))
        .cloned()
        .collect();
    let [selected] = matches.as_slice() else {
        return Err(invalid("Custom provider model is unavailable or ambiguous"));
    };
    let id = field(selected, "id");
    if context.is_some_and(|limit| !(1000..=10000000).contains(&limit)) {
        return Err(invalid(
            "Custom context limit must be between 1000 and 10000000 tokens",
        ));
    }
    let effort = effort
        .map(|value| {
            reasoning_effort(&json!(value))
                .ok_or_else(|| invalid("Invalid custom provider reasoning effort"))
        })
        .transpose()?;
    if let Some(level) = effort {
        let options = reasoning_options(selected);
        if !options.is_empty() && !options.iter().any(|option| option["id"] == level) {
            return Err(invalid(
                "Reasoning effort is unavailable for this custom model",
            ));
        }
    }
    record["enabled"] = json!(true);
    record["selected_model_id"] = json!(id);
    record["selected_model_display_name"] = json!(
        selected["display_name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or(id)
    );
    if !record["model_context_limits"].is_object() {
        record["model_context_limits"] = json!({});
    }
    let saved = record["model_context_limits"][id.to_lowercase()].as_u64();
    let limit = context
        .or(saved)
        .or_else(|| selected["context_length"].as_u64())
        .unwrap_or(128000);
    record["model_context_limits"][id.to_lowercase()] = json!(limit);
    record["max_context_tokens"] = json!(limit);
    if let Some(maximum) = selected["max_output_tokens"]
        .as_u64()
        .filter(|value| *value > 0)
    {
        record["max_tokens"] = json!(
            record["max_tokens"]
                .as_u64()
                .unwrap_or(maximum)
                .min(maximum)
        );
    }
    if let Some(vision) = selected["vision"].as_bool() {
        record["supports_vision"] = json!(vision);
    }
    if let Some(level) = effort {
        record["thinking"] = json!(level != "off");
        record["reasoning_effort"] = json!(level);
    }
    Ok(())
}
