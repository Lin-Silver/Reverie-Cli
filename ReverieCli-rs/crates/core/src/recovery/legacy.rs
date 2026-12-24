//! Read-only diagnostics for Python 2.5.5 checkpoints (070fa25).
//! OperationHistory.save took a caller-supplied path. No implicit operation
//! source can be inferred from a checkpoint, a file name or a nearby backup.

use super::digest;
use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, Metadata, OpenOptions};
use chrono::NaiveDateTime;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{io::Read, path::Path};

const SCAN_LIMIT: usize = 2048;
const REPORT_LIMIT: usize = 100;
const META_LIMIT: u64 = 64 * 1024;
const MESSAGES_LIMIT: u64 = 4 * 1024 * 1024;
const BYTE_LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
struct MetadataRecord {
    id: String,
    session_id: String,
    created_at: String,
    message_count: usize,
    #[serde(default)]
    file_checkpoints: Vec<String>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
}

fn linked(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_fs_ext::OsMetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

fn directory(parent: &Dir, name: &Path) -> Option<Dir> {
    let child = parent.open_dir_nofollow(name).ok()?;
    (!linked(&child.dir_metadata().ok()?)).then_some(child)
}

// The caller has already selected a session in this database. Reopen only
// the fixed components of its allocation relative to the trusted app root.
fn checkpoint_root(app: &Path, database: &Path) -> Option<Dir> {
    let base = database.parent()?;
    if !database.is_absolute() || database.file_name()? != "conversations.sqlite3" {
        return None;
    }
    let root = super::files::checked_root(app).ok()?;
    // SessionStore canonicalizes Windows paths, which may add a verbatim prefix.
    // Do not canonicalize the allocation here, as this would follow links.
    let relative = base
        .strip_prefix(&root)
        .or_else(|_| base.strip_prefix(app))
        .ok()?;
    if relative != Path::new(".reverie/aio")
        && relative.parent() != Some(Path::new(".reverie/projects"))
    {
        return None;
    }
    let mut data = Dir::open_ambient_dir(root, cap_std::ambient_authority()).ok()?;
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            return None;
        };
        data = directory(&data, Path::new(name))?;
    }
    let metadata = data.symlink_metadata("conversations.sqlite3").ok()?;
    if linked(&metadata) || !metadata.is_file() {
        return None;
    }
    directory(&data, Path::new("checkpoints"))
}

fn read_record(
    dir: &Dir,
    name: &str,
    limit: u64,
    budget: &mut u64,
) -> Result<Vec<u8>, &'static str> {
    let entry = dir
        .symlink_metadata(name)
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => "missing",
            _ => "unreadable",
        })?;
    if linked(&entry) || !entry.is_file() {
        return Err("unsafe");
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No).nonblock(true);
    let file = dir.open_with(name, &options).map_err(|_| "unreadable")?;
    let metadata = file.metadata().map_err(|_| "unreadable")?;
    if linked(&metadata) || !metadata.is_file() || metadata.nlink() != 1 {
        return Err("unsafe");
    }
    if metadata.len() > limit {
        return Err("oversize");
    }
    if metadata.len() > *budget {
        return Err("budget");
    }
    let mut bytes = Vec::new();
    file.take(metadata.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "unreadable")?;
    *budget = budget.saturating_sub(bytes.len() as u64);
    if bytes.len() as u64 != metadata.len() {
        return Err("changed");
    }
    Ok(bytes)
}

/// Called only on explicit inspection. The result stays separate from native
/// checkpoint IDs, rollback eligibility, revisions and the current session.
pub(crate) fn inspect(app: &Path, database: &Path, session_id: &str) -> Option<Value> {
    if session_id.is_empty() {
        return None;
    }
    let root = checkpoint_root(app, database)?;
    let mut budget = BYTE_LIMIT;
    let mut selected = Vec::new();
    let mut truncated = false;
    for (index, entry) in root.entries().ok()?.enumerate() {
        if index == SCAN_LIMIT {
            truncated = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if id.len() != 8 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let Some(dir) = directory(&root, Path::new(&id)) else {
            continue;
        };
        let bytes = match read_record(&dir, "meta.json", META_LIMIT, &mut budget) {
            Ok(bytes) => bytes,
            Err("budget") => {
                truncated = true;
                break;
            }
            Err(_) => continue,
        };
        // Never disclose IDs, timestamps or errors for an unbound record.
        let Ok(record) = serde_json::from_slice::<MetadataRecord>(&bytes) else {
            continue;
        };
        if record.session_id != session_id
            || record.id != id
            || !matches!(record.created_at.len(), 19 | 26)
            || NaiveDateTime::parse_from_str(&record.created_at, "%Y-%m-%dT%H:%M:%S%.f").is_err()
        {
            continue;
        }
        selected.push((record, digest(&bytes)));
    }
    if selected.is_empty() && !truncated {
        return None;
    }
    selected.sort_by(|(a, _), (b, _)| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    truncated |= selected.len() > REPORT_LIMIT;
    let mut checkpoints = Vec::new();
    for (record, meta_hash) in selected.into_iter().take(REPORT_LIMIT) {
        let mut diagnostics = vec!["legacy_operation_chain_unverified".to_owned()];
        diagnostics.push(
            if record.file_checkpoints.is_empty() {
                "legacy_file_association_missing"
            } else {
                // A standalone FileCheckpoint has no owner, after image or mode.
                // Its caller-provided ID must never become a filesystem path.
                "legacy_file_snapshots_unverified"
            }
            .to_owned(),
        );
        let messages = (|| {
            let dir = directory(&root, Path::new(&record.id)).ok_or("changed")?;
            let meta = read_record(&dir, "meta.json", META_LIMIT, &mut budget)?;
            if digest(&meta) != meta_hash {
                return Err("changed");
            }
            read_record(&dir, "messages.json", MESSAGES_LIMIT, &mut budget)
        })();
        let message_hash = match messages {
            Ok(bytes) => {
                match serde_json::from_slice::<Vec<Message>>(&bytes) {
                    Ok(rows) if rows.iter().all(|row| !row.role.trim().is_empty()) => {
                        if rows.len() != record.message_count {
                            diagnostics.push("legacy_message_count_mismatch".to_owned());
                        }
                    }
                    _ => diagnostics.push("legacy_messages_invalid".to_owned()),
                }
                Some(digest(&bytes))
            }
            Err(reason) => {
                truncated |= reason == "budget";
                diagnostics.push(format!("legacy_messages_{reason}"));
                None
            }
        };
        checkpoints.push(json!({
            "id":record.id, "created_at":record.created_at,"message_count":record.message_count,
            "source_sha256":{"meta":meta_hash,"messages":message_hash},
            "recoverable":false, "diagnostics":diagnostics,
        }));
    }
    Some(
        json!({"session_id":session_id,"recoverable":false,"truncated":truncated,"checkpoints":checkpoints}),
    )
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;
