use super::{PluginLease, Result};
use crate::plugins::package;
use reverie_platform::command::ProcessTree;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    time::{Instant, sleep_until},
};
use tokio_util::sync::CancellationToken;

const STDOUT_LIMIT: usize = 2 * 1024 * 1024;
const STDERR_LIMIT: usize = 256 * 1024;

type RuntimeError = Box<dyn std::error::Error + Send + Sync>;

fn directory_error(stage: &'static str, error: RuntimeError) -> RuntimeError {
    let Some(io_error) = error.downcast_ref::<std::io::Error>() else {
        return error;
    };
    if io_error.kind() != std::io::ErrorKind::NotADirectory {
        return error;
    }
    match io_error.raw_os_error() {
        Some(code) => format!("Runtime {stage}: invalid directory (OS error {code}).").into(),
        None => format!("Runtime {stage}: invalid directory.").into(),
    }
}

pub(super) struct Launch {
    program: PathBuf,
    program_sha256: String,
    prefix: Vec<OsString>,
    cwd: PathBuf,
    environment: BTreeMap<String, String>,
    pub data: super::data::ManagedData,
    pub timeout_ms: u64,
}

fn installed_executable(value: &str) -> Result<PathBuf> {
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err("Runtime interpreter must name an installed executable.".into());
    }
    let path = Path::new(value);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else if path.components().count() == 1 {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .flat_map(|directory| {
                let plain = directory.join(path);
                let executable = if cfg!(windows) && path.extension().is_none() { directory.join(format!("{value}.exe")) } else { plain.clone() };
                [executable, plain]
            })
            .find(|candidate| candidate.is_file())
            .ok_or("Declared runtime dependency is not installed; install it explicitly before retrying.")?
    } else {
        return Err(
            "An external runtime interpreter must use an absolute path or executable name.".into(),
        );
    };
    if !candidate.is_file() {
        return Err(
            "Declared runtime dependency is not installed; install it explicitly before retrying."
                .into(),
        );
    }
    Ok(candidate.canonicalize()?)
}

pub(super) async fn file_digest(
    path: &Path,
    expected_bytes: Option<u64>,
    cancel: &CancellationToken,
) -> Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    if let Some(expected) = expected_bytes
        && file.metadata().await?.len() != expected
    {
        return Err("Installed extension content changed; runtime execution was refused.".into());
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65_536];
    let mut bytes = 0u64;
    loop {
        let count = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("Runtime package verification cancelled.".into()),
            count = file.read(&mut buffer) => count?,
        };
        if count == 0 {
            break;
        }
        bytes = bytes
            .checked_add(count as u64)
            .ok_or("Runtime file size overflow.")?;
        if bytes > expected_bytes.unwrap_or(package::MAX_PACKAGE_BYTES) {
            return Err(
                "Installed extension content changed; runtime execution was refused.".into(),
            );
        }
        hasher.update(&buffer[..count]);
    }
    if expected_bytes.is_some_and(|expected| expected != bytes) {
        return Err("Installed extension content changed; runtime execution was refused.".into());
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

impl Launch {
    pub async fn prepare(
        owner: &PluginLease,
        component: &crate::plugins::manifest::Component,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let entry = package::checked_path(&owner.root, &component.path)?;
        if !entry.is_file() {
            return Err("Runtime entry must be an approved package file.".into());
        }
        let configuration = &component.configuration;
        if !configuration["protocol"].is_null() && configuration["protocol"] != "1.0" {
            return Err("Runtime component requires an unsupported RC protocol.".into());
        }
        let extension = entry
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let script_family = match extension.as_str() {
            "js" | "mjs" | "cjs" => Some("node"),
            "py" => Some("python"),
            "exe" | "" => None,
            _ => return Err("Runtime entry needs a native executable or explicitly declared Node/Python script interpreter; shell launchers are not supported.".into()),
        };
        let (program, prefix) = if let Some(family) = script_family {
            let declared = configuration["interpreter"].as_str().ok_or("Script runtime requires an explicit interpreter in approved package metadata; no fallback or dependency installation is performed.")?;
            let program = installed_executable(declared)?;
            let stem = program
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let matches = if family == "node" {
                stem == "node" || stem == "nodejs"
            } else {
                stem == "python"
                    || stem.strip_prefix("python").is_some_and(|version| {
                        !version.is_empty()
                            && version.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
                    })
            };
            if !matches {
                return Err("Declared interpreter does not match the runtime script type.".into());
            }
            let argument = crate::config::canonical_project(
                entry
                    .parent()
                    .ok_or("Runtime entry has no parent directory.")?,
            )?
            .join(entry.file_name().ok_or("Runtime entry has no file name.")?);
            (program, vec![argument.into_os_string()])
        } else {
            if !configuration["interpreter"].is_null() {
                return Err("Native runtime entries do not accept an interpreter override.".into());
            }
            (entry.clone(), Vec::new())
        };
        let cwd = match configuration["cwd"].as_str() {
            Some(value) => package::checked_path(&owner.root, value)?,
            None if configuration["cwd"].is_null() => entry
                .parent()
                .ok_or("Runtime entry has no parent directory.")?
                .to_path_buf(),
            _ => return Err("Runtime working directory must be a package-relative string.".into()),
        };
        if !cwd.is_dir() {
            return Err("Runtime working directory must be inside the approved package.".into());
        }
        let cwd = crate::config::canonical_project(&cwd)
            .map_err(|error| directory_error("working directory check", error.into()))?;
        if cfg!(windows) && cwd.to_string_lossy().encode_utf16().count() >= 260 {
            return Err("Runtime working directory exceeds the Windows native process path limit; use a shorter application installation path.".into());
        }
        let mut environment = BTreeMap::new();
        if let Some(value) = configuration.get("env").filter(|value| !value.is_null()) {
            for (name, value) in value
                .as_object()
                .ok_or("Runtime environment must be an object.")?
            {
                let value = value
                    .as_str()
                    .ok_or("Runtime environment values must be strings.")?;
                if name.is_empty() || name.contains(['\0', '\r', '\n', '=']) || value.contains('\0')
                {
                    return Err("Invalid runtime environment entry.".into());
                }
                environment.insert(name.clone(), value.into());
            }
        }
        let data = super::data::ManagedData::prepare(owner, &configuration["legacy_root"], cancel)
            .map_err(|error| directory_error("managed data preparation", error))?;
        let root = crate::config::canonical_project(data.active_root())?
            .to_string_lossy()
            .into_owned();
        environment.insert(
            "REVERIE_PLUGIN_DATA_ROOT".into(),
            crate::config::canonical_project(&data.root)?
                .to_string_lossy()
                .into_owned(),
        );
        environment.insert(
            "REVERIE_PLUGIN_PACKAGE_ROOT".into(),
            crate::config::canonical_project(&owner.root)?
                .to_string_lossy()
                .into_owned(),
        );
        environment.insert("REVERIE_PLUGIN_ROOT".into(), root.clone());
        environment.insert(
            format!(
                "REVERIE_{}_PLUGIN_ROOT",
                super::protocol::identifier(&owner.metadata().name).to_ascii_uppercase()
            ),
            root,
        );
        let timeout_ms = if configuration["timeout_ms"].is_null() {
            1_200_000
        } else {
            configuration["timeout_ms"]
                .as_u64()
                .filter(|value| *value > 0 && *value <= 1_200_000)
                .ok_or("Runtime timeout_ms must be between 1 and 1200000.")?
        };
        let program_sha256 = file_digest(&program, None, cancel).await?;
        Ok(Self {
            program,
            program_sha256,
            prefix,
            cwd,
            environment,
            data,
            timeout_ms,
        })
    }

    pub async fn verify_program(&self, cancel: &CancellationToken) -> Result<()> {
        if file_digest(&self.program, None, cancel).await? != self.program_sha256 {
            return Err("Runtime executable or interpreter changed; execution was refused.".into());
        }
        Ok(())
    }
}

pub(super) struct Output {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

pub(super) async fn run(
    launch: &Launch,
    arguments: &[String],
    timeout_ms: u64,
    cancel: &CancellationToken,
) -> Result<Output> {
    if cancel.is_cancelled() {
        return Err("Runtime operation cancelled before process launch.".into());
    }
    let command_units = launch
        .program
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .count()
        + launch
            .prefix
            .iter()
            .map(|value| value.to_string_lossy().encode_utf16().count() + 3)
            .sum::<usize>()
        + arguments
            .iter()
            .map(|value| value.encode_utf16().count() + value.matches('"').count() + 3)
            .sum::<usize>();
    if command_units > if cfg!(windows) { 30_000 } else { 65_536 } {
        return Err("Runtime arguments exceed the native command-line size limit.".into());
    }
    let _data_operation = launch
        .data
        .lock(cancel)
        .await
        .map_err(|error| directory_error("managed data lock", error))?;
    let mut command = Command::new(&launch.program);
    // An RC registration is already a process launch. Do not inherit arbitrary
    // host credentials or interpreter options in either phase. Explicit manifest
    // entries and the managed root bindings below still take precedence.
    command.env_clear();
    #[cfg(windows)]
    let platform = ["SystemRoot", "WINDIR", "ComSpec", "PATHEXT"];
    #[cfg(not(windows))]
    let platform = [
        "LANG",
        "LANGUAGE",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "TZ",
    ];
    for name in ["PATH", "TEMP", "TMP", "TMPDIR"]
        .into_iter()
        .chain(platform)
    {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .args(&launch.prefix)
        .args(arguments)
        .current_dir(&launch.cwd)
        .envs(&launch.environment)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, mut tree) = ProcessTree::spawn(&mut command)
        .map_err(|error| directory_error("process launch", error))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or("Runtime stdout was unavailable.")?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or("Runtime stderr was unavailable.")?;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let (mut out_buffer, mut err_buffer) = ([0u8; 8192], [0u8; 8192]);
    let (mut out_closed, mut err_closed) = (false, false);
    let mut status = None;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let outcome: Result<()> = loop {
        if out_closed && err_closed && status.is_some() {
            break Ok(());
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break Err("Runtime operation cancelled; owned process tree stopped.".into()),
            _ = sleep_until(deadline) => break Err("Runtime operation timed out; owned process tree stopped.".into()),
            read = stdout.read(&mut out_buffer), if !out_closed => match read {
                Ok(0) => out_closed = true,
                Ok(count) if out.len() + count <= STDOUT_LIMIT => out.extend_from_slice(&out_buffer[..count]),
                Ok(_) => break Err("Runtime stdout exceeded the bounded output limit.".into()),
                Err(error) => break Err(error.into()),
            },
            read = stderr.read(&mut err_buffer), if !err_closed => match read {
                Ok(0) => err_closed = true,
                Ok(count) if err.len() + count <= STDERR_LIMIT => err.extend_from_slice(&err_buffer[..count]),
                Ok(_) => break Err("Runtime stderr exceeded the bounded output limit.".into()),
                Err(error) => break Err(error.into()),
            },
            exited = child.wait(), if status.is_none() => match exited {
                Ok(exited) => {
                    status = Some(exited);
                    if let Err(error) = tree.stop() {
                        break Err(format!("Runtime process-tree cleanup failed: {error}").into());
                    }
                },
                Err(error) => break Err(error.into()),
            },
        }
    };
    tree.stop()
        .map_err(|error| format!("Runtime process-tree cleanup failed: {error}"))?;
    tokio::time::timeout(Duration::from_secs(2), child.wait())
        .await
        .map_err(|_| "Runtime parent did not exit after process-tree cleanup.")??;
    outcome?;
    Ok(Output {
        stdout: String::from_utf8(out).map_err(|_| "Runtime stdout was not UTF-8.")?,
        stderr: String::from_utf8_lossy(&err).into_owned(),
        success: status.is_some_and(|status| status.success()),
    })
}

#[cfg(test)]
mod tests {
    use super::directory_error;
    use std::io::{Error, ErrorKind};

    #[test]
    fn invalid_directory_diagnostic_names_stage_without_leaking_path() {
        let error = directory_error(
            "process launch",
            Error::new(ErrorKind::NotADirectory, "private-test-path").into(),
        );
        assert_eq!(
            error.to_string(),
            "Runtime process launch: invalid directory."
        );
        let unrelated = Error::from(ErrorKind::PermissionDenied);
        let expected = unrelated.to_string();
        assert_eq!(
            directory_error("process launch", unrelated.into()).to_string(),
            expected
        );
    }
}
