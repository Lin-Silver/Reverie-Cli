use super::*;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::OpenOptions;
use std::io::{self, Read, Write};
use uuid::Uuid;

pub(super) fn identifier(value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    let stem = value.split('.').next().unwrap_or("").to_ascii_uppercase();
    if bytes.is_empty()
        || bytes.len() > 64
        || !bytes[0].is_ascii_alphanumeric()
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(byte))
        || value.ends_with('.')
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (1..=9).any(|number| stem == format!("COM{number}") || stem == format!("LPT{number}"))
    {
        return Err("View identity must be a safe kernel-assigned identifier.".into());
    }
    Ok(())
}

pub(super) fn text(value: &str, label: &str, limit: usize, empty: bool) -> Result<()> {
    if (!empty && value.is_empty()) || value.len() > limit || value.contains('\0') {
        return Err(format!("{label} is empty, invalid, or exceeds {limit} bytes.").into());
    }
    Ok(())
}

pub(super) fn revision(value: u64) -> Result<()> {
    if value == 0 || value > 9_007_199_254_740_991 {
        return Err("View revision must be a positive safe integer.".into());
    }
    Ok(())
}

pub(super) fn tools(names: &[String]) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for name in names {
        let name = name.trim();
        if name.is_empty() || result.iter().any(|item| item == name) {
            continue;
        }
        text(name, "callable tool", MAX_VIEW_TOOL_NAME_BYTES, false)?;
        if name.chars().any(char::is_control) {
            return Err("Invalid callable tool name.".into());
        }
        result.push(name.into());
        if result.len() == MAX_VIEW_CALLABLE_TOOLS {
            break;
        }
    }
    Ok(result)
}

pub(super) fn view_path(session: &str, view: &str) -> Result<PathBuf> {
    identifier(session)?;
    identifier(view)?;
    Ok(PathBuf::from(session).join(view))
}

pub(super) fn revision_path(session: &str, view: &str, number: u64) -> Result<PathBuf> {
    revision(number)?;
    Ok(view_path(session, view)?.join(number.to_string()))
}

pub(super) fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub(super) fn check_cancelled(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "View operation cancelled before its next publication; earlier committed changes are retained.",
        ).into());
    }
    Ok(())
}

pub(super) fn open_directory(root: &Dir, relative: &Path, create: bool) -> Result<Dir> {
    let mut current = root.try_clone()?;
    for part in relative.components() {
        let std::path::Component::Normal(part) = part else {
            return Err("Managed view paths must remain relative.".into());
        };
        if create {
            match current.create_dir(part) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        current = current.open_dir_nofollow(part)?;
    }
    Ok(current)
}

pub(super) fn read_bytes(directory: &Dir, name: &Path, limit: usize) -> Result<Vec<u8>> {
    read_bytes_cancellable(directory, name, limit, &CancellationToken::new())
}

pub(super) fn read_bytes_cancellable(
    directory: &Dir,
    name: &Path,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    check_cancelled(cancel)?;
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    let mut file = directory.open_with(name, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err("View file is not regular or exceeds its limit.".into());
    }
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 65_536];
    loop {
        check_cancelled(cancel)?;
        let available = limit
            .saturating_sub(bytes.len())
            .saturating_add(1)
            .min(buffer.len());
        let count = file.read(&mut buffer[..available])?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
        if bytes.len() > limit {
            return Err("View file grew beyond its limit.".into());
        }
    }
    if bytes.len() > limit {
        return Err("View file grew beyond its limit.".into());
    }
    Ok(bytes)
}

pub(super) fn sync_directory(directory: &Dir) -> Result<()> {
    #[cfg(unix)]
    directory.open(".")?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn nofollow_directory_capability_can_be_durably_synchronized() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = Dir::open_ambient_dir(temporary.path(), cap_std::ambient_authority()).unwrap();
    directory.create_dir("child").unwrap();
    let child = directory.open_dir_nofollow("child").unwrap();
    sync_directory(&child).unwrap();
}

pub(super) fn validate_bundle(directory: &Dir) -> Result<()> {
    fn inspect(
        directory: &Dir,
        depth: usize,
        remaining: &mut u64,
        count: &mut usize,
    ) -> Result<()> {
        if depth > 8 {
            return Err("Stored view bundle is too deep.".into());
        }
        for entry in directory.entries()? {
            *count += 1;
            if *count > 4096 {
                return Err("Stored view bundle has too many entries.".into());
            }
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                inspect(
                    &directory.open_dir_nofollow(entry.file_name())?,
                    depth + 1,
                    remaining,
                    count,
                )?;
            } else if kind.is_file() {
                *remaining = remaining
                    .checked_sub(entry.metadata()?.len())
                    .ok_or("Stored view bundle exceeds 8 MiB.")?;
            } else {
                return Err("Stored view bundle contains a link or a non-regular file.".into());
            }
        }
        Ok(())
    }
    inspect(directory, 0, &mut (MAX_VIEW_BUNDLE_BYTES as u64), &mut 0)
}

pub(super) fn write_new_cancellable(
    directory: &Dir,
    name: &Path,
    bytes: &[u8],
    cancel: &CancellationToken,
) -> Result<()> {
    check_cancelled(cancel)?;
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = directory.open_with(name, &options)?;
    let result = (|| {
        for chunk in bytes.chunks(65_536) {
            check_cancelled(cancel)?;
            file.write_all(chunk)?;
        }
        check_cancelled(cancel)?;
        file.sync_all()?;
        sync_directory(directory)
    })();
    drop(file);
    if result.is_err() {
        let _ = directory.remove_file(name);
    }
    result
}

pub(super) fn atomic_bytes_cancellable(
    directory: &Dir,
    name: &Path,
    bytes: &[u8],
    cancel: &CancellationToken,
) -> Result<()> {
    let temporary = PathBuf::from(format!(".tmp-{}", Uuid::new_v4().simple()));
    let outcome = (|| {
        write_new_cancellable(directory, &temporary, bytes, cancel)?;
        check_cancelled(cancel)?;
        directory.rename(&temporary, directory, name)?;
        sync_directory(directory)
    })();
    if outcome.is_err() {
        let _ = directory.remove_file(&temporary);
    }
    outcome
}

impl ViewStore {
    pub(super) fn check_cancelled(&self) -> Result<()> {
        check_cancelled(&self.cancel)
    }

    pub(super) fn lock(&self) -> Result<std::fs::File> {
        self.check_cancelled()?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .create(true)
            .follow(FollowSymlinks::No);
        let file = self.root.open_with(".store.lock", &options)?.into_std();
        loop {
            self.check_cancelled()?;
            match file.try_lock() {
                Ok(()) => {
                    self.check_cancelled()?;
                    return Ok(file);
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(20))
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub(super) fn directory(&self, path: &Path, create: bool) -> Result<Dir> {
        open_directory(&self.root, path, create)
    }

    pub(super) fn optional_bytes(&self, path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
        let result = (|| {
            let parent = self.directory(path.parent().unwrap_or(Path::new("")), false)?;
            read_bytes(
                &parent,
                Path::new(path.file_name().ok_or("View filename is missing.")?),
                limit,
            )
        })();
        match result {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn optional_json(&self, path: &Path, limit: usize) -> Result<Option<Value>> {
        self.optional_bytes(path, limit)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(Into::into))
            .transpose()
    }

    pub(super) fn atomic_json(&self, path: &Path, value: &Value) -> Result<()> {
        self.atomic_json_with_cancel(path, value, &self.cancel)
    }

    pub(super) fn atomic_json_with_cancel(
        &self,
        path: &Path,
        value: &Value,
        cancel: &CancellationToken,
    ) -> Result<()> {
        check_cancelled(cancel)?;
        let bytes = serde_json::to_vec(value)?;
        let limit = if path
            .file_name()
            .is_some_and(|name| name == "visibility.json")
        {
            MAX_VIEW_BUNDLE_BYTES
        } else {
            MAX_VIEW_CALL_BYTES
        };
        if bytes.len() > limit {
            return Err("View metadata exceeds its storage limit.".into());
        }
        let parent = self.directory(path.parent().unwrap_or(Path::new("")), true)?;
        atomic_bytes_cancellable(
            &parent,
            Path::new(path.file_name().ok_or("View filename is missing.")?),
            &bytes,
            cancel,
        )
    }

    pub(super) fn require_identity(&self, identity: &ViewIdentity) -> Result<()> {
        if identity.project_id != self.project_id {
            return Err("View identity belongs to another project.".into());
        }
        Ok(())
    }
}
