use crate::Result;
use reverie_platform::command::ProcessTree;
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[cfg(windows)]
#[path = "git_windows.rs"]
mod windows;

#[cfg(test)]
async fn git(arguments: &[String], cancel: &CancellationToken) -> Result<Vec<u8>> {
    git_input(arguments, None, cancel).await
}

#[cfg(test)]
async fn git_input(
    arguments: &[String],
    input: Option<&[u8]>,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    git_input_at(arguments, input, None, None, cancel).await
}

async fn git_input_at(
    arguments: &[String],
    input: Option<&[u8]>,
    directory: Option<&std::path::Path>,
    common_directory: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    if cancel.is_cancelled() {
        return Err("Marketplace refresh cancelled.".into());
    }
    let mut command = Command::new("git");
    command
        .args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "core.hooksPath=",
            "-c",
            "core.longpaths=true",
        ])
        .args(arguments)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    if let Some(directory) = common_directory {
        // Preserve the verified short alias while Git reads its initial config,
        // before core.longpaths can take effect. This is local to the Git child.
        command.env("GIT_COMMON_DIR", directory);
    }
    let (mut child, mut tree) = ProcessTree::spawn(&mut command)?;
    let mut stdout = child.stdout.take().ok_or("Git stdout is unavailable.")?;
    let mut stderr = child.stderr.take().ok_or("Git stderr is unavailable.")?;
    let stdin = child.stdin.take();
    let mut output = Vec::new();
    let mut errors = Vec::new();
    let outcome = {
        let collect = async {
            tokio::try_join!(
                child.wait(),
                stdout.read_to_end(&mut output),
                stderr.read_to_end(&mut errors),
                async {
                    if let Some(mut stdin) = stdin {
                        stdin.write_all(input.unwrap_or_default()).await?;
                        stdin.shutdown().await?;
                    }
                    Ok::<(), std::io::Error>(())
                }
            )
        };
        tokio::pin!(collect);
        tokio::select! {biased;_=cancel.cancelled()=>None,result=&mut collect=>Some(result)}
    };
    tree.stop()?;
    let status = match outcome {
        Some(result) => result?.0,
        None => {
            child.wait().await?;
            return Err("Marketplace refresh cancelled.".into());
        }
    };
    if !status.success() {
        return Err(format!(
            "Git marketplace read failed: {}",
            String::from_utf8_lossy(&errors)
        )
        .into());
    }
    Ok(output)
}

pub(crate) async fn bare_git(
    directory: &str,
    arguments: &[String],
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    bare_git_input(directory, arguments, None, cancel).await
}

async fn bare_git_input(
    directory: &str,
    arguments: &[String],
    input: Option<&[u8]>,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    if cancel.is_cancelled() {
        return Err("Marketplace refresh cancelled.".into());
    }
    #[cfg(windows)]
    let (directory, working_directory, mut repository_alias) =
        windows::repository(std::path::Path::new(directory), cancel).await?;
    #[cfg(not(windows))]
    let (directory, working_directory) = (directory.to_owned(), None::<std::path::PathBuf>);
    let common_directory = cfg!(windows).then_some(directory.as_str());
    let mut scoped = vec![format!("--git-dir={directory}")];
    scoped.extend_from_slice(arguments);
    let outcome = git_input_at(
        &scoped,
        input,
        working_directory.as_deref(),
        common_directory,
        cancel,
    )
    .await;
    #[cfg(windows)]
    let outcome = match (outcome, repository_alias.as_ref()) {
        (Ok(output), Some(alias)) => alias.stable_output(arguments, output),
        (outcome, _) => outcome,
    };
    #[cfg(windows)]
    if let Some(alias) = repository_alias.as_mut()
        && let Err(cleanup) = alias.close()
    {
        return Err(format!(
            "Git alias cleanup failed: {cleanup}; operation result: {}",
            outcome
                .as_ref()
                .err()
                .map(ToString::to_string)
                .unwrap_or_else(|| "completed".into())
        )
        .into());
    }
    outcome
}

/// Catalog fetches need the fixed manifest, not every plugin asset. The named
/// promisor is scoped to each child so lazy object reads use the validated source.
pub(crate) async fn catalog_git(
    directory: &str,
    location: &str,
    arguments: &[String],
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    bare_git(directory, &catalog_arguments(location, arguments), cancel).await
}

fn catalog_arguments(location: &str, arguments: &[String]) -> Vec<String> {
    let mut scoped = Vec::new();
    for setting in [
        format!("remote.reverie-market.url={location}"),
        "remote.reverie-market.promisor=true".into(),
        "remote.reverie-market.partialclonefilter=blob:none".into(),
    ] {
        scoped.push("-c".into());
        scoped.push(setting);
    }
    scoped.extend_from_slice(arguments);
    scoped
}

pub(crate) async fn prefetch_package_objects(
    directory: &str,
    location: &str,
    tree: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let inventory = catalog_git(
        directory,
        location,
        &[
            "rev-list".into(),
            "--objects".into(),
            "--missing=print".into(),
            "--no-walk".into(),
            tree.into(),
        ],
        cancel,
    )
    .await?;
    let mut missing = String::new();
    let mut count = 0usize;
    for line in std::str::from_utf8(&inventory)?.lines() {
        if let Some(hash) = line.strip_prefix('?') {
            if hash.len() != 40 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err("Git reported an invalid missing object identity.".into());
            }
            count += 1;
            if count > 100_000 {
                return Err("Git extension exceeds the package limit.".into());
            }
            missing.push_str(hash);
            missing.push('\n');
        }
    }
    if !missing.is_empty() {
        let arguments = catalog_arguments(
            location,
            &[
                "fetch".into(),
                "--no-tags".into(),
                "--no-write-fetch-head".into(),
                "--no-recurse-submodules".into(),
                "--filter=blob:none".into(),
                "--stdin".into(),
                "reverie-market".into(),
            ],
        );
        bare_git_input(directory, &arguments, Some(missing.as_bytes()), cancel).await?;
    }
    Ok(())
}

pub(super) async fn fetch_catalog(
    directory: &str,
    location: &str,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    catalog_git(
        directory,
        location,
        &[
            "fetch".into(),
            "--depth=1".into(),
            "--no-tags".into(),
            "--filter=blob:none".into(),
            "reverie-market".into(),
            "HEAD".into(),
        ],
        cancel,
    )
    .await
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "process_windows_tests.rs"]
mod windows_tests;
