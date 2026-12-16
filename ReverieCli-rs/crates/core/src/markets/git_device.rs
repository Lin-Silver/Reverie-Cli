use crate::{Result, config};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const JOURNAL: &str = ".reverie-git-device.json";
const LOCK: &str = ".reverie-git-device.lock";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DefineDosDeviceW(flags: u32, name: *const u16, target: *const u16) -> i32;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, length: u32) -> u32;
    fn GetCurrentProcess() -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(
        token: *mut c_void,
        class: u32,
        data: *mut c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
    fn IsWellKnownSid(sid: *const c_void, kind: i32) -> i32;
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema: u32,
    name: String,
    target: String,
    nonce: String,
}

pub(in crate::markets::process) struct TemporaryAlias {
    repository: PathBuf,
    path: PathBuf,
    directory: Dir,
    _lock: fs::File,
    journal: Journal,
    recorded: bool,
}

impl TemporaryAlias {
    pub(super) async fn new(target: &Path, cancel: &CancellationToken) -> Result<Self> {
        deny_system()?;
        let repository = config::canonical_project(target)?;
        let canonical = target.canonicalize()?;
        let canonical = canonical
            .to_str()
            .ok_or("Git requires a UTF-8 Windows path.")?;
        let rest = canonical
            .strip_prefix("\\\\?\\")
            .ok_or("Git cache lacks a canonical Windows path.")?;
        let target = format!("\\??\\{rest}");
        let digest: String = Sha256::digest(target.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let name = format!("ReverieCliGit_{digest}");
        let directory = Dir::open_ambient_dir(&repository, cap_std::ambient_authority())?;
        let mut options = OpenOptions::new();
        options
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .follow(FollowSymlinks::No);
        let lock = directory.open_with(LOCK, &options)?.into_std();
        loop {
            cancelled(cancel)?;
            match lock.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) => tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err("Marketplace refresh cancelled while waiting for its Git alias.".into()),
                    _ = tokio::time::sleep(Duration::from_millis(20)) => {}
                },
                Err(error) => return Err(error.into()),
            }
        }
        let mut alias = Self {
            repository,
            path: PathBuf::from(format!("\\\\.\\{name}\\")),
            directory,
            _lock: lock,
            journal: Journal {
                schema: 1,
                name,
                target,
                nonce: uuid::Uuid::new_v4().to_string(),
            },
            recorded: false,
        };
        alias.verify_repository()?;
        // The same physical-cache lock is released by the OS after a crash.
        // A stale journal grants removal of only this exact name/target pair.
        if let Some(previous) = alias.read_journal()? {
            alias.validate(&previous)?;
            remove_exact(&previous.name, &previous.target)?;
            alias.directory.remove_file(JOURNAL)?;
        } else if query(&alias.journal.name)?.is_some() {
            return Err(
                "Git device name already exists without its matching journal; nothing was removed."
                    .into(),
            );
        }
        cancelled(cancel)?;
        let mut options = OpenOptions::new();
        options
            .create_new(true)
            .write(true)
            .follow(FollowSymlinks::No);
        let mut journal = alias.directory.open_with(JOURNAL, &options)?;
        journal.write_all(&serde_json::to_vec(&alias.journal)?)?;
        journal.sync_all()?;
        alias.recorded = true;
        cancelled(cancel)?;
        let name = wide(&alias.journal.name);
        let target = wide(&alias.journal.target);
        // SAFETY: both strings are live and NUL-terminated. RAW_TARGET_PATH |
        // NO_BROADCAST_SYSTEM creates no drive letter and changes no Git config.
        if unsafe { DefineDosDeviceW(9, name.as_ptr(), target.as_ptr()) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if query(&alias.journal.name)? != Some(vec![alias.journal.target.clone()])
            || config::canonical_project(&alias.path)? != alias.repository
        {
            return Err("Git device readback does not identify its original cache.".into());
        }
        cancelled(cancel)?;
        Ok(alias)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(in crate::markets::process) fn stable_output(
        &self,
        arguments: &[String],
        output: Vec<u8>,
    ) -> Result<Vec<u8>> {
        if arguments != ["rev-parse", "--path-format=absolute", "--git-common-dir"] {
            return Ok(output);
        }
        // This identity query reports the private device name. Verify its real
        // answer while the lease is live, then return the stable original path.
        // Never rewrite file/blob/archive bytes or other Git output.
        let text = std::str::from_utf8(&output)?;
        let (path, ending) = text.strip_suffix("\r\n").map_or_else(
            || {
                text.strip_suffix('\n')
                    .map_or((text, ""), |path| (path, "\n"))
            },
            |path| (path, "\r\n"),
        );
        if config::canonical_project(Path::new(path))? != self.repository {
            return Err("Git reported a common directory outside its original cache.".into());
        }
        Ok(format!("{}{ending}", self.repository.display()).into_bytes())
    }

    fn verify_repository(&self) -> Result<()> {
        if config::canonical_project(&self.repository)? != self.repository {
            return Err("Git cache directory identity changed.".into());
        }
        Ok(())
    }

    fn read_journal(&self) -> Result<Option<Journal>> {
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        let file = match self.directory.open_with(JOURNAL, &options) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(8193).read_to_end(&mut bytes)?;
        if bytes.len() > 8192 {
            return Err("Git device journal exceeds its bounded format.".into());
        }
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    fn validate(&self, journal: &Journal) -> Result<()> {
        if journal.schema != 1
            || journal.name != self.journal.name
            || journal.target != self.journal.target
            || uuid::Uuid::parse_str(&journal.nonce).is_err()
        {
            return Err("Git device journal belongs to another cache; nothing was removed.".into());
        }
        Ok(())
    }

    pub(in crate::markets::process) fn close(&mut self) -> Result<()> {
        if !self.recorded {
            return Ok(());
        }
        self.verify_repository()?;
        let saved = self
            .read_journal()?
            .ok_or("Git device journal disappeared before cleanup.")?;
        if saved != self.journal {
            return Err("Git device journal changed; nothing was removed.".into());
        }
        remove_exact(&saved.name, &saved.target)?;
        self.directory.remove_file(JOURNAL)?;
        self.recorded = false;
        Ok(())
    }
}

impl Drop for TemporaryAlias {
    fn drop(&mut self) {
        // Explicit close reports errors. On future drop this is best effort;
        // leave an intact journal for the next lock owner if cleanup fails.
        let _ = self.close();
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err("Marketplace refresh cancelled while preparing its Git alias.".into());
    }
    Ok(())
}

fn query(name: &str) -> Result<Option<Vec<String>>> {
    let name = wide(name);
    let mut buffer = vec![0u16; 32768];
    // SAFETY: name is NUL-terminated; buffer is writable for its stated length.
    let size = unsafe { QueryDosDeviceW(name.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    if size == 0 {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(2) {
            Ok(None)
        } else {
            Err(error.into())
        };
    }
    Ok(Some(
        buffer[..size as usize]
            .split(|c| *c == 0)
            .filter(|part| !part.is_empty())
            .map(String::from_utf16)
            .collect::<std::result::Result<_, _>>()?,
    ))
}

fn remove_exact(name: &str, target: &str) -> Result<()> {
    match query(name)? {
        None => return Ok(()),
        Some(found) if found == [target] => {}
        Some(_) => return Err("Git device target changed; nothing was removed.".into()),
    }
    let wide_name = wide(name);
    let wide_target = wide(target);
    // SAFETY: remove only this exact raw target, with no system broadcast.
    if unsafe { DefineDosDeviceW(15, wide_name.as_ptr(), wide_target.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if query(name)?.is_some() {
        return Err("Git device is still present after exact cleanup.".into());
    }
    Ok(())
}

fn deny_system() -> Result<()> {
    let mut handle = std::ptr::null_mut();
    // SAFETY: request only query access to this process's token.
    if unsafe { OpenProcessToken(GetCurrentProcess(), 8, &mut handle) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: a successful call returned a live handle now owned here.
    let token = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut needed = 0;
    // SAFETY: size query writes only to the live DWORD.
    unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            1,
            std::ptr::null_mut(),
            0,
            &mut needed,
        )
    };
    if needed < std::mem::size_of::<usize>() as u32 || needed > 65536 {
        return Err("Invalid own Windows token size.".into());
    }
    let mut data = vec![0u8; needed as usize];
    // SAFETY: buffer has the byte capacity returned by the size query.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            1,
            data.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    // TOKEN_USER begins with a PSID into the returned live token buffer.
    let sid = unsafe { std::ptr::read_unaligned(data.as_ptr().cast::<*const c_void>()) };
    // SAFETY: sid remains valid while data is alive; 22 is WinLocalSystemSid.
    if unsafe { IsWellKnownSid(sid, 22) } != 0 {
        return Err("Git private device aliases require a local user device namespace; LocalSystem is refused.".into());
    }
    Ok(())
}
