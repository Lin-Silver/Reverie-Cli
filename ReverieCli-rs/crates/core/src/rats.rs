//! Executable-local RATS client. RTP hashes detect consistency; identity is checked separately.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[path = "rats/catalog.rs"]
mod catalog;
#[path = "rats/contract.rs"]
mod contract;
#[path = "rats/identity.rs"]
mod identity;
#[path = "rats/runtime.rs"]
mod runtime;
#[path = "rats/settings.rs"]
mod settings;
#[path = "rats/tasks.rs"]
mod tasks;
#[path = "rats/wire.rs"]
mod wire;
pub use contract::Capabilities;
pub use settings::ProviderSpec;
#[cfg(test)]
pub use settings::Settings;
#[cfg(test)]
#[path = "rats/tests.rs"]
mod tests;

pub const PROTOCOL: &str = "reverie.rtp/1";
pub const SETTINGS_VERSION: u64 = 4;
pub const STATE_VERSION: u64 = 2;
pub const LOADED_LIMIT: usize = 32;
pub const PERMISSIONS: &[&str] = &["read", "project", "edit", "asset", "ai", "run", "build"];
pub const BOOTSTRAP: &[&str] = &["ping", "version", "get_status", "project.status"];
pub type RatsResult<T> = std::result::Result<T, RatsError>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RatsError {
    pub message: Box<str>,
    pub code: String,
    pub status: u16,
    pub audit_id: Box<str>,
    pub result_sha256: String,
    pub retryable: bool,
    pub retry: String,
    pub attempts: usize,
}
impl std::fmt::Display for RatsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}
impl std::error::Error for RatsError {}
impl RatsError {
    fn new(code: &str, message: &str) -> Self {
        Self {
            message: message.into(),
            code: code.into(),
            status: 0,
            audit_id: "".into(),
            result_sha256: String::new(),
            retryable: false,
            retry: String::new(),
            attempts: 1,
        }
    }
}
fn failure(code: &str) -> RatsError {
    RatsError::new(
        code,
        match code {
            "cancelled" => {
                "RATS operation cancelled; an interrupted remote mutation may have an unknown outcome."
            }
            "identity_unavailable" => {
                "Native executable/process identity could not be verified; registration was retained and no session was enabled."
            }
            "session_unavailable" => {
                "Enable the exact RATS provider service before using native tools."
            }
            _ => "RATS rejected the operation; inspect its sanitized diagnostic code.",
        },
    )
}
fn check(cancel: &impl Fn() -> bool) -> RatsResult<()> {
    if cancel() {
        Err(failure("cancelled"))
    } else {
        Ok(())
    }
}
fn lock<T>(mutex: &Mutex<T>) -> RatsResult<MutexGuard<'_, T>> {
    mutex.lock().map_err(|_| failure("state_poisoned"))
}
fn cancellable_lock<'a, T>(
    mutex: &'a Mutex<T>,
    cancel: &impl Fn() -> bool,
) -> RatsResult<MutexGuard<'a, T>> {
    loop {
        check(cancel)?;
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
            Err(_) => return Err(failure("state_poisoned")),
        }
    }
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or("").trim()
}
fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn sha(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn key(path: &Path) -> String {
    let value = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        value.to_lowercase()
    } else {
        value
    }
}
fn absolute(path: &Path) -> RatsResult<PathBuf> {
    if !path.is_absolute() {
        return Err(failure("invalid_executable_path"));
    }
    Ok(path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}
fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}

#[derive(Clone)]
struct Descriptor {
    service_id: String,
    provider_id: String,
    service_kind: String,
    product: String,
    product_version: String,
    executable: PathBuf,
    pid: u32,
    port: u16,
    endpoint: String,
    descriptor_path: PathBuf,
    catalog_revision: String,
    native_tool_count: u64,
    started_utc: String,
    control_token: String,
}
impl std::fmt::Debug for Descriptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Descriptor")
            .field("service_id", &self.service_id)
            .field("provider_id", &self.provider_id)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct SessionData {
    compact: Vec<Value>,
    definitions: BTreeMap<String, Value>,
    lru: Vec<String>,
    pinned: BTreeSet<String>,
}
struct Session {
    descriptor: Descriptor,
    token: String,
    permissions: Vec<String>,
    capabilities: Capabilities,
    provider_tags: Vec<String>,
    io: Mutex<()>,
    data: Mutex<SessionData>,
    cancelled: AtomicBool,
}
impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("descriptor", &self.descriptor)
            .finish_non_exhaustive()
    }
}
type SessionKey = (String, String);
type TaskKey = (String, String, String);
struct TaskEntry {
    sequence: u64,
    value: Value,
}
#[derive(Default)]
struct State {
    sessions: BTreeMap<SessionKey, Arc<Session>>,
    tasks: BTreeMap<TaskKey, TaskEntry>,
    task_sequence: u64,
    last_state: Option<Value>,
    generation: u64,
    signature: String,
    closed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CallOptions {
    pub dry_run: bool,
    pub deadline_ms: Option<u64>,
    pub idempotency_key: String,
}

fn bounded_read(path: &Path, limit: u64, code: &str) -> RatsResult<Vec<u8>> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|_| failure(code))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failure(code))?;
    if bytes.len() as u64 > limit {
        return Err(failure(code));
    }
    Ok(bytes)
}
fn diagnostic_label(value: &str) -> &str {
    if value.len() <= 48
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        value
    } else {
        "remote_error"
    }
}

static PROVIDER_ID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^[a-z][a-z0-9]{1,31}(\.[a-z0-9][a-z0-9_-]{0,31}){1,3}$").unwrap()
});
static SERVICE_ID: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^rats-[1-9][0-9]*-[a-z0-9]+$").unwrap());

fn stored_diagnostic(line: &str) -> Option<Value> {
    let value = serde_json::from_str::<Value>(line).ok()?;
    value.as_object()?;
    let time = text(&value["timestampUtc"]);
    let mut entry = json!({
        "timestampUtc": if chrono::DateTime::parse_from_rfc3339(time).is_ok() { time } else { "" },
        "level": diagnostic_label(text(&value["level"])),
        "event": diagnostic_label(text(&value["event"])),
        "reason": diagnostic_label(text(&value["reason"])),
        "operation": diagnostic_label(text(&value["operation"])),
    });
    for (field, shape) in [("providerId", &PROVIDER_ID), ("serviceId", &SERVICE_ID)] {
        let id = text(&value[field]);
        entry[field] = json!(if shape.is_match(id) { id } else { "" });
    }
    if let Some(duration) = value["durationMs"].as_u64() {
        entry["durationMs"] = json!(duration);
    }
    Some(entry)
}

/// Shared runtime. Call synchronous network methods from a blocking host worker.
pub struct RatsRuntime {
    app_root: PathBuf,
    settings_path: PathBuf,
    diagnostics_path: PathBuf,
    lifecycle: Mutex<()>,
    state: Mutex<State>,
    diagnostics: Mutex<Vec<Value>>,
}

impl RatsRuntime {
    pub fn open(app_root: &Path) -> RatsResult<Self> {
        let app_root = absolute(app_root)?;
        let directory = app_root.join(".reverie/rats");
        fs::create_dir_all(&directory).map_err(|_| failure("settings_io"))?;
        let diagnostics_path = directory.join("diagnostics.jsonl");
        let bytes =
            bounded_read(&diagnostics_path, 2 * 1024 * 1024, "diagnostics_io").unwrap_or_default();
        let mut diagnostics = String::from_utf8_lossy(&bytes)
            .lines()
            .rev()
            .take(240)
            .filter_map(stored_diagnostic)
            .collect::<Vec<_>>();
        diagnostics.reverse();
        Ok(Self {
            app_root,
            settings_path: directory.join("settings.json"),
            diagnostics_path,
            lifecycle: Mutex::new(()),
            state: Mutex::new(State::default()),
            diagnostics: Mutex::new(diagnostics),
        })
    }
    fn ensure_open(&self) -> RatsResult<()> {
        if lock(&self.state)?.closed {
            Err(failure("runtime_closed"))
        } else {
            Ok(())
        }
    }
    fn diagnostic(
        &self,
        event: &str,
        provider: &str,
        service: &str,
        operation: &str,
        reason: &str,
        duration: Duration,
    ) {
        // An allowlist of structural fields: never arguments, response text or either token.
        let entry = json!({"timestampUtc":timestamp(),"level":if reason.is_empty(){"info"}else{"warning"},"event":diagnostic_label(event),"providerId":provider,"serviceId":service,"operation":diagnostic_label(operation),"reason":diagnostic_label(reason),"durationMs":duration.as_millis() as u64});
        if let Ok(mut entries) = self.diagnostics.lock() {
            entries.push(entry);
            if entries.len() > 240 {
                let remove = entries.len() - 240;
                entries.drain(..remove);
            }
            let _ = self.write_diagnostics(&entries);
        }
    }
    fn write_diagnostics(&self, entries: &[Value]) -> std::io::Result<()> {
        use std::io::Write;
        // Publish the whole log before returning. A drive flush on this best-effort
        // log can exceed the RTP cancellation budget. Settings still use sync_all.
        let directory = self.diagnostics_path.parent().expect("RATS directory");
        fs::create_dir_all(directory)?;
        let mut bytes = Vec::new();
        for entry in entries {
            serde_json::to_writer(&mut bytes, entry)?;
            bytes.push(b'\n');
        }
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        file.write_all(&bytes)?;
        // On Windows std::fs::rename can replace an open, delete-shared snapshot
        // while existing readers finish on the old file. Clear the temporary
        // attribute and close our writer before publishing the new snapshot.
        let snapshot = file.into_temp_path().keep()?;
        fs::rename(&snapshot, &self.diagnostics_path).inspect_err(|_| {
            let _ = fs::remove_file(snapshot);
        })
    }
    fn session(&self, service: &str, provider: &str) -> RatsResult<Arc<Session>> {
        let state = lock(&self.state)?;
        let matches = state
            .sessions
            .iter()
            .filter(|((p, s), _)| {
                (provider.is_empty() || p == provider) && (service.is_empty() || s == service)
            })
            .map(|(_, session)| session.clone())
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            return Err(failure("session_unavailable"));
        }
        Ok(matches[0].clone())
    }
    fn is_current(&self, session: &Arc<Session>) -> RatsResult<bool> {
        let state = lock(&self.state)?;
        Ok(!state.closed
            && state
                .sessions
                .get(&(
                    session.descriptor.provider_id.clone(),
                    session.descriptor.service_id.clone(),
                ))
                .is_some_and(|current| Arc::ptr_eq(current, session)))
    }
    fn require_current(&self, session: &Arc<Session>) -> RatsResult<()> {
        if self.is_current(session)? {
            Ok(())
        } else {
            Err(failure("session_unavailable"))
        }
    }
    fn session_request(
        &self,
        session: &Arc<Session>,
        role: &str,
        args: Value,
        options: wire::RequestOptions<'_>,
        cancel: &impl Fn() -> bool,
    ) -> RatsResult<Value> {
        self.require_current(session)?;
        identity::process_matches(session.descriptor.pid, &session.descriptor.executable)?;
        let result = self.request(
            &session.descriptor,
            role,
            args,
            &session.capabilities,
            wire::RequestOptions {
                token: &session.token,
                ..options
            },
            &|| cancel() || session.cancelled.load(Ordering::Acquire),
        )?;
        self.require_current(session)?;
        Ok(result)
    }
}
