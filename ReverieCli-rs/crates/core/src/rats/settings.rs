use super::*;
use regex::Regex;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSpec {
    pub schema: String,
    pub provider_id: String,
    pub product: String,
    pub label: String,
    pub service_kinds: Vec<String>,
    pub permission_classes: Vec<String>,
    pub tool_tags: Vec<String>,
    pub discovery_root: Vec<String>,
    pub executable_identity: String,
    pub executable_product_names: Vec<String>,
    pub executable_error: String,
}
impl ProviderSpec {
    pub fn engine() -> Self {
        Self {
            schema: "reverie.rats.custom-provider/1".into(),
            provider_id: "reverie.engine".into(),
            product: "Reverie Engine".into(),
            label: "Reverie Engine".into(),
            service_kinds: vec!["builtin".into()],
            permission_classes: PERMISSIONS.iter().map(|s| s.to_string()).collect(),
            tool_tags: vec!["reverie-engine".into()],
            discovery_root: vec!["ReverieLocal".into(), "RATS".into(), "Services".into()],
            executable_identity: "product_name".into(),
            executable_product_names: vec![
                "Reverie Engine".into(),
                "Reverie Engine (Console)".into(),
            ],
            executable_error: "Select an existing Reverie Engine executable.".into(),
        }
    }
    pub fn parse(value: &Value) -> RatsResult<Self> {
        let field = |camel: &str, snake: &str| {
            if value.get(camel).is_some() {
                &value[camel]
            } else {
                &value[snake]
            }
        };
        let id = text(field("providerId", "provider_id")).to_lowercase();
        if !Regex::new(r"^[a-z][a-z0-9]{1,31}(\.[a-z0-9][a-z0-9_-]{0,31}){1,3}$")
            .unwrap()
            .is_match(&id)
        {
            return Err(failure("invalid_provider_id"));
        }
        if id == "reverie.engine" {
            return Err(failure("reserved_provider_id"));
        }
        let product = text(&value["product"]);
        if product.is_empty() || product.chars().count() > 128 {
            return Err(failure("invalid_product"));
        }
        let mut label = text(&value["label"]).chars().take(64).collect::<String>();
        if label.is_empty() {
            label = product.chars().take(64).collect();
        }
        let list = |value: &Value| {
            if value.is_string() {
                vec![text(value).into()]
            } else {
                strings(value)
            }
        };
        let mut kinds = list(field("serviceKinds", "service_kinds"));
        kinds.iter_mut().for_each(|s| *s = s.to_lowercase());
        kinds.sort();
        kinds.dedup();
        if kinds.is_empty()
            || kinds.len() > 8
            || kinds
                .iter()
                .any(|s| !Regex::new(r"^[a-z][a-z0-9_-]{0,31}$").unwrap().is_match(s))
        {
            return Err(failure("invalid_service_kinds"));
        }
        let permissions = permission_request(field("permissionClasses", "permission_classes"));
        if permissions.is_empty() {
            return Err(failure("invalid_permission_classes"));
        }
        let tags = list(field("toolTags", "tool_tags"));
        if tags.len() > 8
            || tags.iter().any(|s| {
                !Regex::new(r"^[a-z0-9][a-z0-9_-]{0,31}$")
                    .unwrap()
                    .is_match(s)
            })
        {
            return Err(failure("invalid_tool_tags"));
        }
        let raw_root = field("discoveryRoot", "discovery_root");
        let root = if raw_root.is_null() || text(raw_root).is_empty() && raw_root.is_string() {
            vec!["ReverieLocal".into(), "RATS".into(), "Services".into()]
        } else if raw_root.is_string() {
            let s = text(raw_root);
            if s.starts_with(['/', '\\', '~']) || s.contains(':') {
                return Err(failure("invalid_discovery_root"));
            }
            s.split(['/', '\\'])
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        } else {
            strings(raw_root)
        };
        if root.is_empty()
            || root.len() > 8
            || root.iter().any(|s| {
                !Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,63}$")
                    .unwrap()
                    .is_match(s)
                    || s == "."
                    || s == ".."
            })
        {
            return Err(failure("invalid_discovery_root"));
        }
        let identity = text(field("executableIdentity", "executable_identity"))
            .to_lowercase()
            .replace('-', "_");
        let identity = if identity.is_empty() {
            "path".into()
        } else if identity == "productname" {
            "product_name".into()
        } else {
            identity
        };
        if !["path", "product_name"].contains(&identity.as_str()) {
            return Err(failure("invalid_executable_identity"));
        }
        let names = list(field("executableProductNames", "executable_product_names"))
            .into_iter()
            .filter(|s| s.chars().count() <= 128)
            .take(8)
            .collect::<Vec<_>>();
        if identity == "product_name" && names.is_empty() {
            return Err(failure("missing_executable_product_names"));
        }
        Ok(Self {
            schema: "reverie.rats.custom-provider/1".into(),
            provider_id: id,
            product: product.into(),
            label,
            service_kinds: kinds,
            permission_classes: permissions,
            tool_tags: tags,
            discovery_root: root,
            executable_identity: identity,
            executable_product_names: names,
            executable_error: text(field("executableError", "executable_error"))
                .chars()
                .take(240)
                .collect(),
        })
    }
    pub fn root(&self, executable: &Path) -> PathBuf {
        let mut root = executable.parent().unwrap_or(Path::new("")).to_path_buf();
        for segment in &self.discovery_root {
            root.push(segment);
        }
        root
    }
    pub fn executable(&self, path: &Path) -> RatsResult<PathBuf> {
        let mut path = absolute(path)?;
        if self.provider_id == "reverie.engine"
            && path
                .to_string_lossy()
                .to_lowercase()
                .ends_with(".terminal.exe")
            && identity::product_names(&path).contains(&"Reverie Engine Terminal".into())
        {
            let file = path.file_name().unwrap().to_string_lossy();
            let sibling = path.with_file_name(format!("{}.exe", &file[..file.len() - 13]));
            if identity::validate_executable(self, &sibling).is_ok() {
                path = absolute(&sibling)?;
            }
        }
        identity::validate_executable(self, &path)?;
        Ok(path)
    }
}
pub(super) fn permission_shape(value: &str) -> bool {
    Regex::new(r"^[a-z][a-z0-9_.-]{0,31}$")
        .unwrap()
        .is_match(value)
}
pub(super) fn permission_request(value: &Value) -> Vec<String> {
    let mut result = if value.is_string() {
        text(value)
            .split([',', ' '])
            .map(str::to_lowercase)
            .filter(|s| permission_shape(s))
            .collect::<Vec<_>>()
    } else {
        strings(value)
            .into_iter()
            .map(|s| s.to_lowercase())
            .filter(|s| permission_shape(s))
            .collect()
    };
    result.sort();
    result.dedup();
    result.truncate(32);
    result
}
pub(super) fn normalize_permissions(request: &[String], declared: &[String]) -> Vec<String> {
    let mut values = request
        .iter()
        .filter(|s| declared.contains(s))
        .cloned()
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    if values.is_empty() {
        values.push(if declared.iter().any(|s| s == "read") {
            "read".into()
        } else {
            declared.first().cloned().unwrap_or("read".into())
        });
    }
    values
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub schema_version: u64,
    pub discovery_roots: Vec<PathBuf>,
    pub enabled_providers: Vec<Value>,
    pub provider_permission_classes: BTreeMap<String, Vec<String>>,
    pub custom_providers: Vec<ProviderSpec>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: 4,
            discovery_roots: vec![],
            enabled_providers: vec![],
            provider_permission_classes: BTreeMap::new(),
            custom_providers: vec![],
        }
    }
}
impl Settings {
    pub fn registry(&self) -> BTreeMap<String, ProviderSpec> {
        let mut values = self
            .custom_providers
            .iter()
            .cloned()
            .map(|p| (p.provider_id.clone(), p))
            .collect::<BTreeMap<_, _>>();
        values.insert("reverie.engine".into(), ProviderSpec::engine());
        values
    }
    fn read(path: &Path) -> RatsResult<Self> {
        if !path.try_exists().map_err(|_| failure("settings_io"))? {
            return Ok(Self::default());
        }
        if fs::metadata(path)
            .map_err(|_| failure("settings_io"))?
            .len()
            > 1024 * 1024
        {
            return Err(failure("settings_too_large"));
        }
        let source: Value =
            serde_json::from_slice(&bounded_read(path, 1024 * 1024, "settings_io")?)
                .map_err(|_| failure("settings_corrupt"))?;
        if !source.is_object() {
            return Err(failure("settings_corrupt"));
        }
        if source
            .get("schemaVersion")
            .is_some_and(|v| v.as_u64().is_none())
            || [
                "customProviders",
                "discoveryRoots",
                "enabledProviders",
                "enabledEngines",
            ]
            .iter()
            .any(|field| source.get(*field).is_some_and(|v| !v.is_array()))
            || source
                .get("providerPermissionClasses")
                .is_some_and(|v| !v.is_object())
        {
            return Err(failure("settings_corrupt"));
        }
        for field in ["customProviders", "enabledProviders", "enabledEngines"] {
            if array(&source[field]).iter().any(|v| !v.is_object()) {
                return Err(failure("settings_corrupt"));
            }
        }
        if array(&source["discoveryRoots"])
            .iter()
            .any(|v| !v.is_string())
        {
            return Err(failure("settings_corrupt"));
        }
        if source["schemaVersion"].as_u64().is_some_and(|v| v > 4) {
            return Err(failure("settings_future_version"));
        }
        let mut settings = Self::default();
        for value in array(&source["customProviders"]) {
            let provider = ProviderSpec::parse(value)?;
            if settings.custom_providers.len() >= 16 {
                return Err(failure("too_many_custom_providers"));
            }
            if settings
                .custom_providers
                .iter()
                .any(|p| p.provider_id == provider.provider_id)
            {
                return Err(failure("duplicate_provider_id"));
            }
            settings.custom_providers.push(provider);
        }
        for root in strings(&source["discoveryRoots"]) {
            let path = PathBuf::from(root);
            if path.is_absolute()
                && !settings
                    .discovery_roots
                    .iter()
                    .any(|p| key(p) == key(&path))
            {
                settings.discovery_roots.push(path);
            }
        }
        let registry = settings.registry();
        let old = array(&source["enabledProviders"]);
        let legacy = old.is_empty();
        for value in if legacy {
            array(&source["enabledEngines"])
        } else {
            old
        } {
            let provider = if legacy {
                "reverie.engine"
            } else {
                text(&value["providerId"])
            };
            if let Some(spec) = registry.get(provider) {
                let path = PathBuf::from(text(&value["executable"]));
                if !path.is_absolute() {
                    return Err(failure("invalid_executable_path"));
                }
                let root = spec.root(&path);
                if !settings.discovery_roots.contains(&root) {
                    settings.discovery_roots.push(root.clone());
                }
                settings.enabled_providers.push(json!({"providerId":provider,"executable":path,"permissions":permission_request(&value["permissions"]),"discoveryRoot":root}));
            }
        }
        if let Some(map) = source["providerPermissionClasses"].as_object() {
            for (id, value) in map {
                if registry.contains_key(id) {
                    settings
                        .provider_permission_classes
                        .insert(id.clone(), permission_request(value));
                }
            }
        }
        Ok(settings)
    }
}
pub(super) fn atomic_write(
    path: &Path,
    bytes: &[u8],
    cancel: &impl Fn() -> bool,
) -> RatsResult<()> {
    use std::io::Write;
    let directory = path.parent().ok_or_else(|| failure("settings_io"))?;
    fs::create_dir_all(directory).map_err(|_| failure("settings_io"))?;
    let mut file =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| failure("settings_io"))?;
    file.write_all(bytes).map_err(|_| failure("settings_io"))?;
    file.as_file()
        .sync_all()
        .map_err(|_| failure("settings_io"))?;
    check(cancel)?;
    file.persist(path).map_err(|_| failure("settings_io"))?;
    Ok(())
}
impl RatsRuntime {
    pub(super) fn read_settings(&self) -> RatsResult<Settings> {
        Settings::read(&self.settings_path)
    }
    pub(super) fn save_settings(
        &self,
        settings: &Settings,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<()> {
        atomic_write(
            &self.settings_path,
            &serde_json::to_vec_pretty(settings).map_err(|_| failure("settings_encode"))?,
            cancel,
        )
    }
}
