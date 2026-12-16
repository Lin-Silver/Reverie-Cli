use super::*;

const LIMITS: &[(&str, u64)] = &[
    ("request_bytes", 1048576),
    ("request_id_bytes", 128),
    ("idempotency_key_bytes", 128),
    ("client_name_bytes", 128),
    ("deadline_ms", 120000),
    ("idempotency_wait_ms", 15000),
    ("describe_tools", 16),
    ("search_results", 16),
    ("task_events", 64),
    ("concurrent_sessions", 1),
];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Capabilities {
    pub contract: String,
    pub roles: BTreeMap<String, String>,
    pub effects: BTreeMap<String, String>,
    pub auth: BTreeMap<String, String>,
    pub control_header: String,
    pub session_header: String,
    pub permissions: Vec<String>,
    pub permission_tool_counts: BTreeMap<String, u64>,
    pub features: BTreeSet<String>,
    pub constraints: BTreeSet<String>,
    pub limits: BTreeMap<String, u64>,
    pub errors: BTreeMap<String, Value>,
    pub error_default: Value,
    pub rejections: Vec<Value>,
}
impl Default for Capabilities {
    fn default() -> Self {
        Self {
            contract: String::new(),
            roles: BTreeMap::new(),
            effects: [("hello".into(), "none".into())].into(),
            auth: [
                ("hello".into(), "none".into()),
                ("session.open".into(), "control".into()),
            ]
            .into(),
            control_header: "X-Reverie-RATS-Control".into(),
            session_header: "X-Reverie-RTP-Session".into(),
            permissions: PERMISSIONS.iter().map(|s| s.to_string()).collect(),
            permission_tool_counts: BTreeMap::new(),
            features: [
                "catalog.progressive_disclosure",
                "catalog.search",
                "tool.dry_run",
                "tool.idempotency",
                "tool.deadline",
                "task.events",
                "task.cancel",
                "audit.sha256",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            constraints: ["single_active_session".into()].into(),
            limits: LIMITS.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            errors: BTreeMap::new(),
            error_default: json!({"status":400,"retryable":false,"retry":"never","category":"request"}),
            rejections: vec![],
        }
    }
}
fn header(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+.^_`|~-".contains(&b))
}
impl Capabilities {
    pub fn parse(hello: &Value) -> Self {
        let mut c = Self::default();
        if let Some(name) = hello["session_open_operation"].as_str()
            && !name.is_empty()
        {
            c.roles.insert("session.open".into(), name.into());
        }
        for name in strings(&hello["task_operations"]) {
            if name.starts_with("task.") {
                c.roles.insert(name.clone(), name);
            }
        }
        for (key, slot) in [
            ("control_header", &mut c.control_header),
            ("session_header", &mut c.session_header),
        ] {
            let name = text(&hello[key]);
            if header(name) {
                *slot = name.into();
            }
        }
        let value = &hello["capabilities"];
        if value["contract"] != "reverie.rtp.capabilities/1" || value["protocol"] != PROTOCOL {
            c.rejections
                .push(json!({"field":"capabilities","reason":"absent_or_unsupported_contract"}));
            return c;
        }
        c.contract = "reverie.rtp.capabilities/1".into();
        c.roles.clear();
        c.effects.clear();
        c.auth.clear();
        if let Some(map) = value["roles"].as_object() {
            for (role, name) in map {
                if !role.is_empty() && !text(name).is_empty() {
                    c.roles.insert(role.clone(), text(name).into());
                }
            }
        } else {
            c.rejections
                .push(json!({"field":"roles","reason":"not_a_mapping"}));
        }
        for row in array(&value["operations"]) {
            let role = text(&row["role"]);
            let operation = text(&row["operation"]);
            let auth = text(&row["auth"]);
            if role.is_empty()
                || operation.is_empty()
                || !["none", "control", "session"].contains(&auth)
            {
                c.rejections
                    .push(json!({"field":"operations","reason":"invalid_row"}));
                continue;
            }
            if c.roles.get(role).is_some_and(|mapped| mapped != operation) {
                c.rejections
                    .push(json!({"field":"operations","reason":"role_disagreement"}));
            }
            c.roles.entry(role.into()).or_insert(operation.into());
            c.auth.insert(role.into(), auth.into());
            let effects = text(&row["effects"]);
            if ["none", "idempotent", "mutating"].contains(&effects) {
                c.effects.insert(role.into(), effects.into());
            } else if !effects.is_empty() {
                c.rejections
                    .push(json!({"field":"operations.effects","reason":"unknown_effects"}));
            }
        }
        for (field, slot) in [
            ("control", &mut c.control_header),
            ("session", &mut c.session_header),
        ] {
            let name = text(&value["auth_headers"][field]);
            if header(name) {
                *slot = name.into();
            } else {
                c.rejections.push(
                    json!({"field":format!("auth_headers.{field}"),"reason":"invalid_header"}),
                );
            }
        }
        let mut permissions = Vec::new();
        for entry in array(&value["permissions"]) {
            let name = if entry.is_string() {
                text(entry)
            } else {
                text(&entry["name"])
            }
            .to_lowercase();
            if settings::permission_shape(&name) {
                permissions.push(name.clone());
                if let Some(count) = entry["tool_count"].as_u64() {
                    c.permission_tool_counts.insert(name, count);
                }
            }
        }
        if !permissions.is_empty() {
            permissions.sort();
            permissions.dedup();
            c.permissions = permissions;
        }
        let features = strings(&value["features"]);
        if !features.is_empty() {
            c.features = features.into_iter().collect();
        }
        c.constraints = strings(&value["constraints"]).into_iter().collect();
        if let Some(limits) = value["limits"].as_object() {
            for (name, value) in limits {
                if let Some(n) = value.as_u64().filter(|n| *n > 0) {
                    c.limits.insert(name.clone(), n);
                } else {
                    c.rejections
                        .push(json!({"field":format!("limits.{name}"),"reason":"invalid_limit"}));
                }
            }
        }
        if let Some(default) = value["errors"]["default"].as_object() {
            for (name, value) in default {
                c.error_default[name] = value.clone();
            }
        }
        for error in array(&value["errors"]["codes"]) {
            if !text(&error["code"]).is_empty()
                && error["status"].as_i64().is_some()
                && error["retryable"].is_boolean()
                && !c.errors.contains_key(text(&error["code"]))
            {
                let mut record = c.error_default.clone();
                if let Some(map) = error.as_object() {
                    for (name, value) in map {
                        record[name] = value.clone();
                    }
                }
                c.errors.insert(text(&error["code"]).into(), record);
            } else {
                c.rejections
                    .push(json!({"field":"errors.codes","reason":"invalid_row"}));
            }
        }
        c
    }
    pub fn operation<'a>(&'a self, role: &'a str) -> &'a str {
        if role == "hello" {
            "hello"
        } else {
            self.roles.get(role).map(String::as_str).unwrap_or(role)
        }
    }
    pub fn limit(&self, name: &str) -> u64 {
        self.limits
            .get(name)
            .copied()
            .or_else(|| LIMITS.iter().find(|(k, _)| *k == name).map(|(_, n)| *n))
            .unwrap_or(0)
    }
    pub fn effects(&self, role: &str) -> &str {
        self.effects
            .get(role)
            .map(String::as_str)
            .unwrap_or("mutating")
    }
    pub fn may_retry(&self, role: &str, error: &RatsError) -> bool {
        if [
            "transport_error",
            "response_too_large",
            "malformed_response",
            "result_hash_missing",
            "result_hash_mismatch",
            "response_id_missing",
            "response_id_mismatch",
        ]
        .contains(&error.code.as_str())
        {
            return ["none", "idempotent"].contains(&self.effects(role));
        }
        let (retryable, retry) = if !error.retry.is_empty() {
            (error.retryable, error.retry.as_str())
        } else {
            let row = self.errors.get(&error.code).unwrap_or(&self.error_default);
            (
                row["retryable"].as_bool().unwrap_or(false),
                text(&row["retry"]),
            )
        };
        retryable
            && match retry {
                "safe" => true,
                "unsafe" => ["none", "idempotent"].contains(&self.effects(role)),
                _ => false,
            }
    }
}
