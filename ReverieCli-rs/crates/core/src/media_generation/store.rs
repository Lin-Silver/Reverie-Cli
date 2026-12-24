use super::*;
use crate::Result;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Component, Path},
};

pub(super) const IMAGE_LIMIT: usize = 20 * 1024 * 1024;
pub(super) const VIDEO_LIMIT: usize = 256 * 1024 * 1024;
const RECORD_LIMIT: usize = 1024 * 1024;

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn directory(root: &Path) -> Result<Dir> {
    if !root.is_absolute() {
        return Err("Media root must be absolute.".into());
    }
    let mut anchor = PathBuf::new();
    let mut opened = None;
    for component in root.components() {
        match component {
            Component::Prefix(_) => anchor.push(component.as_os_str()),
            Component::RootDir => {
                anchor.push(component.as_os_str());
                opened = Some(Dir::open_ambient_dir(
                    &anchor,
                    cap_std::ambient_authority(),
                )?);
            }
            Component::Normal(name) => {
                opened = Some(
                    opened
                        .ok_or("Media root has no anchor.")?
                        .open_dir_nofollow(name)?,
                );
            }
            _ => return Err("Media root contains traversal.".into()),
        }
    }
    opened.ok_or_else(|| "Media root is missing.".into())
}

pub(super) fn validate_identity(identity: &MediaIdentity) -> Result<()> {
    for value in [&identity.session_id, &identity.run_id, &identity.call_id] {
        if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
            return Err("Media calls require a real session, run and call identity.".into());
        }
    }
    if identity
        .assistant_id
        .as_deref()
        .is_some_and(|id| id != "aio")
    {
        return Err("Unknown media assistant scope.".into());
    }
    directory(&identity.project_root)?;
    directory(&identity.execution_root)?;
    directory(&identity.data_root)?;
    Ok(())
}

pub(super) fn relative_parts(path: &str) -> Result<Vec<&str>> {
    if path.is_empty() || path.len() > 1024 || path.contains('\\') {
        return Err("Media output requires a portable relative path using '/'.".into());
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() > 32 {
        return Err("Media output path has too many components.".into());
    }
    for name in &parts {
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        let reserved = [
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        ]
        .contains(&stem.as_str());
        if name.is_empty()
            || *name == "."
            || *name == ".."
            || name.len() > 180
            || name.ends_with(['.', ' '])
            || reserved
            || name
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err("Media output path contains an unsafe component.".into());
        }
    }
    Ok(parts)
}

fn child(parent: &Dir, name: &str, create: bool) -> Result<Dir> {
    if create {
        match parent.create_dir(name) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                return Err(error.into());
            }
            _ => {}
        }
    }
    Ok(parent.open_dir_nofollow(name)?)
}

fn open_relative(root: &Path, path: &str, create: bool) -> Result<Dir> {
    let mut opened = directory(root)?;
    for name in relative_parts(path)? {
        opened = child(&opened, name, create)?;
    }
    Ok(opened)
}

pub(super) fn preflight_output(identity: &MediaIdentity, output: &str) -> Result<()> {
    let mut opened = directory(&identity.execution_root)?;
    for name in relative_parts(output)? {
        match opened.open_dir_nofollow(name) {
            Ok(next) => opened = next,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn options(write: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    options.follow(FollowSymlinks::No);
    if write {
        options.write(true).create_new(true);
    } else {
        options.read(true);
    }
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn read(directory: &Dir, filename: &str, limit: usize) -> Result<Vec<u8>> {
    let file = directory.open_with(filename, &options(false))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err("Media file is not a regular file within its size limit.".into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("Media file exceeds its size limit.".into());
    }
    Ok(bytes)
}

fn write_new(directory: &Dir, filename: &str, bytes: &[u8]) -> Result<()> {
    let mut file = directory.open_with(filename, &options(true))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn call_name(identity: &MediaIdentity) -> Result<String> {
    Ok(format!(
        "call-{}.json",
        digest(&serde_json::to_vec(identity)?)
    ))
}

fn encoded_state(outcome: &MediaOutcome) -> Result<Vec<u8>> {
    let mut state = outcome.clone();
    state.create_response = None;
    state.raw_response = None;
    let mut value = serde_json::to_value(state)?;
    value["schema"] = json!("reverie.media-call.v1");
    Ok(serde_json::to_vec(&value)?)
}

pub(super) struct CallStore {
    directory: Dir,
    filename: String,
}

impl CallStore {
    pub(super) fn reserve(outcome: &MediaOutcome) -> Result<Self> {
        let directory = child(
            &directory(&outcome.identity.data_root)?,
            "media-generation",
            true,
        )?;
        let filename = call_name(&outcome.identity)?;
        let mut interrupted = outcome.clone();
        interrupted.status = MediaStatus::Interrupted;
        interrupted.delivery = MediaDelivery::Unknown;
        interrupted.issue = Some(MediaIssue {
            code: "interrupted_delivery_must_be_reconciled".into(),
            http_status: None,
        });
        let bytes = encoded_state(&interrupted)?;
        write_new(&directory, &filename, &bytes).map_err(|error| {
            if error.downcast_ref::<std::io::Error>().is_some_and(|error| error.kind() == std::io::ErrorKind::AlreadyExists) {
                "Media call is already recorded; inspect its state and reconcile delivery before any new generation.".into()
            } else { error }
        })?;
        Ok(Self {
            directory,
            filename,
        })
    }

    pub(super) fn save(&self, outcome: &MediaOutcome) -> Result<()> {
        let bytes = encoded_state(outcome)?;
        let temporary = format!(".{}.tmp", uuid::Uuid::new_v4().simple());
        let result = (|| -> Result<()> {
            write_new(&self.directory, &temporary, &bytes)?;
            self.directory
                .rename(&temporary, &self.directory, &self.filename)?;
            if read(&self.directory, &self.filename, RECORD_LIMIT)? != bytes {
                return Err("Media call state failed byte readback.".into());
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = self.directory.remove_file(&temporary);
        }
        result
    }
}

pub(super) fn persist(
    identity: &MediaIdentity,
    kind: MediaKind,
    output: &str,
    index: usize,
    bytes: &[u8],
) -> Result<MediaArtifact> {
    let (extension, mime_type) = media_format(kind, bytes)?;
    let directory = open_relative(&identity.execution_root, output, true)?;
    let name = format!(
        "media-{}-{index:02}.{extension}",
        digest(&serde_json::to_vec(identity)?)
    );
    let relative_path = format!("{output}/{name}");
    let artifact = MediaArtifact {
        path: identity.execution_root.join(&relative_path),
        relative_path,
        mime_type: mime_type.to_owned(),
        sha256: digest(bytes),
        byte_length: bytes.len() as u64,
    };
    write_new(&directory, &name, bytes)?;
    if read(&directory, &name, bytes.len())? != bytes {
        return Err("Generated media failed byte readback.".into());
    }
    let receipt = serde_json::to_vec(
        &json!({"schema":"reverie.media-artifact.v1","identity":identity,"artifact":artifact}),
    )?;
    write_new(&directory, &format!("{name}.receipt.json"), &receipt)?;
    if read_artifact(identity, &artifact)? != bytes {
        return Err("Generated media failed receipt readback.".into());
    }
    Ok(artifact)
}

pub(super) fn media_format(kind: MediaKind, bytes: &[u8]) -> Result<(&'static str, &'static str)> {
    if kind == MediaKind::Video {
        if bytes.len() >= 24 && bytes.len() <= VIDEO_LIMIT && bytes.get(4..8) == Some(b"ftyp") {
            return Ok(("mp4", "video/mp4"));
        }
    } else if !bytes.is_empty() && bytes.len() <= IMAGE_LIMIT {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let mut reader = image::ImageReader::with_format(
                std::io::Cursor::new(bytes),
                image::ImageFormat::Png,
            );
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(16384);
            limits.max_image_height = Some(16384);
            limits.max_alloc = Some(256 * 1024 * 1024);
            reader.limits(limits);
            reader.decode()?;
            return Ok(("png", "image/png"));
        }
        if bytes.len() >= 4
            && bytes.starts_with(&[0xff, 0xd8, 0xff])
            && bytes.ends_with(&[0xff, 0xd9])
        {
            return Ok(("jpg", "image/jpeg"));
        }
        if bytes.len() >= 20 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            return Ok(("webp", "image/webp"));
        }
    }
    Err("Generated media has an unsupported signature or invalid size.".into())
}

pub fn read_artifact(identity: &MediaIdentity, artifact: &MediaArtifact) -> Result<Vec<u8>> {
    validate_identity(identity)?;
    let parts = relative_parts(&artifact.relative_path)?;
    let (filename, parents) = parts
        .split_last()
        .ok_or("Media artifact filename is missing.")?;
    if parents.is_empty() || artifact.path != identity.execution_root.join(&artifact.relative_path)
    {
        return Err("Media artifact path does not match its execution root.".into());
    }
    let directory = open_relative(&identity.execution_root, &parents.join("/"), false)?;
    let receipt: Value = serde_json::from_slice(&read(
        &directory,
        &format!("{filename}.receipt.json"),
        RECORD_LIMIT,
    )?)?;
    if receipt["schema"] != "reverie.media-artifact.v1"
        || receipt["identity"] != serde_json::to_value(identity)?
        || receipt["artifact"] != serde_json::to_value(artifact)?
    {
        return Err("Media artifact receipt belongs to a different call or owner.".into());
    }
    let limit = if artifact.mime_type == "video/mp4" {
        VIDEO_LIMIT
    } else {
        IMAGE_LIMIT
    };
    let bytes = read(&directory, filename, limit)?;
    if bytes.len() as u64 != artifact.byte_length || digest(&bytes) != artifact.sha256 {
        return Err("Media artifact no longer matches its receipt.".into());
    }
    let kind = if artifact.mime_type == "video/mp4" {
        MediaKind::Video
    } else {
        MediaKind::Image
    };
    if media_format(kind, &bytes)?.1 != artifact.mime_type {
        return Err("Media artifact MIME type is invalid.".into());
    }
    Ok(bytes)
}

pub fn read_call(identity: &MediaIdentity) -> Result<Option<MediaOutcome>> {
    validate_identity(identity)?;
    let directory = match directory(&identity.data_root)?.open_dir_nofollow("media-generation") {
        Ok(directory) => directory,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let bytes = match read(&directory, &call_name(identity)?, RECORD_LIMIT) {
        Ok(bytes) => bytes,
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let value: Value = serde_json::from_slice(&bytes)?;
    if value["schema"] != "reverie.media-call.v1"
        || value["identity"] != serde_json::to_value(identity)?
    {
        return Err("Media call record belongs to a different owner or schema.".into());
    }
    let mut outcome: MediaOutcome = serde_json::from_value(value)?;
    if outcome.status == MediaStatus::Running {
        outcome.status = MediaStatus::Interrupted;
        outcome.issue = Some(MediaIssue {
            code: "nonterminal_call_requires_reconciliation".into(),
            http_status: None,
        });
    }
    Ok(Some(outcome))
}

// Keep the low-level readback usable during persist, before the call is final.
pub(crate) fn completed_artifact<'a>(
    outcome: &'a MediaOutcome,
    function: &Value,
    relative_path: &str,
) -> Result<&'a MediaArtifact> {
    if outcome.status != MediaStatus::Completed
        || outcome.delivery != MediaDelivery::Accepted
        || outcome.issue.is_some()
        || outcome.raw_response.is_some()
        || outcome.create_response.is_some()
    {
        return Err("Media call is not a completed accepted delivery.".into());
    }
    let args = function["arguments"]
        .as_str()
        .ok_or("Missing original media arguments.")?;
    let (output, limit, prompt) = match (outcome.kind, function["name"].as_str()) {
        (MediaKind::Image, Some("text_to_image")) => {
            let image: ImageRequest = serde_json::from_str(args)?;
            (image.output_path, image.n, image.prompt)
        }
        (MediaKind::Video, Some("text_to_video")) => {
            let video: VideoRequest = serde_json::from_str(args)?;
            (video.output_path, 1, video.prompt)
        }
        _ => return Err("Generated media tool and call kind differ.".into()),
    };
    relative_parts(&output)?;
    if prompt.trim().is_empty()
        || !(1..=10).contains(&limit)
        || outcome.artifacts.is_empty()
        || outcome.artifacts.len() > limit as usize
    {
        return Err("Media call differs from its declared output contract.".into());
    }
    let key = digest(&serde_json::to_vec(&outcome.identity)?);
    let mut selected = None;
    for (i, artifact) in outcome.artifacts.iter().enumerate() {
        let ext = match (outcome.kind, artifact.mime_type.as_str()) {
            (MediaKind::Image, "image/png") => "png",
            (MediaKind::Image, "image/jpeg") => "jpg",
            (MediaKind::Image, "image/webp") => "webp",
            (MediaKind::Video, "video/mp4") => "mp4",
            _ => return Err("Unexpected generated media type.".into()),
        };
        let expected = format!("{output}/media-{key}-{:02}.{ext}", i + 1);
        if artifact.relative_path != expected
            || artifact.path != outcome.identity.execution_root.join(&expected)
        {
            return Err("Generated media path differs from its original call.".into());
        }
        if expected == relative_path {
            selected = Some(artifact);
        }
    }
    selected.ok_or_else(|| "Artifact is not an original output of this call.".into())
}
