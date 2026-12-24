use super::*;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::Dir;
use std::io::Read;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FilePermissions {
    pub readonly: bool,
    pub unix_mode: Option<u32>,
}

impl FilePermissions {
    pub fn from_native(permissions: &fs::Permissions) -> Self {
        #[cfg(unix)]
        let unix_mode = {
            use std::os::unix::fs::PermissionsExt;
            Some(permissions.mode())
        };
        #[cfg(not(unix))]
        let unix_mode = None;
        Self {
            readonly: permissions.readonly(),
            unix_mode,
        }
    }

    fn apply(&self, file: &fs::File) -> Result<()> {
        let mut permissions = file.metadata()?.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(
                self.unix_mode
                    .ok_or("Recovery snapshot lacks Unix permissions.")?,
            );
        }
        #[cfg(not(unix))]
        permissions.set_readonly(self.readonly);
        file.set_permissions(permissions)?;
        Ok(())
    }
}

/// Bytes and native permission semantics are private ledger data, never ToolResult data.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FileSnapshot {
    pub bytes: Option<Vec<u8>>,
    pub sha256: Option<String>,
    pub permissions: Option<FilePermissions>,
}

impl FileSnapshot {
    pub fn absent() -> Self {
        Self {
            bytes: None,
            sha256: None,
            permissions: None,
        }
    }

    pub fn present(bytes: Vec<u8>, permissions: FilePermissions) -> Self {
        Self {
            sha256: Some(digest(&bytes)),
            bytes: Some(bytes),
            permissions: Some(permissions),
        }
    }

    pub fn validate(&self) -> Result<()> {
        match (&self.bytes, &self.sha256, &self.permissions) {
            (None, None, None) => Ok(()),
            (Some(bytes), Some(expected), Some(_)) if digest(bytes) == *expected => Ok(()),
            _ => Err("Recovery file snapshot failed its existence or byte digest check.".into()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RootLease {
    pub(super) root: PathBuf,
    pub(super) identity: String,
    pub(super) ledger: PathBuf,
    pub(super) exclusive: bool,
    pub(super) _lock: Option<Arc<fs::File>>,
}

impl RootLease {
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn identity(&self) -> Result<&str> {
        self.validate()?;
        Ok(&self.identity)
    }

    pub(super) fn validate(&self) -> Result<()> {
        if checked_root(&self.root)? != self.root || file_identity(&self.root)? != self.identity {
            return Err("Recovery execution root changed; no file change is authorized.".into());
        }
        Ok(())
    }
}

pub(super) fn link(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

pub(super) fn checked_root(root: &Path) -> Result<PathBuf> {
    if link(&fs::symlink_metadata(root)?) {
        return Err("Recovery execution root cannot be a link or reparse point.".into());
    }
    let root = root.canonicalize()?;
    let metadata = fs::symlink_metadata(&root)?;
    if link(&metadata) || !metadata.is_dir() {
        return Err("Recovery execution root must be a real directory.".into());
    }
    Ok(root)
}

pub(super) fn file_identity(path: &Path) -> Result<String> {
    identity_of(&open_native(path)?)
}

fn open_native(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x02000000 | 0x00200000);
    }
    Ok(options.open(path)?)
}

fn identity_of(file: &fs::File) -> Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        Ok(format!("{}:{}", metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::{ffi::c_void, os::windows::io::AsRawHandle};
        #[repr(C)]
        struct Information {
            volume: u64,
            file_id: [u8; 16],
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetFileInformationByHandleEx(
                handle: *mut c_void,
                class: i32,
                information: *mut c_void,
                length: u32,
            ) -> i32;
        }
        let mut information = std::mem::MaybeUninit::<Information>::uninit();
        // FileIdInfo (18) uses FILE_ID_INFO, including the full ReFS-compatible 128-bit ID.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                18,
                information.as_mut_ptr().cast(),
                std::mem::size_of::<Information>() as u32,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let information = unsafe { information.assume_init() };
        let id: String = information
            .file_id
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(format!("{}:{id}", information.volume))
    }
    #[cfg(not(any(unix, windows)))]
    compile_error!("Recovery root identity requires native file identity support.");
}

pub(super) fn target(lease: &RootLease, relative: &Path) -> Result<PathBuf> {
    lease.validate()?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("Recovery target must be a nonempty relative path without traversal.".into());
    }
    let mut path = lease.root.clone();
    let components: Vec<_> = relative.components().collect();
    for (index, component) in components.iter().enumerate() {
        if cfg!(windows) && component.as_os_str().to_string_lossy().contains(':') {
            return Err("Recovery targets cannot use alternate file streams.".into());
        }
        path.push(component.as_os_str());
        match fs::symlink_metadata(&path) {
            Ok(metadata) if link(&metadata) => {
                return Err("Recovery target contains a link or reparse point.".into());
            }
            Ok(metadata) if index + 1 < components.len() && !metadata.is_dir() => {
                return Err("Recovery target parent is not a directory.".into());
            }
            Ok(metadata) if index + 1 == components.len() && !metadata.is_file() => {
                return Err("Recovery target is not a regular file.".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(path)
}

pub(super) fn parent_identity(lease: &RootLease, relative: &Path) -> Result<String> {
    target(lease, relative)?;
    let mut path = lease.root.clone();
    let mut identities = vec![(String::new(), lease.identity.clone())];
    if let Some(parent) = relative.parent() {
        for component in parent.components() {
            path.push(component.as_os_str());
            match fs::symlink_metadata(&path) {
                Ok(_) => identities.push((path_key(&path)?, file_identity(&path)?)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(digest(&serde_json::to_vec(&identities)?))
}

pub fn capture(lease: &RootLease, relative: &Path) -> Result<FileSnapshot> {
    let path = target(lease, relative)?;
    let parent = parent_identity(lease, relative)?;
    let snapshot = match fs::symlink_metadata(&path) {
        Ok(_) => {
            let identity = file_identity(&path)?;
            let directory = anchored_parent(lease, relative, &parent)?;
            let mut options = cap_std::fs::OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let mut file = directory
                .open_with(
                    relative
                        .file_name()
                        .ok_or("Recovery file has no filename.")?,
                    &options,
                )?
                .into_std();
            let metadata = file.metadata()?;
            if link(&metadata) || !metadata.is_file() || identity_of(&file)? != identity {
                return Err("Recovery target changed before capture.".into());
            }
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            if file_identity(&path)? != identity || files::link(&fs::symlink_metadata(&path)?) {
                return Err("Recovery target changed during capture.".into());
            }
            FileSnapshot::present(bytes, FilePermissions::from_native(&metadata.permissions()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => FileSnapshot::absent(),
        Err(error) => return Err(error.into()),
    };
    target(lease, relative)?;
    if parent_identity(lease, relative)? != parent {
        return Err("Recovery target parent changed during capture.".into());
    }
    Ok(snapshot)
}

fn anchored_parent(lease: &RootLease, relative: &Path, expected_parent: &str) -> Result<Dir> {
    let root = open_native(&lease.root)?;
    if identity_of(&root)? != lease.identity {
        return Err("Recovery execution root handle changed.".into());
    }
    let mut directory = Dir::from_std_file(root);
    if let Some(parent) = relative.parent() {
        for component in parent.components() {
            directory = directory.open_dir_nofollow(component.as_os_str())?;
        }
    }
    if parent_identity(lease, relative)? != expected_parent {
        return Err("Recovery parent changed before its directory was anchored.".into());
    }
    let parent = lease
        .root
        .join(relative)
        .parent()
        .ok_or("Recovery file has no parent.")?
        .to_path_buf();
    if identity_of(&directory.try_clone()?.into_std_file())? != file_identity(&parent)? {
        return Err("Recovery parent handle no longer matches its original path.".into());
    }
    Ok(directory)
}

pub(super) fn observe(
    root: &Path,
    identity: &str,
    relative: &Path,
    expected_parent: &str,
) -> Result<FileSnapshot> {
    let lease = RootLease {
        root: root.into(),
        identity: identity.into(),
        ledger: PathBuf::new(),
        exclusive: false,
        _lock: None,
    };
    if parent_identity(&lease, relative)? != expected_parent {
        return Err("Recovery target parent identity changed.".into());
    }
    capture(&lease, relative)
}

pub(super) fn restore(
    lease: &RootLease,
    relative: &Path,
    expected: &FileSnapshot,
    desired: &FileSnapshot,
    parent: &str,
) -> Result<()> {
    expected.validate()?;
    desired.validate()?;
    if parent_identity(lease, relative)? != parent || capture(lease, relative)? != *expected {
        return Err("Recovery target changed before atomic restore.".into());
    }
    target(lease, relative)?;
    let directory = anchored_parent(lease, relative, parent)?;
    let name = relative
        .file_name()
        .ok_or("Recovery target has no filename.")?;
    match (&desired.bytes, &desired.permissions) {
        (Some(bytes), Some(permissions)) => {
            let stage_name = format!(".reverie-recovery-{}.tmp", uuid::Uuid::new_v4().simple());
            let mut options = cap_std::fs::OpenOptions::new();
            options
                .write(true)
                .create_new(true)
                .follow(FollowSymlinks::No);
            let mut staged = directory.open_with(&stage_name, &options)?.into_std();
            staged.write_all(bytes)?;
            permissions.apply(&staged)?;
            staged.sync_all()?;
            if capture(lease, relative)? != *expected || parent_identity(lease, relative)? != parent
            {
                drop(staged);
                let _ = directory.remove_file(&stage_name);
                return Err("Recovery target changed while staging restore.".into());
            }
            drop(staged);
            if expected.bytes.is_some() {
                if let Err(error) = directory.rename(&stage_name, &directory, name) {
                    let _ = directory.remove_file(&stage_name);
                    return Err(error.into());
                }
            } else {
                let result = directory.hard_link(&stage_name, &directory, name);
                let _ = directory.remove_file(&stage_name);
                result?;
            }
        }
        (None, None) if expected.bytes.is_some() => directory.remove_file(name)?,
        (None, None) => {}
        _ => return Err("Recovery snapshot is invalid.".into()),
    }
    if capture(lease, relative)? != *desired || parent_identity(lease, relative)? != parent {
        return Err("Recovery restore could not verify the resulting file state.".into());
    }
    #[cfg(unix)]
    {
        // `cap_std::fs::Dir::open_dir_nofollow` uses `O_PATH` on Linux, and `fsync`
        // on an `O_PATH` descriptor fails with `EBADF`. Re-opening `"."` relative
        // to the anchored directory yields a real `O_RDONLY` directory descriptor
        // without re-traversing the path.
        let mut sync_options = cap_std::fs::OpenOptions::new();
        sync_options.read(true).follow(FollowSymlinks::No);
        directory
            .open_with(".", &sync_options)?
            .into_std()
            .sync_all()?;
    }
    Ok(())
}
