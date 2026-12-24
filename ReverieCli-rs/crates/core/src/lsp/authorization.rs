use super::{ServerConfig, config::digest};
use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub struct Authorizations {
    database_path: PathBuf,
    project: PathBuf,
    execution_root: PathBuf,
}

impl Authorizations {
    pub fn open(data: &Path, project: &Path) -> Result<Self> {
        Self::open_with_cancel(data, project, &|| false)
    }
    pub fn open_with_cancel(
        data: &Path,
        project: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self> {
        Self::open_for_execution_with_cancel(data, project, project, cancelled)
    }
    /// Both roots come from the host's fixed project/run, never a model-supplied path.
    pub fn open_for_execution_with_cancel(
        data: &Path,
        project: &Path,
        execution_root: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self> {
        let check = || -> Result<()> {
            if cancelled() {
                Err("LSP authorization initialization cancelled.".into())
            } else {
                Ok(())
            }
        };
        check()?;
        let project = crate::config::canonical_project(project)?;
        let execution_root = crate::config::canonical_project(execution_root)?;
        fs::create_dir_all(data.join("lsp"))?;
        let directory = data.join("lsp").canonicalize()?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(directory.join(".approvals.lock"))?;
        loop {
            check()?;
            match lock.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        check()?;
        let store = Self {
            database_path: directory.join("approvals.sqlite3"),
            project,
            execution_root,
        };
        if store.database_path.try_exists()? {
            store.verify(&store.read()?)?;
        } else {
            let mut connection = Connection::open(&store.database_path)?;
            connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch("CREATE TABLE lsp_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);
                CREATE TABLE lsp_grants(id TEXT PRIMARY KEY,identity_sha256 TEXT NOT NULL,trusted INTEGER NOT NULL,enabled INTEGER NOT NULL);")?;
            for (key, value) in [
                ("schema", "1".to_owned()),
                ("project", store.project.to_string_lossy().into_owned()),
                ("revision", "0".into()),
            ] {
                tx.execute(
                    "INSERT INTO lsp_meta(key,value) VALUES(?1,?2)",
                    params![key, value],
                )?;
            }
            check()?;
            tx.commit()?;
        }
        Ok(store)
    }
    /// Review does not allocate a directory, writer lock or approval database.
    pub(crate) fn review_for_execution(
        data: Option<&Path>,
        project: &Path,
        execution_root: &Path,
    ) -> Result<Self> {
        let project = crate::config::canonical_project(project)?;
        let execution_root = crate::config::canonical_project(execution_root)?;
        let mut database_path = PathBuf::new();
        if let Some(data) = data {
            let base = data.canonicalize()?;
            let expected = base.join("lsp").join("approvals.sqlite3");
            match expected.canonicalize() {
                Ok(actual) if actual == expected && actual.is_file() => database_path = actual,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
                Ok(_) => {
                    return Err(
                        "LSP approvals must remain in the original project data directory.".into(),
                    );
                }
            }
        }
        let store = Self {
            database_path,
            project,
            execution_root,
        };
        if !store.database_path.as_os_str().is_empty() {
            store.verify(&store.read()?)?;
        }
        Ok(store)
    }

    fn read(&self) -> Result<Connection> {
        let connection =
            Connection::open_with_flags(&self.database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        Ok(connection)
    }
    fn verify(&self, connection: &Connection) -> Result<()> {
        let value = |key: &str| -> Result<String> {
            Ok(
                connection.query_row("SELECT value FROM lsp_meta WHERE key=?1", [key], |row| {
                    row.get(0)
                })?,
            )
        };
        if value("schema")? != "1" || value("project")? != self.project.to_string_lossy() {
            return Err(
                "LSP authorization store has a different project or schema; original preserved."
                    .into(),
            );
        }
        Ok(())
    }
    fn identity(&self, config: &ServerConfig) -> Result<Value> {
        if !["manual", "builtin"].contains(&config.origin.as_str()) {
            return Err("Plugin LSP trust is owned by its fixed plugin lease.".into());
        }
        let mut unapproved = config.clone();
        unapproved.trusted = false;
        unapproved.enabled = false;
        // Manual/builtin source_version is the derived approval identity, not input.
        unapproved.source_version.clear();
        let executable = config.executable(&self.execution_root)?;
        let executable_sha256 = executable
            .as_ref()
            .map(|path| file_hash(path))
            .transpose()?;
        let mut argument_files = Vec::new();
        for argument in &config.args {
            if argument.starts_with('-') {
                continue;
            }
            let path = config
                .working_directory(&self.execution_root)?
                .join(argument);
            if path.is_file() {
                let path = path.canonicalize()?;
                argument_files.push(json!({"path":path,"sha256":file_hash(&path)?}));
            }
        }
        let mut identity = json!({"project_root":self.project,"execution_root":self.execution_root,"server_id":config.id(),
            "configuration_sha256":unapproved.fingerprint()?,"executable":executable,
            "executable_sha256":executable_sha256,"argument_files":argument_files});
        identity["identity_sha256"] = json!(digest(&serde_json::to_vec(&identity)?));
        Ok(identity)
    }
    pub fn inspect(&self, config: &ServerConfig) -> Result<Value> {
        let mut identity = self.identity(config)?;
        let (revision, grant): (u64, Option<(String, bool, bool)>) =
            if self.database_path.as_os_str().is_empty() {
                (0, None)
            } else {
                let mut connection = self.read()?;
                self.verify(&connection)?;
                let tx = connection.transaction()?;
                let revision = tx
                    .query_row(
                        "SELECT value FROM lsp_meta WHERE key='revision'",
                        [],
                        |row| row.get::<_, String>(0),
                    )?
                    .parse()?;
                let grant = tx
                    .query_row(
                        "SELECT identity_sha256,trusted,enabled FROM lsp_grants WHERE id=?1",
                        [config.id()],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?;
                (revision, grant)
            };
        let matched = grant
            .as_ref()
            .is_some_and(|grant| grant.0 == identity["identity_sha256"]);
        let trusted = matched && grant.as_ref().is_some_and(|grant| grant.1);
        let enabled = trusted && grant.as_ref().is_some_and(|grant| grant.2);
        identity["authorization_revision"] = json!(revision);
        identity["trusted"] = json!(trusted);
        identity["enabled"] = json!(enabled);
        identity["command"] = json!(config.redacted(&config.command));
        identity["args"] = json!(review_arguments(config));
        identity["cwd"] = json!(config.redacted(&config.cwd));
        identity["env_keys"] = json!(config.env.keys().collect::<Vec<_>>());
        identity["status"] = json!(if identity["executable"].is_null() {
            "missing_executable"
        } else if grant.is_some() && !matched {
            "approval_invalidated"
        } else if !trusted {
            "untrusted"
        } else if !enabled {
            "disabled"
        } else {
            "approved"
        });
        Ok(identity)
    }
    pub fn apply(&self, config: ServerConfig) -> Result<ServerConfig> {
        self.inspect_and_apply(config)
            .map(|(_, effective)| effective)
    }

    /// Build the review and effective configuration from the same fresh inspection.
    /// No decision is cached; the runtime must still verify immediately before use.
    pub(crate) fn inspect_and_apply(
        &self,
        mut config: ServerConfig,
    ) -> Result<(Value, ServerConfig)> {
        let review = self.inspect(&config)?;
        config.trusted = review["trusted"].as_bool().unwrap_or(false);
        config.enabled = review["enabled"].as_bool().unwrap_or(false);
        if config.trusted {
            config.source_version = review["identity_sha256"].as_str().unwrap().into();
        }
        Ok((review, config))
    }

    /// One fresh review per invocation. Startup and request delivery each invoke this
    /// independently, so neither can reuse a previous approval or file digest.
    pub(crate) fn verify_current(
        &self,
        current: ServerConfig,
        effective: &ServerConfig,
    ) -> Result<()> {
        let (review, current) = self.inspect_and_apply(current)?;
        if current.fingerprint()? != effective.fingerprint()? {
            return Err(
                "Language-server configuration or authorization changed; refresh before use."
                    .into(),
            );
        }
        Self::require_effective(effective, &review)
    }

    /// Recheck the granted identity before a query or process launch; this never grants trust.
    pub fn verify_effective(&self, config: &ServerConfig) -> Result<()> {
        Self::require_effective(config, &self.inspect(config)?)
    }

    fn require_effective(config: &ServerConfig, current: &Value) -> Result<()> {
        if !config.trusted
            || !config.enabled
            || current["trusted"] != true
            || current["enabled"] != true
            || current["identity_sha256"] != config.source_version
        {
            return Err(
                "LSP authorization or executable identity changed; refresh and review before use."
                    .into(),
            );
        }
        Ok(())
    }
    pub fn set_trust(
        &self,
        config: &ServerConfig,
        identity: &str,
        revision: u64,
        value: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.commit_change(config, identity, revision, Some(value), None, cancelled)?;
        self.inspect(config)
    }

    /// Revoke against an already verified store without allocating it or generating
    /// a second review for callers that immediately build their own fresh status.
    pub(crate) fn revoke_existing_trust(
        &self,
        config: &ServerConfig,
        identity: &str,
        revision: u64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<bool> {
        if self.database_path.as_os_str().is_empty() {
            return Ok(false);
        }
        self.commit_change(config, identity, revision, Some(false), None, cancelled)?;
        Ok(true)
    }

    pub fn set_enabled(
        &self,
        config: &ServerConfig,
        identity: &str,
        revision: u64,
        value: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.commit_change(config, identity, revision, None, Some(value), cancelled)?;
        self.inspect(config)
    }
    fn commit_change(
        &self,
        config: &ServerConfig,
        expected_identity: &str,
        expected_revision: u64,
        trust: Option<bool>,
        enable: Option<bool>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<()> {
        let check = || -> Result<()> {
            if cancelled() {
                Err("LSP authorization cancelled before commit.".into())
            } else {
                Ok(())
            }
        };
        check()?;
        let identity = self.identity(config)?;
        if identity["identity_sha256"] != expected_identity {
            return Err(
                "LSP identity changed; review the current command before approving.".into(),
            );
        }
        if (trust == Some(true) || enable == Some(true)) && identity["executable"].is_null() {
            return Err("LSP executable is missing; installation is never implicit.".into());
        }
        let connection =
            Connection::open_with_flags(&self.database_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        self.verify(&connection)?;
        let started = Instant::now();
        let tx = loop {
            check()?;
            match rusqlite::Transaction::new_unchecked(&connection, TransactionBehavior::Immediate)
            {
                Ok(tx) => break tx,
                Err(rusqlite::Error::SqliteFailure(error, _))
                    if matches!(
                        error.code,
                        rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                    ) && started.elapsed() < Duration::from_secs(10) =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(error) => return Err(error.into()),
            }
        };
        let revision: u64 = tx
            .query_row(
                "SELECT value FROM lsp_meta WHERE key='revision'",
                [],
                |row| row.get::<_, String>(0),
            )?
            .parse()?;
        if revision != expected_revision {
            return Err("LSP authorization revision changed; reload before updating.".into());
        }
        let previous: Option<(String, bool, bool)> = tx
            .query_row(
                "SELECT identity_sha256,trusted,enabled FROM lsp_grants WHERE id=?1",
                [config.id()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let matched = previous
            .as_ref()
            .is_some_and(|grant| grant.0 == expected_identity);
        let trusted = trust.unwrap_or(matched && previous.as_ref().is_some_and(|grant| grant.1));
        if enable == Some(true) && !trusted {
            return Err("Trust the reviewed LSP identity before enabling it.".into());
        }
        let enabled =
            trusted && enable.unwrap_or(matched && previous.as_ref().is_some_and(|grant| grant.2));
        if self.identity(config)?["identity_sha256"] != expected_identity {
            return Err("LSP executable changed during approval.".into());
        }
        tx.execute("INSERT INTO lsp_grants(id,identity_sha256,trusted,enabled) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET identity_sha256=excluded.identity_sha256,trusted=excluded.trusted,enabled=excluded.enabled",
            params![config.id(),expected_identity,trusted,enabled])?;
        tx.execute(
            "UPDATE lsp_meta SET value=?1 WHERE key='revision'",
            [revision
                .checked_add(1)
                .ok_or("LSP authorization revision overflow.")?
                .to_string()],
        )?;
        check()?;
        tx.commit()?;
        Ok(())
    }
}

fn review_arguments(config: &ServerConfig) -> Vec<String> {
    let credential = |name: &str| {
        matches!(
            name.trim_start_matches('-')
                .to_ascii_lowercase()
                .replace(['-', '_'], "")
                .as_str(),
            "token"
                | "apikey"
                | "accesstoken"
                | "refreshtoken"
                | "secret"
                | "password"
                | "authorization"
        )
    };
    let mut hide_next = false;
    config
        .args
        .iter()
        .map(|argument| {
            if hide_next {
                hide_next = false;
                return "[redacted]".into();
            }
            if let Some((name, _)) = argument.split_once('=')
                && credential(name)
            {
                return format!("{name}=[redacted]");
            }
            hide_next = credential(argument);
            config.redacted(argument)
        })
        .collect()
}

#[cfg(test)]
static HASH_OBSERVATIONS: std::sync::Mutex<std::collections::BTreeMap<PathBuf, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

#[cfg(test)]
pub(super) fn observe_file_hashes(path: &Path) {
    assert!(
        HASH_OBSERVATIONS
            .lock()
            .unwrap()
            .insert(path.into(), 0)
            .is_none()
    );
}

#[cfg(test)]
pub(super) fn take_file_hashes(path: &Path) -> usize {
    HASH_OBSERVATIONS.lock().unwrap().remove(path).unwrap()
}

fn file_hash(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buffer = [0u8; 65536];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    #[cfg(test)]
    if let Some(count) = HASH_OBSERVATIONS.lock().unwrap().get_mut(path) {
        *count += 1;
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}
