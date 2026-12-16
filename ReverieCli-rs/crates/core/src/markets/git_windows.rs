use crate::{Result, config};
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

#[path = "git_device.rs"]
mod device;
pub(super) use device::TemporaryAlias;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetShortPathNameW(path: *const u16, output: *mut u16, capacity: u32) -> u32;
}

/// Only the Git child receives an equivalent alias. Stored source identities and
/// the managed cache layout continue to use the original canonical directory.
pub(super) async fn repository(
    directory: &Path,
    cancel: &CancellationToken,
) -> Result<(String, Option<PathBuf>, Option<TemporaryAlias>)> {
    let canonical = config::canonical_project(directory)?;
    let working_directory = canonical
        .ancestors()
        .find(|path| path.as_os_str().encode_wide().count() < 200)
        .ok_or("Git has no working directory within its Windows startup path limit.")?
        .to_owned();
    let mut temporary = None;
    let selected = if canonical.as_os_str().encode_wide().count() < 240 {
        canonical.clone()
    } else {
        // Git for Windows resolves its cwd into a MAX_PATH buffer even when
        // core.longpaths is true. An explicit --git-dir avoids that cwd change.
        let extended = directory.canonicalize()?;
        let input = extended
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        // SAFETY: input is NUL-terminated and no output is written for size 0.
        let required = unsafe { GetShortPathNameW(input.as_ptr(), std::ptr::null_mut(), 0) };
        if required == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut output = vec![0; required as usize];
        // SAFETY: output has the capacity in UTF-16 units reported by Win32.
        let written = unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), required) };
        if written == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if written >= required {
            return Err("The Windows Git path alias changed while it was being read.".into());
        }
        let alias = OsString::from_wide(&output[..written as usize]);
        let alias = alias
            .to_str()
            .ok_or("Git requires a UTF-8 Windows repository path.")?;
        let alias = if let Some(unc) = alias.strip_prefix("\\\\?\\UNC\\") {
            format!("\\\\{unc}")
        } else {
            alias.strip_prefix("\\\\?\\").unwrap_or(alias).to_owned()
        };
        let alias = if alias.encode_utf16().count() >= 240 {
            let created = TemporaryAlias::new(&canonical, cancel).await?;
            let path = created.path().to_owned();
            temporary = Some(created);
            path
        } else {
            PathBuf::from(alias)
        };
        if config::canonical_project(&alias)? != canonical {
            return Err("The Windows Git alias does not identify the original repository.".into());
        }
        alias
    };
    let directory = selected
        .into_os_string()
        .into_string()
        .map_err(|_| "Git requires a UTF-8 repository path.")?;
    Ok((directory, Some(working_directory), temporary))
}
