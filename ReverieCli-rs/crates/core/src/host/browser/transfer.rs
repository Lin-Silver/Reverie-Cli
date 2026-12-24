use super::{BrowserAction, BrowserReply, BrowserRuntime, Result, RunControl, lock};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[cfg(windows)]
mod windows_stage;

pub(super) enum Transfer {
    Upload {
        directory: TempDir,
        file: Value,
    },
    Download {
        // On Windows cap-std opens directories without FILE_SHARE_DELETE.
        // Keep this private stage pinned until cleanup; release before TempDir.
        #[cfg(windows)]
        stage: Dir,
        directory: TempDir,
        parent: Dir,
        name: String,
        path: String,
    },
}

fn active(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err("Browser file transfer cancelled.".into());
    }
    Ok(())
}

fn validate_component(part: &str) -> Result<()> {
    let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
    if part.is_empty()
        || part.contains(['/', '\\'])
        || part.ends_with(['.', ' '])
        || part.contains([':', '?', '*', '"', '<', '>', '|'])
        || part.chars().any(char::is_control)
        || part.eq_ignore_ascii_case(".reverie")
        || part.eq_ignore_ascii_case(".git")
        || matches!(
            stem.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                n.len() == 1 && n.as_bytes()[0].is_ascii_digit() || matches!(n, "¹" | "²" | "³")
            })
    {
        return Err("Use a relative workspace file path outside Reverie and Git metadata.".into());
    }
    Ok(())
}

fn snapshot_file(
    parent: &Dir,
    name: &str,
    staged: &Path,
    cancel: &CancellationToken,
) -> Result<(u64, String)> {
    let mut source = parent.open_with(
        name,
        OpenOptions::new()
            .read(true)
            .follow(FollowSymlinks::No)
            .nonblock(true),
    )?;
    if !source.metadata()?.is_file() {
        return Err("Choose a regular file for upload.".into());
    }
    copy(&mut source, &mut fs::File::create_new(staged)?, cancel)
}

// Open each directory by handle. A renamed parent or a symlink cannot redirect
// the final open or publication to an arbitrary absolute path.
fn destination(root: &Path, value: &str) -> Result<(Dir, String)> {
    let relative = value.replace('\\', "/");
    let mut parts = relative.split('/').peekable();
    let mut parent = Dir::open_ambient_dir(root, cap_std::ambient_authority())?;
    while let Some(part) = parts.next() {
        validate_component(part)?;
        if parts.peek().is_none() {
            return Ok((parent, part.to_owned()));
        }
        parent = parent.open_dir_nofollow(part)?;
    }
    Err("A workspace filename is required.".into())
}

fn copy(
    source: &mut impl Read,
    output: &mut impl Write,
    cancel: &CancellationToken,
) -> Result<(u64, String)> {
    let mut bytes = 0;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        active(cancel)?;
        let n = source.read(&mut buffer)?;
        if n == 0 {
            return Ok((
                bytes,
                hash.finalize()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect(),
            ));
        }
        output.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
        bytes += n as u64;
    }
}

pub(super) fn validate_upload_path(root: &Path, path: &str) -> Result<()> {
    let folder = path.ends_with('/');
    let input = if folder {
        &path[..path.len() - 1]
    } else {
        path
    };
    let (parent, name) = destination(root, input)?;
    if folder {
        parent.open_dir_nofollow(&name)?;
    } else {
        let source = parent.open_with(
            &name,
            OpenOptions::new()
                .read(true)
                .follow(FollowSymlinks::No)
                .nonblock(true),
        )?;
        if !source.metadata()?.is_file() {
            return Err("Choose a regular file for upload.".into());
        }
    }
    Ok(())
}

pub(super) async fn prepare(
    action: &BrowserAction,
    root: &Path,
    cancel: &CancellationToken,
) -> Result<Option<(String, Transfer)>> {
    let (upload, path) = match action {
        BrowserAction::Upload { path, .. } => (true, path.clone()),
        BrowserAction::Download { path, .. } | BrowserAction::DownloadPost { path, .. } => {
            (false, path.clone())
        }
        _ => return Ok(None),
    };
    let root = root.to_owned();
    let cancel = cancel.clone();
    tokio::task::spawn_blocking(move || {
        active(&cancel)?;
        let folder = upload && path.ends_with('/');
        let input = if folder {
            &path[..path.len() - 1]
        } else {
            &path
        };
        let (parent, name) = destination(&root, input)?;
        let directory = tempfile::Builder::new()
            .prefix("reverie-browser-")
            .tempdir()?;
        let staged = directory
            .path()
            .join(if upload { &name } else { "download" });
        let transfer = if upload {
            let file = if folder {
                let mut pending = vec![(parent.open_dir_nofollow(&name)?, staged.clone())];
                let mut bytes = 0;
                let mut files = 0;
                while let Some((dir, output)) = pending.pop() {
                    active(&cancel)?;
                    fs::create_dir(&output)?;
                    for entry in dir.entries()? {
                        active(&cancel)?;
                        let entry = entry?;
                        let child = entry.file_name();
                        let child = child.to_str().ok_or("Upload filenames require UTF-8.")?;
                        validate_component(child)?;
                        let target = output.join(child);
                        let kind = entry.file_type()?;
                        if kind.is_dir() {
                            pending.push((dir.open_dir_nofollow(child)?, target));
                        } else if kind.is_file() {
                            bytes += snapshot_file(&dir, child, &target, &cancel)?.0;
                            files += 1_u64;
                        } else {
                            return Err(
                                "Only regular files and directories can be uploaded.".into()
                            );
                        }
                    }
                }
                if files == 0 {
                    return Err("Choose a non-empty upload directory.".into());
                }
                json!({"path":path,"bytes":bytes,"files":files})
            } else {
                let (bytes, sha256) = snapshot_file(&parent, &name, &staged, &cancel)?;
                json!({"path":path,"bytes":bytes,"sha256":sha256})
            };
            Transfer::Upload { directory, file }
        } else {
            match parent.symlink_metadata(&name) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
                Ok(_) => return Err("Download destination already exists.".into()),
            }
            Transfer::Download {
                #[cfg(windows)]
                stage: Dir::open_ambient_dir(directory.path(), cap_std::ambient_authority())?,
                directory,
                parent,
                name,
                path,
            }
        };
        let staged = staged
            .to_str()
            .ok_or("Browser transfer staging path requires UTF-8.")?
            .to_owned();
        Ok(Some((staged, transfer)))
    })
    .await?
}

struct PendingFile {
    parent: Dir,
    temporary: String,
}

impl Drop for PendingFile {
    fn drop(&mut self) {
        let _ = self.parent.remove_file(&self.temporary);
    }
}

#[cfg(windows)]
fn download_stage_released(stage: &Dir) -> bool {
    use cap_std::fs::OpenOptionsExt;
    let Ok(mut entries) = stage.entries() else {
        return false;
    };
    let Some(first) = entries.next() else {
        return true;
    };
    // GET streams directly into "download". Unlike Chromium-owned .part
    // files, it remains until TempDir drops. Probe without reading its data.
    if !first.is_ok_and(|entry| entry.file_name() == "download") || entries.next().is_some() {
        return false;
    }
    stage
        .open_with(
            "download",
            OpenOptions::new()
                .read(true)
                .share_mode(0)
                .follow(FollowSymlinks::No),
        )
        .is_ok_and(|file| file.metadata().is_ok_and(|meta| meta.is_file()))
}

impl Transfer {
    // The runtime reports unknown delivery immediately. Chromium may still
    // acquire or release a .part handle asynchronously after its done event.
    #[cfg(windows)]
    pub(super) async fn discard(self) {
        let Self::Download {
            stage, directory, ..
        } = self
        else {
            return;
        };

        // Once the no-delete pin is released, only try non-recursive deletion
        // using a handle for the same live directory identity. Do not let the
        // TempDir destructor retry a recursive delete by pathname.
        let path = directory.keep();
        let Ok(cleanup) = windows_stage::StageCleanup::new(path, &stage) else {
            return;
        };
        let mut pin = Some(stage);
        // Explicit Stop can start discard before Electron has released its
        // .part.active marker. A busy Windows host may take over a second.
        // Probe immediately, then allow about three seconds of retries.
        for millis in [0, 5, 10, 20, 40, 80, 160, 320]
            .into_iter()
            .chain(std::iter::repeat_n(200, 12))
        {
            if millis != 0 {
                tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
            }
            if let Some(stage) = &pin {
                if !download_stage_released(stage) {
                    continue;
                }
                // Only the fixed file from a direct GET can be removed here.
                // Chromium owns any native .part entries and releases those.
                if stage
                    .remove_file("download")
                    .is_err_and(|error| error.kind() != io::ErrorKind::NotFound)
                {
                    continue;
                }
                drop(pin.take());
            }
            if !matches!(cleanup.try_remove_empty(), Ok(false)) {
                break;
            }
        }
    }

    pub(super) async fn finish(
        self,
        runtime: &BrowserRuntime,
        reply: &BrowserReply,
        control: &RunControl,
    ) -> Result<Value> {
        match self {
            Self::Upload { directory, file } => {
                runtime.keep_upload(reply, directory)?;
                Ok(file)
            }
            Self::Download {
                #[cfg(windows)]
                stage,
                directory,
                parent,
                name,
                path,
            } => {
                #[cfg(windows)]
                drop(stage);
                let cancel = control.cancel.clone();
                let (pending, bytes, sha256) = tokio::task::spawn_blocking(move || -> Result<_> {
                    active(&cancel)?;
                    let mut source = fs::File::open(directory.path().join("download"))?;
                    let temporary = format!(".reverie-{}.part", Uuid::new_v4().simple());
                    let mut staged = parent
                        .open_with(&temporary, OpenOptions::new().create_new(true).write(true))?;
                    let pending = PendingFile { parent, temporary };
                    let (bytes, sha256) = copy(&mut source, &mut staged, &cancel)?;
                    staged.sync_all()?;
                    Ok((pending, bytes, sha256))
                })
                .await??;
                let _commit = lock(&control.commit_gate)?;
                active(&control.cancel)?;
                // Atomic no-clobber publication. Both names belong to the same open directory.
                pending
                    .parent
                    .hard_link(&pending.temporary, &pending.parent, &name)?;
                Ok(json!({"path":path,"bytes":bytes,"sha256":sha256}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::BrowserTarget;

    #[test]
    fn file_paths_reject_parent_devices_metadata_and_absolute_names() {
        let root = tempfile::tempdir().unwrap();
        for path in [
            "",
            "../other",
            "sub/../other",
            "/outside",
            "C:\\outside",
            "alternate:stream",
            "CON.txt",
            ".Git/config",
            ".REVERIE/config.json",
            "file.",
        ] {
            assert!(destination(root.path(), path).is_err(), "{path}");
        }
        fs::create_dir(root.path().join("目录")).unwrap();
        assert_eq!(
            destination(root.path(), "目录/test.bin").unwrap().1,
            "test.bin"
        );
    }

    #[tokio::test]
    async fn directory_upload_requires_explicit_scope_and_preserves_nested_bytes() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("files");
        fs::create_dir_all(folder.join("子")).unwrap();
        fs::write(folder.join("子/a.txt"), b"first").unwrap();
        let action = |path: &str| BrowserAction::Upload {
            target: BrowserTarget {
                tab_id: "t".into(),
                observation_id: "o".into(),
                revision: 1,
            },
            origin: "https://example.test".into(),
            element_id: "e".into(),
            path: path.into(),
        };
        let cancel = CancellationToken::new();
        for path in ["files", "files//", "files/子/a.txt/", "/"] {
            assert!(prepare(&action(path), root.path(), &cancel).await.is_err());
        }
        let (staged, guard) = prepare(&action("files/"), root.path(), &cancel)
            .await
            .unwrap()
            .unwrap();
        fs::write(folder.join("子/a.txt"), b"changed").unwrap();
        assert_eq!(
            fs::read(Path::new(&staged).join("子/a.txt")).unwrap(),
            b"first"
        );
        drop(guard);
        assert!(!Path::new(&staged).exists());
        fs::create_dir(folder.join(".git")).unwrap();
        assert!(
            prepare(&action("files/"), root.path(), &cancel)
                .await
                .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn direct_download_is_ready_only_after_the_writer_and_private_parts_are_gone() {
        let root = tempfile::tempdir().unwrap();
        let stage = Dir::open_ambient_dir(root.path(), cap_std::ambient_authority()).unwrap();
        assert!(download_stage_released(&stage));
        let mut writer = stage.create("download").unwrap();
        writer.write_all(b"partial").unwrap();
        assert!(!download_stage_released(&stage));
        drop(writer);
        assert!(download_stage_released(&stage));
        stage.write("download.active.part", b"part").unwrap();
        assert!(!download_stage_released(&stage));
        assert_eq!(stage.read("download").unwrap(), b"partial");
        assert_eq!(stage.read("download.active.part").unwrap(), b"part");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn failed_download_waits_for_chromium_and_only_releases_its_own_stage() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir().unwrap();
        let action = BrowserAction::Download {
            target: BrowserTarget {
                tab_id: "t".into(),
                observation_id: "o".into(),
                revision: 1,
            },
            element_id: "e".into(),
            path: "export.bin".into(),
        };
        let (path, transfer) = prepare(&action, root.path(), &CancellationToken::new())
            .await
            .unwrap()
            .unwrap();
        let stage = Path::new(&path).parent().unwrap();
        let other = tempfile::tempdir().unwrap();
        let sentinel = other.path().join("unrelated.part");
        fs::write(&sentinel, b"unrelated").unwrap();
        let part = stage.join("download.active.part");
        let handle = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&part)
            .unwrap();
        let release = async {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            assert!(stage.is_dir());
            drop(handle);
            fs::remove_file(&part).unwrap();
        };
        tokio::join!(transfer.discard(), release);
        assert!(!stage.exists());
        assert!(!root.path().join("export.bin").exists());
        assert_eq!(fs::read(sentinel).unwrap(), b"unrelated");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn stop_waits_for_a_slow_native_download_marker_before_releasing_the_stage() {
        use std::time::Duration;
        let root = tempfile::tempdir().unwrap();
        let action = BrowserAction::Download {
            target: BrowserTarget {
                tab_id: "tab".into(),
                observation_id: "obs".into(),
                revision: 1,
            },
            element_id: "link".into(),
            path: "cancelled.bin".into(),
        };
        let (file, transfer) = prepare(&action, root.path(), &CancellationToken::new())
            .await
            .unwrap()
            .unwrap();
        let stage = Path::new(&file).parent().unwrap();
        let marker = stage.join("download.native.part.active");
        fs::write(&marker, b"").unwrap();
        let discard = transfer.discard();
        tokio::pin!(discard);
        // Native cancellation has returned, but the host still owns this stage.
        assert!(
            tokio::time::timeout(Duration::from_millis(1300), &mut discard)
                .await
                .is_err()
        );
        fs::remove_file(marker).unwrap();
        tokio::time::timeout(Duration::from_secs(2), discard)
            .await
            .expect("cleanup must finish after the marker is released");
        assert!(!stage.exists());
        assert!(!root.path().join("cancelled.bin").exists());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn abandoned_empty_stage_waits_for_a_late_native_partial_and_held_directory() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir().unwrap();
        let action = BrowserAction::Download {
            target: BrowserTarget {
                tab_id: "tab".into(),
                observation_id: "image".into(),
                revision: 1,
            },
            element_id: "element".into(),
            path: "final.bin".into(),
        };
        let (file, transfer) = prepare(&action, root.path(), &CancellationToken::new())
            .await
            .unwrap()
            .unwrap();
        let stage = Path::new(&file).parent().unwrap();
        let holder = fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .custom_flags(0x02000000)
            .open(stage)
            .unwrap();
        let part = stage.join("download.late.part");
        let release = async {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            assert!(stage.is_dir());
            fs::write(&part, b"synthetic late part").unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            fs::remove_file(&part).unwrap();
            drop(holder);
        };
        tokio::join!(transfer.discard(), release);
        assert!(!stage.exists());
        assert!(!root.path().join("final.bin").exists());
    }

    #[tokio::test]
    async fn upload_snapshot_has_the_original_bytes_and_releases_its_private_file() {
        let root = tempfile::tempdir().unwrap();
        let name = "作品.bin";
        let source = root.path().join(name);
        fs::write(&source, [0, 128, 255]).unwrap();
        let action = BrowserAction::Upload {
            target: BrowserTarget {
                tab_id: "t".into(),
                observation_id: "o".into(),
                revision: 1,
            },
            origin: "https://example.test".into(),
            element_id: "e".into(),
            path: name.into(),
        };
        let cancel = CancellationToken::new();
        let (staged, guard) = prepare(&action, root.path(), &cancel)
            .await
            .unwrap()
            .unwrap();
        fs::write(&source, b"changed").unwrap();
        assert_eq!(fs::read(&staged).unwrap(), [0, 128, 255]);
        assert_eq!(Path::new(&staged).file_name().unwrap(), name);
        drop(guard);
        assert!(!Path::new(&staged).exists());
        cancel.cancel();
        assert!(prepare(&action, root.path(), &cancel).await.is_err());
    }
}
