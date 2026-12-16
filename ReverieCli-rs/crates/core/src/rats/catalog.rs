use super::*;
use wire::RequestOptions;

fn compact_tools(value: &Value) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    array(value).iter().filter(|v|!text(&v["name"]).is_empty()&&seen.insert(text(&v["name"]).to_string())).map(|v|json!({"key":text(&v["key"]),"name":text(&v["name"]),"category":if text(&v["category"]).is_empty(){"system"}else{text(&v["category"])},"summary":text(&v["summary"]),"permission":text(&v["permission"]),"flags":strings(&v["flags"]),"schema":if text(&v["schema"]).is_empty(){Value::Null}else{json!(text(&v["schema"]))}})).collect()
}

fn touch(data: &mut SessionData, name: &str) {
    data.lru.retain(|n| n != name);
    data.lru.push(name.into());
}
fn store(data: &mut SessionData, definitions: &[Value], pin: bool) {
    for definition in definitions {
        let name = text(&definition["name"]);
        data.definitions.insert(name.into(), definition.clone());
        touch(data, name);
        if pin {
            data.pinned.insert(name.into());
        }
    }
    while data.definitions.len() > LOADED_LIMIT {
        let Some(index) = data.lru.iter().position(|n| !data.pinned.contains(n)) else {
            break;
        };
        let name = data.lru.remove(index);
        data.definitions.remove(&name);
    }
}
fn qualified(session: &Session, tool: &Value, loaded: bool) -> Value {
    let mut value = tool.clone();
    let d = &session.descriptor;
    value["providerId"] = json!(d.provider_id);
    value["serviceId"] = json!(d.service_id);
    value["nativeToolName"] = json!(text(&tool["name"]));
    value["qualifiedName"] = json!(format!(
        "{}.{}.{}",
        d.provider_id,
        d.service_id,
        text(&tool["name"])
    ));
    value["product"] = json!(d.product);
    value["executable"] = json!(d.executable);
    value["loaded"] = json!(loaded);
    value
}
fn permitted(session: &Session, definition: &Value) -> bool {
    let permission = text(&definition["permission"]);
    permission == "none" || session.permissions.iter().any(|p| p == permission)
}
fn identifier(value: &str) -> String {
    let mut result = String::new();
    for c in value.chars() {
        if c.is_ascii_alphanumeric() {
            result.push(c.to_ascii_lowercase());
        } else if !result.ends_with('_') {
            result.push('_');
        }
    }
    let result = result.trim_matches('_');
    if result.is_empty() {
        "tool".into()
    } else {
        result.into()
    }
}
fn dynamic_name(session: &Session, name: &str, used: &BTreeSet<String>) -> String {
    let d = &session.descriptor;
    let mut base = format!("rats_{}_{}", identifier(&d.provider_id), identifier(name));
    if base.len() > 64 {
        let digest = hex(&sha1::Sha1::digest(
            format!("{}\0{}\0{name}", d.provider_id, d.service_id).as_bytes(),
        ));
        base = format!("{}_{}", base[..53].trim_end_matches('_'), &digest[..10]);
    }
    if used.contains(&base) {
        let digest = hex(&sha1::Sha1::digest(
            format!(
                "{}\0{}\0{}\0{name}",
                d.provider_id,
                d.service_id,
                d.executable.to_string_lossy()
            )
            .as_bytes(),
        ));
        base = format!(
            "{}_{}",
            base[..base.len().min(55)].trim_end_matches('_'),
            &digest[..8]
        );
    }
    base
}
fn definitions(state: &State) -> RatsResult<Vec<Value>> {
    let mut sessions = state.sessions.values().collect::<Vec<_>>();
    sessions.sort_by_key(|s| {
        (
            key(&s.descriptor.executable),
            &s.descriptor.provider_id,
            &s.descriptor.service_id,
        )
    });
    let mut used = BTreeSet::new();
    let mut result = Vec::new();
    for session in sessions {
        let data = lock(&session.data)?;
        for (name, source) in &data.definitions {
            if !source["request_schema"].is_object() || !permitted(session, source) {
                continue;
            }
            let synthetic = dynamic_name(session, name, &used);
            used.insert(synthetic.clone());
            let permission = text(&source["permission"]);
            let mut tags = strings(&source["tags"]);
            tags.extend(["rats".into(), "rtp".into()]);
            tags.extend(session.provider_tags.clone());
            let mut seen = BTreeSet::new();
            tags.retain(|tag| seen.insert(tag.clone()));
            let d = &session.descriptor;
            result.push(json!({"name":synthetic,"provider_id":d.provider_id,"service_id":d.service_id,"native_tool_name":name,"qualified_name":format!("{}.{}.{name}",d.provider_id,d.service_id),"description":if text(&source["summary"]).is_empty(){format!("Native RATS provider tool {name}.")}else{text(&source["summary"]).into()},"parameters":source["request_schema"],"response_schema":source["response_schema"],"category":if text(&source["category"]).is_empty(){"rats"}else{text(&source["category"])},"tags":tags,"permission":permission,"read_only":(["none","read"].contains(&permission)),"concurrency_safe":source["main_thread"]!=true,"destructive":(["edit","asset","run","build"].contains(&permission)),"supports_dry_run":source["dry_run"]==true,"service_executable":d.executable}));
        }
    }
    Ok(result)
}
pub(super) fn update_generation_locked(state: &mut State) -> RatsResult<()> {
    let material=state.sessions.values().map(|session|{let data=lock(&session.data)?;Ok(json!({"provider":session.descriptor.provider_id,"service":session.descriptor.service_id,"executable":session.descriptor.executable,"permissions":session.permissions,"definitions":data.definitions}))}).collect::<RatsResult<Vec<_>>>()?;
    let signature = sha(&serde_json::to_vec(&material).map_err(|_| failure("state_encode"))?);
    if signature != state.signature {
        state.signature = signature;
        state.generation += 1;
    }
    Ok(())
}

struct NoExternalSchema;
impl jsonschema::Retrieve for NoExternalSchema {
    fn retrieve(
        &self,
        _uri: &jsonschema::Uri<String>,
    ) -> std::result::Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        Err("RATS schemas must be self-contained".into())
    }
}

pub(super) fn validate_tool_arguments(definition: &Value, arguments: &Value) -> RatsResult<()> {
    if !arguments.is_object() {
        return Err(failure("invalid_tool_arguments"));
    }
    let validator = jsonschema::options()
        .with_retriever(NoExternalSchema)
        .build(&definition["request_schema"])
        .map_err(|_| failure("invalid_tool_schema"))?;
    if !validator.is_valid(arguments) {
        return Err(failure("invalid_tool_arguments"));
    }
    Ok(())
}

impl RatsRuntime {
    pub(super) fn fetch_descriptions(
        &self,
        session: &Arc<Session>,
        names: &[String],
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Vec<Value>> {
        if names.is_empty() {
            return Ok(vec![]);
        }
        let mut seen = BTreeSet::new();
        let wanted = names
            .iter()
            .filter(|s| !s.trim().is_empty() && seen.insert(s.trim().to_string()))
            .map(|s| s.trim().to_string())
            .take(
                session
                    .capabilities
                    .limit("describe_tools")
                    .min(LOADED_LIMIT as u64) as usize,
            )
            .collect::<Vec<_>>();
        let result = self.request(
            &session.descriptor,
            "catalog.describe",
            json!({"names":wanted}),
            &session.capabilities,
            RequestOptions {
                token: &session.token,
                ..Default::default()
            },
            &|| cancel() || session.cancelled.load(Ordering::Acquire),
        )?;
        let mut accepted = BTreeMap::new();
        let compact = lock(&session.data)?.compact.clone();
        for value in array(&result["tools"]) {
            let name = text(&value["name"]);
            if wanted.iter().any(|n| n == name)
                && value["request_schema"].is_object()
                && permitted(session, value)
                && !compact.iter().any(|entry| {
                    entry["name"] == name
                        && !text(&entry["permission"]).is_empty()
                        && entry["permission"] != value["permission"]
                })
            {
                accepted.insert(name.to_string(), value.clone());
            }
        }
        Ok(accepted.into_values().collect())
    }
    pub fn describe(
        &self,
        service: &str,
        names: &[String],
        provider: &str,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Vec<Value>> {
        check(cancel)?;
        if names.is_empty() {
            return Ok(vec![]);
        }
        let session = self.session(service, provider)?;
        let _io = cancellable_lock(&session.io, cancel)?;
        self.require_current(&session)?;
        let result = self.fetch_descriptions(&session, names, cancel)?;
        let mut state = lock(&self.state)?;
        if state.closed
            || !state
                .sessions
                .get(&(
                    session.descriptor.provider_id.clone(),
                    session.descriptor.service_id.clone(),
                ))
                .is_some_and(|s| Arc::ptr_eq(s, &session))
        {
            return Err(failure("session_unavailable"));
        }
        let retained = {
            let mut data = lock(&session.data)?;
            store(&mut data, &result, false);
            result
                .into_iter()
                .filter(|d| data.definitions.contains_key(text(&d["name"])))
                .collect()
        };
        update_generation_locked(&mut state)?;
        Ok(retained)
    }
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        service: &str,
        provider: &str,
        load: bool,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Vec<Value>> {
        check(cancel)?;
        if query.trim().is_empty() {
            return Err(failure("empty_search_query"));
        }
        let sessions = lock(&self.state)?
            .sessions
            .values()
            .filter(|s| {
                (service.is_empty() || s.descriptor.service_id == service)
                    && (provider.is_empty() || s.descriptor.provider_id == provider)
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut matches = Vec::new();
        for session in sessions {
            let _io = cancellable_lock(&session.io, cancel)?;
            self.require_current(&session)?;
            let ceiling = limit
                .max(1)
                .min(session.capabilities.limit("search_results") as usize);
            let result = self.session_request(
                &session,
                "catalog.search",
                json!({"query":query.trim(),"limit":ceiling}),
                RequestOptions::default(),
                cancel,
            )?;
            let local = array(&result["matches"])
                .iter()
                .filter(|v| v.is_object() && !text(&v["name"]).is_empty())
                .take(ceiling)
                .cloned()
                .collect::<Vec<_>>();
            let names = if load {
                let data = lock(&session.data)?;
                local
                    .iter()
                    .filter(|v| {
                        data.compact
                            .iter()
                            .any(|tool| tool["name"] == v["name"] && tool["schema"].is_string())
                    })
                    .map(|v| text(&v["name"]).to_string())
                    .collect::<Vec<_>>()
            } else {
                vec![]
            };
            let described = self.fetch_descriptions(&session, &names, cancel)?;
            let mut state = lock(&self.state)?;
            if state.closed
                || !state
                    .sessions
                    .get(&(
                        session.descriptor.provider_id.clone(),
                        session.descriptor.service_id.clone(),
                    ))
                    .is_some_and(|s| Arc::ptr_eq(s, &session))
            {
                return Err(failure("session_unavailable"));
            }
            {
                let mut data = lock(&session.data)?;
                store(&mut data, &described, false);
                for item in local {
                    let loaded = load
                        && described.iter().any(|d| d["name"] == item["name"])
                        && data.definitions.contains_key(text(&item["name"]));
                    matches.push(qualified(&session, &item, loaded));
                }
            }
            update_generation_locked(&mut state)?;
        }
        matches.sort_by(|a, b| {
            b["score"]
                .as_i64()
                .unwrap_or(0)
                .cmp(&a["score"].as_i64().unwrap_or(0))
                .then_with(|| text(&a["name"]).cmp(text(&b["name"])))
        });
        matches.truncate(limit.max(1));
        Ok(matches)
    }
    pub fn compact_catalog(&self) -> RatsResult<Vec<Value>> {
        let state = lock(&self.state)?;
        let mut result = Vec::new();
        for session in state.sessions.values() {
            let data = lock(&session.data)?;
            result.extend(
                data.compact.iter().map(|v| {
                    qualified(session, v, data.definitions.contains_key(text(&v["name"])))
                }),
            );
        }
        Ok(result)
    }
    pub fn capability_card(&self) -> RatsResult<Vec<Value>> {
        let state = lock(&self.state)?;
        let mut result = Vec::new();
        for session in state.sessions.values() {
            let data = lock(&session.data)?;
            let mut counts = BTreeMap::<String, usize>::new();
            for tool in &data.compact {
                *counts.entry(text(&tool["category"]).into()).or_default() += 1;
            }
            result.push(json!({"providerId":session.descriptor.provider_id,"serviceId":session.descriptor.service_id,"product":session.descriptor.product,"toolCount":data.compact.len(),"loadedCount":data.definitions.len(),"loadedLimit":LOADED_LIMIT,"permissions":session.permissions,"categories":counts.into_iter().map(|(name,count)|json!({"name":name,"count":count})).collect::<Vec<_>>()}));
        }
        Ok(result)
    }
    pub fn request_limits(&self) -> RatsResult<BTreeMap<String, u64>> {
        let state = lock(&self.state)?;
        Ok(["describe_tools", "search_results", "task_events"]
            .into_iter()
            .map(|name| {
                (
                    name.into(),
                    state
                        .sessions
                        .values()
                        .map(|s| s.capabilities.limit(name))
                        .min()
                        .unwrap_or_else(|| Capabilities::default().limit(name))
                        .max(1),
                )
            })
            .collect())
    }
    pub fn loaded_definition_names(&self) -> RatsResult<BTreeMap<String, Vec<String>>> {
        let state = lock(&self.state)?;
        state
            .sessions
            .values()
            .map(|s| {
                Ok((
                    format!("{}.{}", s.descriptor.provider_id, s.descriptor.service_id),
                    lock(&s.data)?.definitions.keys().cloned().collect(),
                ))
            })
            .collect()
    }
    /// Independent generation/definition pair; never performs discovery or network I/O.
    pub fn tool_definitions_snapshot(&self) -> RatsResult<(u64, Vec<Value>)> {
        let state = lock(&self.state)?;
        Ok((state.generation, definitions(&state)?))
    }
    pub fn generation(&self) -> RatsResult<u64> {
        Ok(lock(&self.state)?.generation)
    }
    pub fn has_connected_services(&self) -> RatsResult<bool> {
        Ok(!lock(&self.state)?.sessions.is_empty())
    }
    pub fn catalog(&self, args: &Value, cancel: &impl Fn() -> bool) -> RatsResult<Value> {
        let before = self.loaded_definition_names()?;
        let service = text(&args["service_id"]);
        let provider = text(&args["provider_id"]);
        let limits = self.request_limits()?;
        let max = args["max_results"]
            .as_u64()
            .unwrap_or(5)
            .max(1)
            .min(limits["search_results"]) as usize;
        let mut result = match text(&args["operation"]) {
            "list" => {
                let rows = self
                    .compact_catalog()?
                    .into_iter()
                    .filter(|v| {
                        (service.is_empty() || v["serviceId"] == service)
                            && (provider.is_empty() || v["providerId"] == provider)
                    })
                    .collect::<Vec<_>>();
                json!({"count":rows.len(),"tools":rows.iter().take(max).cloned().collect::<Vec<_>>(),"truncated":rows.len()>max})
            }
            "search" => {
                let load = args["load"].as_bool().unwrap_or(false);
                let matches =
                    self.search(text(&args["query"]), max, service, provider, load, cancel)?;
                let mut payload = json!({"matches":matches});
                if load {
                    payload["loaded_for_next_step"] = json!(
                        matches
                            .iter()
                            .filter(|v| v["loaded"] == true)
                            .map(|v| text(&v["name"]))
                            .collect::<Vec<_>>()
                    );
                    payload["not_loaded"] = json!(
                        matches
                            .iter()
                            .filter(|v| v["loaded"] != true)
                            .map(|v| text(&v["name"]))
                            .collect::<Vec<_>>()
                    );
                } else {
                    payload["next_step"] = json!(
                        "Load exact native names with rats_catalog to make their schemas available on the next step."
                    );
                }
                payload
            }
            "load" => {
                let names = strings(&args["names"]);
                let definitions = self.describe(service, &names, provider, cancel)?;
                let loaded = definitions
                    .iter()
                    .map(|v| text(&v["name"]).to_string())
                    .collect::<Vec<_>>();
                json!({"loaded_for_next_step":loaded,"not_loaded":names.iter().filter(|n|!loaded.contains(n)).cloned().collect::<Vec<_>>(),"definitions":definitions})
            }
            _ => return Err(failure("invalid_catalog_operation")),
        };
        let after = self.loaded_definition_names()?;
        let mut evicted = BTreeSet::new();
        for (key, names) in before {
            for name in names {
                if !after.get(&key).is_some_and(|names| names.contains(&name)) {
                    evicted.insert(name);
                }
            }
        }
        if !evicted.is_empty() {
            result["evicted"] = json!(evicted);
        }
        Ok(result)
    }
    pub fn call_tool(
        &self,
        service: &str,
        name: &str,
        arguments: &Value,
        provider: &str,
        options: CallOptions,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        let started = Instant::now();
        let deadline = options.deadline_ms.map(Duration::from_millis);
        let caller_cancel = cancel;
        let bounded_cancel = || caller_cancel() || deadline.is_some_and(|d| started.elapsed() >= d);
        let cancel = &bounded_cancel;
        let result = (|| {
            check(cancel)?;
            let session = self.session(service, provider)?;
            if options
                .deadline_ms
                .is_some_and(|d| d > session.capabilities.limit("deadline_ms"))
            {
                return Err(failure("invalid_request_options"));
            }
            let _io = cancellable_lock(&session.io, cancel)?;
            self.require_current(&session)?;
            identity::process_matches(session.descriptor.pid, &session.descriptor.executable)?;
            let definition = lock(&session.data)?
                .definitions
                .get(name)
                .cloned()
                .ok_or_else(|| failure("tool_not_loaded"))?;
            if !permitted(&session, &definition) {
                return Err(failure("permission_denied"));
            }
            validate_tool_arguments(&definition, arguments)?;
            if options.dry_run
                && (definition["dry_run"] != true
                    || !session.capabilities.features.contains("tool.dry_run"))
            {
                return Err(failure("dry_run_unavailable"));
            }
            if options.deadline_ms.is_some()
                && !session.capabilities.features.contains("tool.deadline")
            {
                return Err(failure("deadline_unavailable"));
            }
            if !options.idempotency_key.is_empty()
                && !session.capabilities.features.contains("tool.idempotency")
            {
                return Err(failure("idempotency_unavailable"));
            }
            {
                let _state = lock(&self.state)?;
                touch(&mut *lock(&session.data)?, name);
            }
            let result = self.session_request(
                &session,
                "tool.call",
                json!({"name":name,"arguments":arguments,"dry_run":options.dry_run}),
                RequestOptions {
                    timeout: Some(Duration::from_secs(12)),
                    deadline_ms: deadline
                        .map(|d| d.saturating_sub(started.elapsed()).as_millis() as u64),
                    idempotency_key: &options.idempotency_key,
                    ..Default::default()
                },
                cancel,
            )?;
            if result["task"].is_object() {
                self.remember_task(&session, &result["task"], &result)?;
            }
            Ok(result)
        })();
        result.map_err(|error| {
            if error.code == "cancelled"
                && !caller_cancel()
                && deadline.is_some_and(|d| started.elapsed() >= d)
            {
                failure("deadline_exceeded")
            } else {
                error
            }
        })
    }
    pub(super) fn set_compact(data: &mut SessionData, value: &Value) {
        data.compact = compact_tools(value);
    }
    pub(super) fn store_bootstrap(data: &mut SessionData, definitions: &[Value]) {
        store(data, definitions, true);
    }
}
