use super::{storage::*, *};
use serde_json::json;

impl ViewManifest {
    pub fn model_reference(&self) -> Value {
        json!({"schema_version":self.schema_version,"view_id":self.view_id,"revision":self.revision,"title":self.title,"summary":self.summary,"mime_type":self.mime_type,"created_at":self.created_at,"replaces_view_id":self.replaces_view_id})
    }

    pub fn to_value(&self) -> Value {
        let mut result = Value::Object(self.extra.clone());
        for (name,value) in json!({"schema_version":self.schema_version,"view_id":self.view_id,"revision":self.revision,"session_id":self.session_id,"turn_id":self.turn_id,"tool_call_id":self.tool_call_id,"title":self.title,"summary":self.summary,"source":self.source,"mime_type":self.mime_type,"entry":self.entry,"sha256":self.sha256,"created_at":self.created_at,"replaces_view_id":self.replaces_view_id,"policy_id":self.policy_id,"callable_tools":self.callable_tools}).as_object().unwrap(){result[name]=value.clone();}
        if let Some(project) = &self.project_id {
            result["project_id"] = json!(project);
        }
        if let Some(run) = &self.run_id {
            result["run_id"] = json!(run);
        }
        result
    }

    fn from_value(value: Value) -> Result<Self> {
        let object = value
            .as_object()
            .ok_or("Stored view manifest must be an object.")?;
        let string = |name: &str| -> Result<String> {
            Ok(object
                .get(name)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("Stored view manifest is missing {name}."))?
                .into())
        };
        let optional = |name: &str| -> Result<Option<String>> {
            match object.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                _ => Err(format!("Invalid manifest {name}.").into()),
            }
        };
        let raw_tools = match object.get("callable_tools") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::String(name)) => vec![name.clone()],
            Some(Value::Array(items)) => items
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("Stored callable tools must be names.")
                })
                .collect::<std::result::Result<Vec<_>, _>>()?,
            _ => return Err("Invalid stored callable tools.".into()),
        };
        let source = object.get("source").cloned().unwrap_or_else(|| json!({}));
        if !source.is_object() {
            return Err("Invalid view source.".into());
        }
        let mut extra = object.clone();
        for name in [
            "schema_version",
            "view_id",
            "revision",
            "session_id",
            "turn_id",
            "tool_call_id",
            "title",
            "summary",
            "source",
            "mime_type",
            "entry",
            "sha256",
            "created_at",
            "replaces_view_id",
            "policy_id",
            "callable_tools",
            "project_id",
            "run_id",
        ] {
            extra.remove(name);
        }
        Ok(Self {
            schema_version: object["schema_version"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or("Invalid view schema.")?,
            view_id: string("view_id")?,
            revision: object["revision"]
                .as_u64()
                .ok_or("Invalid view revision.")?,
            session_id: string("session_id")?,
            turn_id: string("turn_id")?,
            tool_call_id: string("tool_call_id")?,
            title: string("title")?,
            summary: string("summary")?,
            source,
            mime_type: string("mime_type")?,
            entry: string("entry")?,
            sha256: string("sha256")?,
            created_at: string("created_at")?,
            replaces_view_id: optional("replaces_view_id")?,
            policy_id: object
                .get("policy_id")
                .and_then(Value::as_str)
                .unwrap_or(VIEW_POLICY_ID)
                .into(),
            callable_tools: tools(&raw_tools)?,
            project_id: optional("project_id")?,
            run_id: optional("run_id")?,
            extra,
        })
    }
}

impl ViewStore {
    pub(super) fn raw_manifest(
        &self,
        session: &str,
        view: &str,
        number: u64,
    ) -> Result<ViewManifest> {
        let path = revision_path(session, view, number)?.join("manifest.json");
        let payload = self
            .optional_json(&path, MAX_VIEW_CALL_BYTES)?
            .ok_or("View revision is not stored in this session.")?;
        let manifest = ViewManifest::from_value(payload)?;
        if manifest.schema_version != VIEW_SCHEMA_VERSION
            || manifest.policy_id != VIEW_POLICY_ID
            || manifest.session_id != session
            || manifest.view_id != view
            || manifest.revision != number
            || manifest
                .project_id
                .as_ref()
                .is_some_and(|project| project != &self.project_id)
        {
            return Err("Stored view schema, policy, project, session, or revision does not match its owner.".into());
        }
        text(
            &manifest.turn_id,
            "turn_id",
            MAX_VIEW_PROVENANCE_BYTES,
            false,
        )?;
        text(
            &manifest.tool_call_id,
            "tool_call_id",
            MAX_VIEW_PROVENANCE_BYTES,
            true,
        )?;
        text(&manifest.title, "title", MAX_VIEW_TITLE_BYTES, false)?;
        text(&manifest.summary, "summary", MAX_VIEW_SUMMARY_BYTES, false)?;
        if let Some(run) = &manifest.run_id {
            text(run, "run_id", MAX_VIEW_PROVENANCE_BYTES, false)?;
        }
        if manifest.entry != "index.html"
            || manifest.sha256.len() != 64
            || !manifest.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("Invalid stored view entry or content digest.".into());
        }
        if let Some(replaced) = &manifest.replaces_view_id {
            identifier(replaced)?;
        }
        Ok(manifest)
    }

    pub fn manifest(&self, session: &str, view: &str, number: Option<u64>) -> Result<ViewManifest> {
        let number = number.unwrap_or(self.visible_revision(session, view)?);
        if let Some(visible) = self.visibility(session)?
            && !visible
                .iter()
                .any(|(id, revision)| id == view && *revision == number)
        {
            return Err("View revision is hidden by session rewind.".into());
        }
        self.raw_manifest(session, view, number)
    }

    pub fn current_manifest(
        &self,
        session: &str,
        view: &str,
        number: Option<u64>,
    ) -> Result<ViewManifest> {
        let current = self.visible_revision(session, view)?;
        if number.is_some_and(|number| number != current) {
            return Err("View revision is stale; reload the current view.".into());
        }
        self.manifest(session, view, Some(current))
    }

    pub fn resolve_entry(
        &self,
        session: &str,
        view: &str,
        number: Option<u64>,
    ) -> Result<ResolvedView> {
        let manifest = self.manifest(session, view, number)?;
        let expected = if manifest.source["kind"] == "mcp" {
            crate::mcp_apps::MCP_APP_MIME
        } else {
            "text/html"
        };
        if manifest.mime_type != expected {
            return Err("Stored entry MIME is not supported by the offline profile.".into());
        }
        let relative = revision_path(session, view, manifest.revision)?;
        let directory = self.directory(&relative, false)?;
        validate_bundle(&directory)?;
        let bytes = read_bytes(&directory, Path::new("index.html"), MAX_VIEW_ENTRY_BYTES)?;
        std::str::from_utf8(&bytes)?;
        if digest(&bytes) != manifest.sha256 {
            return Err("Stored view failed its SHA256 integrity check.".into());
        }
        if expected == crate::mcp_apps::MCP_APP_MIME {
            let uri = manifest.source["resource_uri"]
                .as_str()
                .ok_or("MCP App resource binding is missing.")?;
            crate::mcp_apps::validate_ui_resource(
                &json!({"contents":[{"uri":uri,"mimeType":expected,"text":std::str::from_utf8(&bytes)?,"_meta":{"ui":manifest.source.get("requested_ui").cloned().unwrap_or_else(||json!({}))}}]}),
                uri,
                &manifest.source,
            )?;
            if manifest.source["content_hash"] != manifest.sha256 {
                return Err("MCP App resource content identity changed.".into());
            }
            if manifest
                .source
                .get("granted_csp")
                .is_some_and(|value| value != &json!({}))
                || manifest
                    .source
                    .get("granted_permissions")
                    .is_some_and(|value| value != &json!({}))
            {
                return Err("Stored MCP App permission grant exceeds the offline profile.".into());
            }
        }
        Ok(ResolvedView {
            entry_path: self.views_root.join(relative).join("index.html"),
            manifest,
        })
    }

    pub fn resolve_view(&self, session: &str, view: &str, number: Option<u64>) -> Result<Value> {
        let resolved = self.resolve_entry(session, view, number)?;
        let manifest = &resolved.manifest;
        Ok(
            json!({"view":{"schemaVersion":manifest.schema_version,"viewId":manifest.view_id,"revision":manifest.revision,"sessionId":manifest.session_id,"title":manifest.title,"summary":manifest.summary,"mimeType":manifest.mime_type,"policyId":manifest.policy_id,"createdAt":manifest.created_at,"replacesViewId":manifest.replaces_view_id,"state":self.read_state(session,view,Some(manifest.revision))?,"toolCalls":self.call_receipts(session,view,manifest.revision)?,"callableTools":manifest.callable_tools,"mcpApp":self.read_mcp_app(session,view,manifest.revision)?},"resolved":{"directory":resolved.entry_path.parent(),"entry":manifest.entry,"viewsRoot":self.views_root}}),
        )
    }

    fn new_manifest(
        &self,
        request: ViewRegistration<'_>,
        source: Value,
        mime: &str,
        bytes: &[u8],
    ) -> Result<ViewManifest> {
        let ViewRegistration {
            identity,
            title,
            summary,
            callable_tools,
        } = request;
        self.require_identity(identity)?;
        text(title, "title", MAX_VIEW_TITLE_BYTES, false)?;
        text(summary, "summary", MAX_VIEW_SUMMARY_BYTES, false)?;
        Ok(ViewManifest {
            schema_version: VIEW_SCHEMA_VERSION,
            view_id: format!("v{}", uuid::Uuid::new_v4().simple()),
            revision: 1,
            session_id: identity.session_id.clone(),
            turn_id: identity.turn_id.clone(),
            tool_call_id: identity.tool_call_id.clone(),
            title: title.into(),
            summary: summary.into(),
            source,
            mime_type: mime.into(),
            entry: "index.html".into(),
            sha256: digest(bytes),
            created_at: timestamp(),
            replaces_view_id: None,
            policy_id: VIEW_POLICY_ID.into(),
            callable_tools: tools(callable_tools)?,
            project_id: Some(self.project_id.clone()),
            run_id: Some(identity.run_id.clone()),
            extra: Map::new(),
        })
    }

    pub(super) fn commit(
        &self,
        manifest: &ViewManifest,
        bytes: &[u8],
        private: Option<&[u8]>,
    ) -> Result<()> {
        self.check_cancelled()?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest.to_value())?;
        if manifest_bytes.len() > MAX_VIEW_CALL_BYTES {
            return Err("View manifest exceeds its storage limit.".into());
        }
        let path = view_path(&manifest.session_id, &manifest.view_id)?;
        let directory = self.directory(&path, true)?;
        if directory
            .symlink_metadata(manifest.revision.to_string())
            .is_ok()
        {
            return Err("View revision is already committed.".into());
        }
        let temporary = format!(".tmp-{}", uuid::Uuid::new_v4().simple());
        directory.create_dir(&temporary)?;
        let staging = self.directory(&path.join(&temporary), false)?;
        let private_name = format!("{}-mcp-app.json", manifest.revision);
        if private.is_some() && directory.symlink_metadata(&private_name).is_ok() {
            directory.remove_dir_all(&temporary)?;
            return Err("View private revision data already exists; it was preserved.".into());
        }
        let mut private_published = false;
        let mut revision_published = false;
        let result = (|| {
            write_new_cancellable(&staging, Path::new("index.html"), bytes, &self.cancel)?;
            write_new_cancellable(
                &staging,
                Path::new("manifest.json"),
                &manifest_bytes,
                &self.cancel,
            )?;
            if let Some(private) = private {
                atomic_bytes_cancellable(
                    &directory,
                    Path::new(&private_name),
                    private,
                    &self.cancel,
                )?;
                private_published = true;
            }
            sync_directory(&staging)?;
            drop(staging);
            self.check_cancelled()?;
            directory.rename(&temporary, &directory, manifest.revision.to_string())?;
            revision_published = true;
            sync_directory(&directory)?;
            self.show_committed(manifest)
        })();
        if result.is_err() {
            let _ = directory.remove_dir_all(&temporary);
            if private_published && !revision_published {
                let _ = directory.remove_file(&private_name);
            }
        }
        result
    }

    pub fn register(&self, request: RegisterView<'_>) -> Result<ViewManifest> {
        self.check_cancelled()?;
        self.require_identity(request.identity)?;
        let execution_root = request.execution_root.canonicalize()?;
        let raw = if request.artifact_path.is_absolute() {
            request.artifact_path.to_owned()
        } else {
            execution_root.join(request.artifact_path)
        };
        let real = raw.canonicalize()?;
        let relative = real
            .strip_prefix(&execution_root)
            .map_err(|_| "View artifact resolves outside the execution root.")?;
        if !real
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| {
                value.eq_ignore_ascii_case("html") || value.eq_ignore_ascii_case("htm")
            })
        {
            return Err("View artifact must be an .html/.htm file.".into());
        }
        let root = Dir::open_ambient_dir(&execution_root, cap_std::ambient_authority())?;
        let parent = open_directory(&root, relative.parent().unwrap_or(Path::new("")), false)?;
        let bytes = read_bytes_cancellable(
            &parent,
            Path::new(
                relative
                    .file_name()
                    .ok_or("View artifact has no filename.")?,
            ),
            MAX_VIEW_ENTRY_BYTES,
            &self.cancel,
        )?;
        std::str::from_utf8(&bytes)?;
        let _lock = self.lock()?;
        let mut manifest = self.new_manifest(
            ViewRegistration {
                identity: request.identity,
                title: request.title,
                summary: request.summary,
                callable_tools: request.callable_tools,
            },
            json!({"kind":"generated"}),
            "text/html",
            &bytes,
        )?;
        if let Some(replaces) = request.replaces_view_id {
            self.current_manifest(&request.identity.session_id, replaces, None)?;
            manifest.view_id = replaces.into();
            manifest.revision = self
                .latest_revision(&request.identity.session_id, replaces)?
                .checked_add(1)
                .ok_or("View revision overflow.")?;
            revision(manifest.revision)?;
            manifest.replaces_view_id = Some(replaces.into());
        }
        self.commit(&manifest, &bytes, None)?;
        Ok(manifest)
    }

    pub fn register_mcp_app(
        &self,
        resource: &ValidatedUiResource,
        request: ViewRegistration<'_>,
        arguments: &Value,
        result: &Value,
    ) -> Result<ViewManifest> {
        self.check_cancelled()?;
        if !arguments.is_object() || !result.is_object() {
            return Err("MCP App hydration requires object arguments and result.".into());
        }
        let hydration =
            serde_json::to_vec(&json!({"toolInput":{"arguments":arguments},"toolResult":result}))?;
        if hydration.len() > 200 * 1024 {
            return Err("MCP App hydration exceeds the 200 KiB profile limit.".into());
        }
        let _lock = self.lock()?;
        let manifest = self.new_manifest(
            request,
            resource.source().clone(),
            crate::mcp_apps::MCP_APP_MIME,
            resource.html().as_bytes(),
        )?;
        self.commit(&manifest, resource.html().as_bytes(), Some(&hydration))?;
        Ok(manifest)
    }

    pub fn read_mcp_app(&self, session: &str, view: &str, number: u64) -> Result<Option<Value>> {
        let manifest = self.manifest(session, view, Some(number))?;
        if manifest.source["kind"] != "mcp" {
            return Ok(None);
        }
        let hydration = self
            .optional_json(
                &view_path(session, view)?.join(format!("{number}-mcp-app.json")),
                200 * 1024,
            )?
            .ok_or("MCP App hydration is missing.")?;
        if !hydration.is_object()
            || !hydration["toolInput"]["arguments"].is_object()
            || !hydration["toolResult"].is_object()
        {
            return Err("MCP App hydration is invalid.".into());
        }
        Ok(Some(hydration))
    }
}
