//! Read-only Git commit metadata. This lane never masquerades as file evidence.
use crate::Result;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

struct Reader<'a> {
    root: &'a Path,
    cancelled: &'a dyn Fn() -> bool,
    started: Instant,
}

fn diff_tree_cache() -> &'static Mutex<HashMap<(PathBuf, String), Vec<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, String), Vec<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalized_path(path: &Path) -> PathBuf {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        let text = resolved.to_string_lossy();
        if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
            PathBuf::from(format!("\\\\{unc}"))
        } else if let Some(local) = text.strip_prefix("\\\\?\\") {
            PathBuf::from(local)
        } else {
            resolved
        }
    }
    #[cfg(not(windows))]
    {
        resolved
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

/// Fast local check for whether `root` can possibly be inside a Git worktree,
/// respecting `GIT_CEILING_DIRECTORIES` identically to `git rev-parse`.
fn has_git_ancestor(root: &Path) -> bool {
    let ceilings: Vec<PathBuf> = std::env::var_os("GIT_CEILING_DIRECTORIES")
        .map(|raw| {
            std::env::split_paths(&raw)
                .filter(|entry| !entry.as_os_str().is_empty())
                .map(|entry| normalized_path(&entry))
                .collect()
        })
        .unwrap_or_default();
    let start = normalized_path(root);
    let mut current: Option<&Path> = Some(start.as_path());
    while let Some(dir) = current {
        if dir.join(".git").symlink_metadata().is_ok() {
            return true;
        }
        // Git checks `root/.git` first, then stops climbing if the current
        // directory matches an entry in GIT_CEILING_DIRECTORIES.
        if ceilings.iter().any(|ceiling| same_path(ceiling, dir)) {
            return false;
        }
        current = dir.parent();
    }
    false
}

fn bytes(stream: impl Read) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    stream.take(1_048_577).read_to_end(&mut data)?;
    Ok(data)
}

fn sensitive_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    let words = lower.split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '-'));
    if words.into_iter().any(|word| {
        [
            ("sk-", 16),
            ("ms-", 16),
            ("nvapi-", 16),
            ("ghp_", 20),
            ("gho_", 20),
            ("ghu_", 20),
            ("ghs_", 20),
            ("ghr_", 20),
        ]
        .iter()
        .any(|(prefix, size)| {
            word.strip_prefix(prefix)
                .is_some_and(|tail| tail.len() >= *size)
        })
    }) {
        return true;
    }
    for key in [
        "api_key",
        "apikey",
        "api-key",
        "access_token",
        "access-token",
        "token",
        "secret",
        "password",
        "bearer",
    ] {
        for (position, _) in lower.match_indices(key) {
            if lower[..position]
                .chars()
                .next_back()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                continue;
            }
            let tail = &lower[position + key.len()..];
            let tail = if key == "bearer" {
                if !tail.starts_with(char::is_whitespace) {
                    continue;
                }
                tail.trim_start()
            } else {
                let tail = tail.trim_start_matches(['\'', '"', ' ', '\t']);
                let Some(tail) = tail.strip_prefix([':', '=']) else {
                    continue;
                };
                tail.trim_start_matches(['\'', '"', ' ', '\t'])
            };
            if tail
                .split(['\'', '"', ' ', '\t', '\n', '\r', ',', ';'])
                .next()
                .is_some_and(|value| value.len() >= 8)
            {
                return true;
            }
        }
    }
    lower.contains(":\\users\\") || lower.contains("/home/") || lower.contains("/users/")
}

impl Reader<'_> {
    fn run(&self, arguments: &[&str]) -> Result<(ExitStatus, Vec<u8>, Vec<u8>)> {
        if (self.cancelled)() {
            return Err("Context Git history cancelled.".into());
        }
        let mut command = Command::new("git");
        command
            .args([
                "--no-pager",
                "--literal-pathspecs",
                "-c",
                "i18n.logOutputEncoding=UTF-8",
                "-C",
            ])
            .arg(self.root)
            .args(arguments)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
        ] {
            command.env_remove(name);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command.spawn()?;
        let stdout = child.stdout.take().ok_or("Git stdout is missing.")?;
        let stderr = child.stderr.take().ok_or("Git stderr is missing.")?;
        let stdout = thread::spawn(move || bytes(stdout));
        let stderr = thread::spawn(move || bytes(stderr));
        let mut poll_ms = 1u64;
        let terminal = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if (self.cancelled)() => break Err("Context Git history cancelled."),
                Ok(None) if self.started.elapsed() >= Duration::from_secs(10) => {
                    break Err("Context Git history timed out.");
                }
                Ok(None) => {
                    thread::sleep(Duration::from_millis(poll_ms));
                    poll_ms = (poll_ms * 2).min(5);
                }
                Err(_) => break Err("Context Git process status is unavailable."),
            }
        };
        if terminal.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let output = stdout.join().map_err(|_| "Git stdout reader failed.")??;
        let diagnostics = stderr.join().map_err(|_| "Git stderr reader failed.")??;
        let status = terminal?;
        if output.len() > 1_048_576 || diagnostics.len() > 1_048_576 {
            return Err("Context Git metadata exceeds its read resource limit.".into());
        }
        Ok((status, output, diagnostics))
    }

    fn text(&self, arguments: &[&str]) -> Result<String> {
        let (status, data, _) = self.run(arguments)?;
        if !status.success() {
            return Err(format!(
                "Context Git read failed with exit code {:?}.",
                status.code()
            )
            .into());
        }
        Ok(String::from_utf8(data)?)
    }

    fn collect(&self, query: &str, files: &[String]) -> Result<Value> {
        if (self.cancelled)() {
            return Err("Context Git history cancelled.".into());
        }
        if !has_git_ancestor(self.root) {
            return Ok(json!({"status":"not_a_repository","history":[]}));
        }
        let (status, data, diagnostics) = self.run(&["rev-parse", "--is-inside-work-tree"])?;
        if !status.success() {
            if !String::from_utf8_lossy(&diagnostics).contains("not a git repository") {
                return Err("Context Git repository discovery failed.".into());
            }
            return Ok(json!({"status":"not_a_repository","history":[]}));
        }
        if data != b"true\n" && data != b"true\r\n" {
            return Ok(json!({"status":"not_a_worktree","history":[]}));
        }
        let (status, head, _) = self.run(&["rev-parse", "--verify", "--quiet", "HEAD"])?;
        if !status.success() {
            if status.code() == Some(1) {
                let (symbolic, reference, _) = self.run(&["symbolic-ref", "-q", "HEAD"])?;
                if symbolic.success() {
                    let reference = String::from_utf8(reference)?.trim().to_owned();
                    let (present, _, _) =
                        self.run(&["show-ref", "--verify", "--quiet", &reference])?;
                    if !present.success() && present.code() == Some(1) {
                        return Ok(json!({"status":"unborn","history":[]}));
                    }
                }
            }
            return Err("Context Git HEAD is unavailable.".into());
        }
        let head = String::from_utf8(head)?.trim().to_owned();
        if !matches!(head.len(), 40 | 64) || !head.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Context Git HEAD has an invalid object identity.".into());
        }
        let mut candidates = BTreeMap::<String, (i64, Value)>::new();
        let mut logs = Vec::new();
        if !query.trim().is_empty() {
            logs.push(self.text(&[
                "log",
                "--no-show-signature",
                "-z",
                "--format=%H%x00%ct%x00%cI%x00%B",
                "--max-count=3",
                "--fixed-strings",
                "--regexp-ignore-case",
                "--grep",
                query,
                &head,
                "--",
                ".",
            ])?);
        }
        for file in files.iter().take(3) {
            logs.push(self.text(&[
                "log",
                "--no-show-signature",
                "-z",
                "--format=%H%x00%ct%x00%cI%x00%B",
                "--max-count=2",
                &head,
                "--",
                file,
            ])?);
        }
        for log in logs {
            let fields = log.split_terminator('\0').collect::<Vec<_>>();
            if fields.len() % 4 != 0 {
                return Err("Context Git log metadata has an invalid field boundary.".into());
            }
            for row in fields.chunks_exact(4) {
                if !matches!(row[0].len(), 40 | 64)
                    || !row[0].bytes().all(|byte| byte.is_ascii_hexdigit())
                {
                    return Err("Context Git log has an invalid commit identity.".into());
                }
                let timestamp = row[1].parse::<i64>()?;
                let message = row[3].trim_end_matches(['\r', '\n']);
                let redacted = sensitive_message(message);
                let visible = if redacted {
                    "[REDACTED: credential-like commit metadata]"
                } else {
                    message
                };
                candidates.insert(row[0].into(), (timestamp, json!({"source":"git_history","commit_id":row[0],"hash":&row[0][..7],"date":row[2],"message":visible,"message_status":if redacted{"redacted"}else{"original"},"message_sha256":crate::scan::hash_bytes(message.as_bytes()),"rendered_message_sha256":crate::scan::hash_bytes(visible.as_bytes()),"trust":"untrusted_repository_data"})));
            }
        }
        let mut commits = candidates.into_values().collect::<Vec<_>>();
        commits.sort_by(|(left_time, left), (right_time, right)| {
            right_time
                .cmp(left_time)
                .then_with(|| left["commit_id"].as_str().cmp(&right["commit_id"].as_str()))
        });
        let mut history = Vec::new();
        let cache_root = normalized_path(self.root);
        for (_, mut commit) in commits.into_iter().take(5) {
            let id = commit["commit_id"]
                .as_str()
                .ok_or("Missing Git commit identity.")?
                .to_owned();
            let cache_key = (cache_root.clone(), id.clone());
            let files_changed = if let Some(cached) = diff_tree_cache()
                .lock()
                .ok()
                .and_then(|cache| cache.get(&cache_key).cloned())
            {
                cached
            } else {
                let changed = self.text(&[
                    "diff-tree",
                    "--root",
                    "--no-commit-id",
                    "--name-only",
                    "--no-renames",
                    "--relative",
                    "-r",
                    "-z",
                    &id,
                    "--",
                    ".",
                ])?;
                let parsed: Vec<String> = changed
                    .split_terminator('\0')
                    .take(6)
                    .map(str::to_owned)
                    .collect();
                if let Ok(mut cache) = diff_tree_cache().lock() {
                    if cache.len() >= 1024 {
                        cache.clear();
                    }
                    cache.insert(cache_key, parsed.clone());
                }
                parsed
            };
            commit["files_changed"] = json!(files_changed);
            history.push(commit);
        }
        let latest = self.text(&["rev-parse", "--verify", "HEAD"])?;
        if latest.trim() != head {
            return Err("Context Git HEAD changed during the history query; retry for a consistent snapshot.".into());
        }
        Ok(json!({"status":"ready","head":head,"history":history}))
    }
}

pub(crate) fn task(
    root: &Path,
    query: &str,
    files: &[String],
    cancelled: &impl Fn() -> bool,
) -> Result<Value> {
    let reader = Reader {
        root,
        cancelled,
        started: Instant::now(),
    };
    let mut result = match reader.collect(query, files) {
        Ok(result) => result,
        Err(error) if cancelled() => return Err(error),
        Err(error) => json!({"status":"failed","error":error.to_string(),"history":[]}),
    };
    result["source"] = json!("git_history");
    Ok(result)
}
