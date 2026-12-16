use super::*;
use wire::RequestOptions;

pub(super) fn descriptor(
    value: &Value,
    path: &Path,
    registry: &BTreeMap<String, ProviderSpec>,
) -> RatsResult<Descriptor> {
    if value["schema"] != "reverie.rats.discovery/1" {
        return Err(failure("unsupported_discovery_schema"));
    }
    if value["protocol"] != PROTOCOL {
        return Err(failure("unsupported_protocol"));
    }
    let id = text(&value["provider_id"]);
    let provider = registry
        .get(id)
        .ok_or_else(|| failure("unsupported_provider"))?;
    let kind = text(&value["service_kind"]);
    if !provider.service_kinds.iter().any(|k| k == kind) {
        return Err(failure("unsupported_service_kind"));
    }
    if value["product"] != provider.product {
        return Err(failure("provider_product_mismatch"));
    }
    if value["bind_address"] != "127.0.0.1" {
        return Err(failure("non_loopback_endpoint"));
    }
    let service = text(&value["service_id"]);
    if !regex::Regex::new(r"^rats-[1-9][0-9]*-[a-z0-9]+$")
        .unwrap()
        .is_match(service)
    {
        return Err(failure("invalid_service_id"));
    }
    let executable = provider.executable(Path::new(text(&value["executable"])))?;
    let pid = value["pid"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| failure("invalid_process_id"))?;
    let port = value["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| failure("invalid_endpoint"))?;
    let endpoint = format!("http://127.0.0.1:{port}/rtp");
    if value["endpoint"] != endpoint {
        return Err(failure("invalid_endpoint"));
    }
    let token = text(&value["control_token"]);
    if !valid_token(token) {
        return Err(failure("invalid_control_token"));
    }
    identity::provider_process_matches(provider, pid, &executable)?;
    let path = absolute(path)?;
    if key(path.parent().unwrap_or(Path::new(""))) != key(&absolute(&provider.root(&executable))?) {
        return Err(failure("descriptor_outside_provider_root"));
    }
    Ok(Descriptor {
        service_id: service.into(),
        provider_id: id.into(),
        service_kind: kind.into(),
        product: provider.product.clone(),
        product_version: text(&value["product_version"]).into(),
        executable,
        pid,
        port,
        endpoint,
        descriptor_path: path,
        catalog_revision: text(&value["catalog_revision"]).into(),
        native_tool_count: value["native_tool_count"].as_u64().unwrap_or(0),
        started_utc: text(&value["started_utc"]).into(),
        control_token: token.into(),
    })
}
fn valid_token(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl RatsRuntime {
    fn close(&self, session: &Arc<Session>) {
        if identity::process_matches(session.descriptor.pid, &session.descriptor.executable)
            .is_err()
        {
            return;
        }
        if let Ok(_io) = session.io.lock() {
            let _ = self.request(
                &session.descriptor,
                "session.close",
                json!({}),
                &session.capabilities,
                RequestOptions {
                    token: &session.token,
                    timeout: Some(Duration::from_millis(750)),
                    one_attempt: true,
                    ..Default::default()
                },
                &|| false,
            );
        }
    }
    fn detach(&self, key: &SessionKey) -> RatsResult<Option<Arc<Session>>> {
        let mut state = lock(&self.state)?;
        let session = state.sessions.remove(key);
        if let Some(s) = &session {
            s.cancelled.store(true, Ordering::Release);
        }
        state
            .tasks
            .retain(|(provider, service, _), _| provider != &key.0 || service != &key.1);
        catalog::update_generation_locked(&mut state)?;
        Ok(session)
    }
    fn connect_session(
        &self,
        d: &Descriptor,
        permissions: Vec<String>,
        capabilities: Capabilities,
        tags: Vec<String>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Arc<Session>> {
        identity::process_matches(d.pid, &d.executable)?;
        let opened = self.request(
            d,
            "session.open",
            json!({"client":"reverie-cli","permissions":permissions}),
            &capabilities,
            RequestOptions {
                token: &d.control_token,
                control: true,
                ..Default::default()
            },
            cancel,
        )?;
        let token = text(&opened["session_token"]);
        if !valid_token(token) {
            return Err(failure("invalid_session_token"));
        }
        let session = Arc::new(Session {
            descriptor: d.clone(),
            token: token.into(),
            permissions,
            capabilities,
            provider_tags: tags,
            io: Mutex::new(()),
            data: Mutex::new(SessionData::default()),
            cancelled: AtomicBool::new(false),
        });
        let initialize = (|| {
            let index = self.request(
                d,
                "catalog.index",
                json!({}),
                &session.capabilities,
                RequestOptions {
                    token: &session.token,
                    ..Default::default()
                },
                cancel,
            )?;
            Self::set_compact(&mut *lock(&session.data)?, &index["tools"]);
            let requested = if opened["bootstrap_tools"].is_array() {
                strings(&opened["bootstrap_tools"])
            } else {
                BOOTSTRAP.iter().map(|s| s.to_string()).collect()
            };
            let wanted = {
                let data = lock(&session.data)?;
                requested
                    .into_iter()
                    .filter(|n| {
                        data.compact
                            .iter()
                            .any(|t| t["name"] == *n && t["schema"].is_string())
                    })
                    .take(LOADED_LIMIT)
                    .collect::<Vec<_>>()
            };
            for chunk in wanted.chunks(
                (session.capabilities.limit("describe_tools") as usize).clamp(1, LOADED_LIMIT),
            ) {
                let definitions = self.fetch_descriptions(&session, chunk, cancel)?;
                Self::store_bootstrap(&mut *lock(&session.data)?, &definitions);
            }
            check(cancel)?;
            Ok(())
        })();
        if let Err(error) = initialize {
            self.close(&session);
            return Err(error);
        }
        Ok(session)
    }
    pub fn refresh(&self, cancel: &impl Fn() -> bool) -> RatsResult<Value> {
        let _lifecycle = cancellable_lock(&self.lifecycle, cancel)?;
        self.refresh_locked(cancel)
    }
    fn refresh_locked(&self, cancel: &impl Fn() -> bool) -> RatsResult<Value> {
        self.ensure_open()?;
        let started = Instant::now();
        let mut settings = self.read_settings()?;
        let registry = settings.registry();
        let mut roots = settings.discovery_roots.clone();
        if let Some(value) = std::env::var_os("REVERIE_RATS_DISCOVERY_ROOTS") {
            for path in std::env::split_paths(&value) {
                if path.is_absolute() && !roots.iter().any(|p| key(p) == key(&path)) {
                    roots.push(path);
                }
            }
        }
        let mut descriptors = BTreeMap::new();
        let mut duplicates = BTreeSet::new();
        let mut rejected = 0;
        for root in &roots {
            check(cancel)?;
            let Ok(entries) = fs::read_dir(root) else {
                self.diagnostic(
                    "discovery.root_missing",
                    "",
                    "",
                    "",
                    "directory_not_found",
                    Duration::ZERO,
                );
                continue;
            };
            for entry in entries {
                check(cancel)?;
                let entry = entry.map_err(|_| failure("discovery_io"))?;
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("rats-") || !name.ends_with(".json") || !path.is_file() {
                    continue;
                }
                let parsed = (|| {
                    let bytes = bounded_read(&path, 128 * 1024, "descriptor_unreadable")?;
                    let value: Value = serde_json::from_slice(&bytes)
                        .map_err(|_| failure("descriptor_unreadable"))?;
                    descriptor(&value, &path, &registry)
                })();
                match parsed {
                    Ok(d) => {
                        let k = (d.provider_id.clone(), d.service_id.clone());
                        if duplicates.contains(&k) {
                            rejected += 1;
                        } else {
                            match descriptors.entry(k.clone()) {
                                std::collections::btree_map::Entry::Vacant(entry) => {
                                    entry.insert(d);
                                }
                                std::collections::btree_map::Entry::Occupied(entry) => {
                                    entry.remove();
                                    duplicates.insert(k);
                                    rejected += 2;
                                }
                            }
                        }
                    }
                    Err(error) => {
                        rejected += 1;
                        self.diagnostic(
                            "discovery.rejected",
                            "",
                            "",
                            "",
                            &error.code,
                            Duration::ZERO,
                        );
                    }
                }
            }
        }
        let mut services = Vec::new();
        let mut current = BTreeSet::new();
        for (k, d) in descriptors {
            check(cancel)?;
            let probe = Instant::now();
            let hello = match self.request(
                &d,
                "hello",
                json!({}),
                &Capabilities::default(),
                RequestOptions {
                    timeout: Some(Duration::from_millis(350)),
                    one_attempt: true,
                    ..Default::default()
                },
                cancel,
            ) {
                Ok(v) => v,
                Err(e) => {
                    if e.code == "cancelled" {
                        return Err(e);
                    }
                    continue;
                }
            };
            let expected = [
                ("service_id", d.service_id.as_str()),
                ("provider_id", d.provider_id.as_str()),
                ("service_kind", d.service_kind.as_str()),
                ("product", d.product.as_str()),
                ("protocol", PROTOCOL),
            ];
            if expected
                .iter()
                .any(|(field, value)| text(&hello[*field]) != *value)
            {
                self.diagnostic(
                    "provider.rejected",
                    &d.provider_id,
                    &d.service_id,
                    "hello",
                    "hello_identity_mismatch",
                    probe.elapsed(),
                );
                continue;
            }
            if let Err(error) = identity::process_matches(d.pid, &d.executable) {
                self.diagnostic(
                    "provider.rejected",
                    &d.provider_id,
                    &d.service_id,
                    "hello",
                    &error.code,
                    probe.elapsed(),
                );
                continue;
            }
            let capabilities = Capabilities::parse(&hello);
            for rejection in &capabilities.rejections {
                self.diagnostic(
                    "provider.contract",
                    &d.provider_id,
                    &d.service_id,
                    "hello",
                    text(&rejection["reason"]),
                    Duration::ZERO,
                );
            }
            settings
                .provider_permission_classes
                .insert(d.provider_id.clone(), capabilities.permissions.clone());
            let selection = settings.enabled_providers.iter().find(|v| {
                v["providerId"] == d.provider_id
                    && key(Path::new(text(&v["executable"]))) == key(&d.executable)
            });
            let requested = selection
                .map(|v| strings(&v["permissions"]))
                .unwrap_or_default();
            let permissions =
                settings::normalize_permissions(&requested, &capabilities.permissions);
            let mut session = lock(&self.state)?.sessions.get(&k).cloned();
            let remove = selection.is_none()
                || session.as_ref().is_some_and(|s| {
                    s.descriptor.pid != d.pid
                        || s.descriptor.port != d.port
                        || s.descriptor.control_token != d.control_token
                        || s.descriptor.catalog_revision != d.catalog_revision
                        || key(&s.descriptor.executable) != key(&d.executable)
                        || s.permissions != permissions
                        || s.capabilities != capabilities
                });
            if remove {
                if let Some(old) = self.detach(&k)? {
                    self.close(&old);
                }
                session = None;
            }
            let mut error = String::new();
            if selection.is_some() {
                if let Some(existing) = session.as_ref() {
                    let io = cancellable_lock(&existing.io, cancel)?;
                    let status = self.session_request(
                        existing,
                        "status",
                        json!({}),
                        RequestOptions {
                            one_attempt: true,
                            ..Default::default()
                        },
                        cancel,
                    );
                    drop(io);
                    if let Err(e) = status {
                        if e.code == "cancelled" {
                            return Err(e);
                        }
                        if let Some(old) = self.detach(&k)? {
                            self.close(&old);
                        }
                        session = None;
                    }
                }
                if session.is_none() {
                    match self.connect_session(
                        &d,
                        permissions.clone(),
                        capabilities.clone(),
                        registry[&d.provider_id].tool_tags.clone(),
                        cancel,
                    ) {
                        Ok(opened) => {
                            let mut state = lock(&self.state)?;
                            if !state.closed && !cancel() {
                                state.sessions.insert(k.clone(), opened.clone());
                                catalog::update_generation_locked(&mut state)?;
                                session = Some(opened);
                            } else {
                                drop(state);
                                self.close(&opened);
                                check(cancel)?;
                                return Err(failure("runtime_closed"));
                            }
                        }
                        Err(e) => {
                            if e.code == "cancelled" {
                                return Err(e);
                            }
                            error = e.code;
                        }
                    }
                }
            }
            let (compact, loaded) = if let Some(s) = session.as_ref() {
                let data = lock(&s.data)?;
                (
                    data.compact.clone(),
                    data.definitions.keys().cloned().collect::<Vec<_>>(),
                )
            } else {
                (vec![], vec![])
            };
            services.push(json!({"serviceId":d.service_id,"providerId":d.provider_id,"serviceKind":d.service_kind,"product":d.product,"productVersion":d.product_version,"executable":d.executable,"pid":d.pid,"endpoint":d.endpoint,"protocol":PROTOCOL,"descriptorPath":d.descriptor_path,"catalogRevision":d.catalog_revision,"nativeToolCount":d.native_tool_count,"startedUtc":d.started_utc,"probeLatencyMs":probe.elapsed().as_millis()as u64,"enabled":selection.is_some(),"connection":if session.is_some(){"connected"}else{"available"},"sessionActive":session.is_some(),"permissions":permissions,"contract":capabilities.contract,"declaredPermissions":capabilities.permissions,"permissionToolCounts":capabilities.permission_tool_counts,"features":capabilities.features,"constraints":capabilities.constraints,"limits":capabilities.limits,"tools":compact,"loadedToolNames":loaded,"error":error}));
            current.insert(k);
        }
        let stale = lock(&self.state)?
            .sessions
            .keys()
            .filter(|k| !current.contains(*k))
            .cloned()
            .collect::<Vec<_>>();
        for k in stale {
            if let Some(session) = self.detach(&k)? {
                self.close(&session);
            }
        }
        if self.settings_path.exists() {
            self.save_settings(&settings, cancel)?;
        }
        let supported=registry.iter().map(|(id,p)|json!({"providerId":id,"product":p.product,"serviceKind":p.service_kinds.first().cloned().unwrap_or_default(),"serviceKinds":p.service_kinds,"label":p.label,"permissions":settings.provider_permission_classes.get(id).unwrap_or(&p.permission_classes),"toolTags":p.tool_tags,"custom":id!="reverie.engine"})).collect::<Vec<_>>();
        let snapshot = json!({"protocol":PROTOCOL,"stateVersion":STATE_VERSION,"settingsVersion":SETTINGS_VERSION,"statePath":self.settings_path,"diagnosticsPath":self.diagnostics_path,"discoveryRoots":roots,"configuredDiscoveryRoots":settings.discovery_roots,"enabledProviders":settings.enabled_providers,"enabledEngines":settings.enabled_providers.iter().filter(|v|v["providerId"]=="reverie.engine").map(|v|json!({"executable":v["executable"],"permissions":v["permissions"]})).collect::<Vec<_>>(),"supportedProviders":supported,"customProviders":settings.custom_providers,"customProviderSchema":"reverie.rats.custom-provider/1","customProviderLimit":16,"services":services,"scanDurationMs":started.elapsed().as_millis()as u64,"rejectedDescriptorCount":rejected,"updatedAt":timestamp(),"identityPolicy":"native_process_image_fail_closed"});
        lock(&self.state)?.last_state = Some(snapshot);
        self.state_cached()
    }
    pub fn state(&self, cancel: &impl Fn() -> bool) -> RatsResult<Value> {
        check(cancel)?;
        if lock(&self.state)?.last_state.is_none() {
            self.refresh(cancel)
        } else {
            self.state_cached()
        }
    }
    /// Returns a cached view even before the first scan. Never probes a service.
    pub fn state_cached(&self) -> RatsResult<Value> {
        let state = lock(&self.state)?;
        let mut snapshot=state.last_state.clone().unwrap_or_else(||{
            let provider=ProviderSpec::engine();
            json!({"protocol":PROTOCOL,"stateVersion":STATE_VERSION,"settingsVersion":SETTINGS_VERSION,"statePath":self.settings_path,"diagnosticsPath":self.diagnostics_path,"discoveryRoots":[],"configuredDiscoveryRoots":[],"enabledProviders":[],"enabledEngines":[],"supportedProviders":[{"providerId":provider.provider_id,"product":provider.product,"label":provider.label,"serviceKind":"builtin","serviceKinds":provider.service_kinds,"permissions":provider.permission_classes,"toolTags":provider.tool_tags,"custom":false}],"customProviders":[],"customProviderSchema":"reverie.rats.custom-provider/1","customProviderLimit":16,"services":[],"scanDurationMs":0,"rejectedDescriptorCount":0,"updatedAt":"","appRoot":self.app_root,"cached":true})
        });
        if let Some(services) = snapshot["services"].as_array_mut() {
            for service in services {
                let k = (
                    text(&service["providerId"]).into(),
                    text(&service["serviceId"]).into(),
                );
                let session = state.sessions.get(&k);
                service["sessionActive"] = json!(session.is_some());
                if let Some(s) = session {
                    service["loadedToolNames"] = json!(
                        lock(&s.data)?
                            .definitions
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                    );
                } else {
                    service["loadedToolNames"] = json!([]);
                    service["connection"] = json!("available");
                }
            }
        }
        snapshot["generation"] = json!(state.generation);
        snapshot["closed"] = json!(state.closed);
        snapshot["diagnostics"] = json!(lock(&self.diagnostics)?.clone());
        Ok(snapshot)
    }
    pub fn register_provider(
        &self,
        id: &str,
        executable: &Path,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        let _life = cancellable_lock(&self.lifecycle, cancel)?;
        self.ensure_open()?;
        let mut settings = self.read_settings()?;
        let registry = settings.registry();
        let provider = registry
            .get(id)
            .ok_or_else(|| failure("unsupported_provider"))?;
        let path = provider.executable(executable)?;
        let root = provider.root(&path);
        if !settings
            .discovery_roots
            .iter()
            .any(|p| key(p) == key(&root))
        {
            settings.discovery_roots.push(root);
        }
        self.save_settings(&settings, cancel)?;
        self.refresh_locked(cancel)
    }
    pub fn set_provider_enabled(
        &self,
        id: &str,
        executable: &Path,
        enabled: bool,
        permissions: &Value,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        let _life = cancellable_lock(&self.lifecycle, cancel)?;
        self.ensure_open()?;
        let mut settings = self.read_settings()?;
        let registry = settings.registry();
        let provider = registry
            .get(id)
            .ok_or_else(|| failure("unsupported_provider"))?;
        let path = if enabled {
            provider.executable(executable)?
        } else {
            provider
                .executable(executable)
                .or_else(|_| absolute(executable))?
        };
        settings.enabled_providers.retain(|v| {
            v["providerId"] != id || key(Path::new(text(&v["executable"]))) != key(&path)
        });
        if enabled {
            let root = provider.root(&path);
            if !settings
                .discovery_roots
                .iter()
                .any(|p| key(p) == key(&root))
            {
                settings.discovery_roots.push(root.clone());
            }
            settings.enabled_providers.push(json!({"providerId":id,"executable":path,"permissions":settings::permission_request(permissions),"discoveryRoot":root}));
        }
        self.save_settings(&settings, cancel)?;
        self.refresh_locked(cancel)
    }
    pub fn define_custom_provider(
        &self,
        value: &Value,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        let provider = ProviderSpec::parse(value)?;
        let _life = cancellable_lock(&self.lifecycle, cancel)?;
        self.ensure_open()?;
        let mut settings = self.read_settings()?;
        if settings
            .custom_providers
            .iter()
            .any(|p| p.provider_id == provider.provider_id)
        {
            return Err(failure("duplicate_provider_id"));
        }
        if settings.custom_providers.len() >= 16 {
            return Err(failure("too_many_custom_providers"));
        }
        settings.custom_providers.push(provider);
        self.save_settings(&settings, cancel)?;
        self.refresh_locked(cancel)
    }
    pub fn remove_custom_provider(
        &self,
        id: &str,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        if id == "reverie.engine" {
            return Err(failure("reserved_provider_id"));
        }
        let _life = cancellable_lock(&self.lifecycle, cancel)?;
        self.ensure_open()?;
        let mut settings = self.read_settings()?;
        let orphaned = settings
            .enabled_providers
            .iter()
            .filter(|v| v["providerId"] == id)
            .map(|v| key(Path::new(text(&v["discoveryRoot"]))))
            .collect::<BTreeSet<_>>();
        settings.custom_providers.retain(|p| p.provider_id != id);
        settings.enabled_providers.retain(|v| v["providerId"] != id);
        let justified = settings
            .enabled_providers
            .iter()
            .map(|v| key(Path::new(text(&v["discoveryRoot"]))))
            .collect::<BTreeSet<_>>();
        settings
            .discovery_roots
            .retain(|p| !orphaned.contains(&key(p)) || justified.contains(&key(p)));
        settings.provider_permission_classes.remove(id);
        self.save_settings(&settings, cancel)?;
        self.refresh_locked(cancel)
    }
    pub fn remove_root(&self, root: &Path, cancel: &impl Fn() -> bool) -> RatsResult<Value> {
        let root = absolute(root)?;
        let _life = cancellable_lock(&self.lifecycle, cancel)?;
        self.ensure_open()?;
        let mut settings = self.read_settings()?;
        settings.discovery_roots.retain(|p| key(p) != key(&root));
        settings
            .enabled_providers
            .retain(|v| key(Path::new(text(&v["discoveryRoot"]))) != key(&root));
        self.save_settings(&settings, cancel)?;
        self.refresh_locked(cancel)
    }
    pub fn shutdown(&self) -> RatsResult<()> {
        let _life = lock(&self.lifecycle)?;
        let sessions = {
            let mut state = lock(&self.state)?;
            if state.closed {
                return Ok(());
            }
            state.closed = true;
            state.tasks.clear();
            let sessions = std::mem::take(&mut state.sessions)
                .into_values()
                .collect::<Vec<_>>();
            for s in &sessions {
                s.cancelled.store(true, Ordering::Release);
            }
            catalog::update_generation_locked(&mut state)?;
            sessions
        };
        for session in sessions {
            self.close(&session);
        }
        Ok(())
    }
}
