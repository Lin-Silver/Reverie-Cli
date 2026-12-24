//! Removal is limited to the empty, identity-checked native download stage.
use cap_std::fs::Dir;
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, RawHandle},
    },
    path::{Path, PathBuf},
};

const FILE_READ_ATTRIBUTES: u32 = 0x80;
const DELETE: u32 = 0x10000;
const FILE_SHARE_READ_WRITE_DELETE: u32 = 7;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x02000000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ID_INFO_CLASS: i32 = 18;
const FILE_DISPOSITION_INFO_CLASS: i32 = 4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(
        file: RawHandle,
        class: i32,
        information: *mut c_void,
        length: u32,
    ) -> i32;
    fn SetFileInformationByHandle(
        file: RawHandle,
        class: i32,
        information: *const c_void,
        length: u32,
    ) -> i32;
}

#[repr(C)]
#[derive(PartialEq, Eq)]
struct FileId {
    volume: u64,
    identifier: [u8; 16],
}

fn file_id(file: &File) -> io::Result<FileId> {
    let mut id = FileId {
        volume: 0,
        identifier: [0; 16],
    };
    // The output points to the writable FILE_ID_INFO layout for the live handle.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FILE_ID_INFO_CLASS,
            (&mut id as *mut FileId).cast(),
            std::mem::size_of::<FileId>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(id)
}

fn open_directory(path: &Path, access: u32) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ_WRITE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The private download stage is not an ordinary directory.",
        ));
    }
    Ok(file)
}

pub(super) struct StageCleanup {
    path: PathBuf,
    id: FileId,
    // This handle permits deletion but keeps the original object live, so its
    // filesystem ID cannot be reused when the no-delete pin is dropped.
    _identity_handle: File,
}

impl StageCleanup {
    pub(super) fn new(path: PathBuf, pinned: &Dir) -> io::Result<Self> {
        let identity_handle = open_directory(&path, FILE_READ_ATTRIBUTES)?;
        let id = file_id(&identity_handle)?;
        if id != file_id(&pinned.try_clone()?.into_std_file())? {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The private download stage identity changed.",
            ));
        }
        Ok(Self {
            path,
            id,
            _identity_handle: identity_handle,
        })
    }

    /// True if the original path is gone or the original empty object is
    /// marked. False for a bounded, retryable writer/sharing conflict.
    pub(super) fn try_remove_empty(&self) -> io::Result<bool> {
        let file = match open_directory(&self.path, DELETE | FILE_READ_ATTRIBUTES) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(error) if retryable(&error) => return Ok(false),
            Err(error) => return Err(error),
        };
        if file_id(&file)? != self.id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The private download stage identity changed.",
            ));
        }
        let delete: u8 = 1; // FILE_DISPOSITION_INFO.DeleteFile (BOOLEAN)
        // The validated directory and the object to mark are the same handle.
        // This is non-recursive; a non-empty directory cannot be removed.
        if unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FILE_DISPOSITION_INFO_CLASS,
                (&delete as *const u8).cast(),
                std::mem::size_of_val(&delete) as u32,
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            if retryable(&error) {
                return Ok(false);
            }
            return Err(error);
        }
        Ok(true)
    }
}

fn retryable(error: &io::Error) -> bool {
    // Access denied, sharing violation, lock violation, directory not empty.
    matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn does_not_remove_a_pinned_nonempty_or_replaced_directory() {
        let root = tempfile::tempdir().unwrap();
        let stage = root.path().join("stage");
        fs::create_dir(&stage).unwrap();
        let pin = Dir::open_ambient_dir(&stage, cap_std::ambient_authority()).unwrap();
        let cleanup = StageCleanup::new(stage.clone(), &pin).unwrap();
        assert!(!cleanup.try_remove_empty().unwrap());
        drop(pin);

        let part = stage.join("download.part");
        fs::write(&part, b"synthetic partial bytes").unwrap();
        assert!(!cleanup.try_remove_empty().unwrap());
        assert_eq!(fs::read(&part).unwrap(), b"synthetic partial bytes");
        fs::remove_file(part).unwrap();

        let owned = root.path().join("original");
        let replaced = root.path().join("replacement");
        fs::rename(&stage, &owned).unwrap();
        fs::create_dir(&stage).unwrap();
        assert_eq!(
            cleanup.try_remove_empty().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(stage.is_dir());
        let sentinel = stage.join("do-not-remove");
        fs::write(&sentinel, b"other identity").unwrap();
        fs::rename(&stage, &replaced).unwrap();
        fs::rename(&owned, &stage).unwrap();

        assert!(cleanup.try_remove_empty().unwrap());
        drop(cleanup);
        assert!(!stage.exists());
        assert_eq!(
            fs::read(replaced.join("do-not-remove")).unwrap(),
            b"other identity"
        );
    }
}
