use crate::{Result, session::SessionStore};
use base64::{Engine, engine::general_purpose::STANDARD};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use image::{ImageFormat, ImageReader};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read, Write},
    path::{Component, Path, PathBuf},
};

const IMAGE_LIMIT: u64 = 20 * 1024 * 1024;
const RECEIPT_LIMIT: u64 = 16 * 1024;

fn path_key(path: &Path) -> Option<String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return None;
    }
    let text = path.to_str()?;
    #[cfg(windows)]
    {
        let text = if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
            format!("\\\\{unc}")
        } else {
            text.strip_prefix("\\\\?\\").unwrap_or(text).to_owned()
        };
        Some(text.replace('\\', "/").trim_end_matches('/').to_lowercase())
    }
    #[cfg(not(windows))]
    Some(text.trim_end_matches('/').to_owned())
}

pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    match (path_key(left), path_key(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

fn root_directory(root: &Path) -> Result<Dir> {
    if path_key(root).is_none() {
        return Err("Computer Use data root must be an absolute path without traversal.".into());
    }
    let mut anchor = PathBuf::new();
    let mut directory = None;
    for component in root.components() {
        match component {
            Component::Prefix(_) => anchor.push(component.as_os_str()),
            Component::RootDir => {
                anchor.push(component.as_os_str());
                directory = Some(Dir::open_ambient_dir(
                    &anchor,
                    cap_std::ambient_authority(),
                )?);
            }
            Component::Normal(name) => {
                directory = Some(
                    directory
                        .ok_or("Computer Use data root has no anchor.")?
                        .open_dir_nofollow(name)?,
                );
            }
            _ => return Err("Computer Use data root contains traversal.".into()),
        }
    }
    directory.ok_or_else(|| "Computer Use data root is missing.".into())
}

fn image_id(filename: &str) -> Result<&str> {
    let id = filename
        .strip_suffix(".png")
        .ok_or("Computer Use preview requires a generated PNG filename.")?;
    let suffix = id
        .strip_prefix("img-")
        .ok_or("Invalid Computer Use image identifier.")?;
    if suffix.len() != 32
        || !suffix
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err("Invalid Computer Use image identifier.".into());
    }
    Ok(id)
}

fn read_file(directory: &Dir, filename: &str, limit: u64) -> Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    let file = directory.open_with(filename, &options)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(
            "Computer Use preview file is not a regular file within its size limit.".into(),
        );
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("Computer Use preview file exceeds its size limit.".into());
    }
    Ok(bytes)
}

pub(crate) fn save_computer_image_receipt(
    root: &Path,
    filename: &str,
    receipt: &Value,
) -> Result<()> {
    let id = image_id(filename)?;
    if receipt["schema"] != "reverie.computer-image.v1"
        || receipt["image_id"] != id
        || receipt["filename"] != filename
    {
        return Err("Computer Use image receipt identity is invalid.".into());
    }
    let encoded = serde_json::to_vec(receipt)?;
    if encoded.len() as u64 > RECEIPT_LIMIT {
        return Err("Computer Use image receipt exceeds its size limit.".into());
    }
    let directory = root_directory(root)?.open_dir_nofollow("computer-use")?;
    let mut options = OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = directory.open_with(format!("{id}.receipt.json"), &options)?;
    file.write_all(&encoded)?;
    file.sync_all()?;
    Ok(())
}

pub(crate) fn resolve(
    root: &Path,
    project: &Path,
    assistant: bool,
    payload: &Value,
    store: &SessionStore,
) -> Result<Value> {
    let requested = payload["file"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or("file is required.")?;
    let requested = Path::new(requested);
    let filename = requested
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Image filename is invalid.")?;
    let id = image_id(filename)?;
    let path = root.join("computer-use").join(filename);
    if !same_path(requested, &path) {
        return Err(
            "Computer Use image is outside the current owner's generated image directory.".into(),
        );
    }
    let directory = root_directory(root)?.open_dir_nofollow("computer-use")?;
    let encoded = read_file(&directory, &format!("{id}.receipt.json"), RECEIPT_LIMIT)
        .map_err(|error| format!("Computer Use image has unverifiable provenance: {error}"))?;
    let receipt: Value = serde_json::from_slice(&encoded)?;
    let expected_assistant = if assistant { json!("aio") } else { Value::Null };
    if receipt["schema"] != "reverie.computer-image.v1"
        || receipt["image_id"] != id
        || receipt["filename"] != filename
        || receipt.get("assistant_id") != Some(&expected_assistant)
        || !receipt["project_root"]
            .as_str()
            .is_some_and(|owner| same_path(Path::new(owner), project))
    {
        return Err("Computer Use image receipt belongs to a different owner or image.".into());
    }
    for (key, expected) in [
        ("sessionId", "session_id"),
        ("runId", "run_id"),
        ("assistantId", "assistant_id"),
    ] {
        if payload
            .get(key)
            .is_some_and(|value| value != &receipt[expected])
        {
            return Err(format!("Computer Use image does not match requested {key}.").into());
        }
    }
    store.verify_computer_image_run(&receipt)?;
    let bytes = read_file(&directory, filename, IMAGE_LIMIT)?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if receipt["sha256"] != digest || receipt["byte_length"].as_u64() != Some(bytes.len() as u64) {
        return Err("Computer Use image content no longer matches its receipt.".into());
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Computer Use preview requires a PNG image.".into());
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode()?;
    Ok(
        json!({"path":path,"image_id":id,"sha256":digest,"byte_length":bytes.len(),
        "mime_type":"image/png","image_base64":STANDARD.encode(&bytes),
        "session_id":receipt["session_id"],"run_id":receipt["run_id"],"assistant_id":receipt["assistant_id"]}),
    )
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod tests;
