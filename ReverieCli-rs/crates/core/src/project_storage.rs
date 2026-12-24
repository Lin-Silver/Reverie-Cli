use crate::{Kernel, Result, config};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

fn owner_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(value) = text.strip_prefix("\\\\?\\UNC\\") {
            return PathBuf::from(format!("\\\\{value}"));
        }
        if let Some(value) = text.strip_prefix("\\\\?\\") {
            return PathBuf::from(value);
        }
    }
    path.to_owned()
}

fn digest_name(project: &Path) -> String {
    let prefix: String = config::project_name(project).chars().take(102).collect();
    let identity = config::workspace_metadata(project);
    format!("{prefix}--{}", identity["workspace_id"].as_str().unwrap())
}

fn name_matches(expected: &str, actual: &str) -> bool {
    expected == actual
        || (cfg!(windows)
            && expected
                .trim_end_matches(['.', ' '])
                .eq_ignore_ascii_case(actual.trim_end_matches(['.', ' '])))
}

pub(crate) fn owner(base: &Path, known: Option<&Path>) -> Result<PathBuf> {
    let actual = base
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut candidates = Vec::new();
    let mut identities = Vec::new();
    if let Some(project) = known {
        candidates.push(owner_path(project));
    }
    let metadata_path = base.join("project_metadata.json");
    if metadata_path.is_file() {
        let metadata: Value = serde_json::from_slice(&fs::read(metadata_path)?)?;
        let project = metadata["project_path"]
            .as_str()
            .filter(|path| !path.is_empty())
            .ok_or("Project storage metadata is missing its owner path.")?;
        if !metadata["project_data_name"]
            .as_str()
            .is_some_and(|name| name_matches(name, actual))
        {
            return Err("Project storage metadata directory does not match its owner.".into());
        }
        candidates.push(owner_path(Path::new(project)));
    }
    let mut add_metadata = |metadata: &Value| -> Result<()> {
        let identity = metadata["workspace_id"]
            .as_str()
            .filter(|id| !id.is_empty());
        if let Some(id) = identity {
            identities.push(id.to_owned());
        }
        if let Some(project) = metadata["workspace_path"]
            .as_str()
            .filter(|path| !path.is_empty())
        {
            let project = owner_path(Path::new(project));
            if let Some(id) = identity
                && config::workspace_metadata(&project)["workspace_id"] != id
            {
                return Err("Conversation owner path and workspace identity conflict.".into());
            }
            candidates.push(project);
        }
        Ok(())
    };
    let database = base.join("conversations.sqlite3");
    if database.is_file() && database.metadata()?.len() > 0 {
        let db = Connection::open_with_flags(
            database.canonicalize()?,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(Duration::from_secs(10))?;
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='conversations')", [], |row| row.get(0)
        )?;
        if exists {
            let mut statement = db.prepare("SELECT metadata FROM conversations")?;
            for encoded in statement.query_map([], |row| row.get::<_, String>(0))? {
                add_metadata(&serde_json::from_str::<Value>(&encoded?)?)?;
            }
        }
    }
    let sessions = base.join("sessions");
    if sessions.is_dir() {
        for entry in fs::read_dir(sessions)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                let legacy: Value = serde_json::from_slice(&fs::read(path)?)?;
                add_metadata(&legacy["metadata"])?;
            }
        }
    }
    let context = base.join("context/rust-3.0.sqlite3");
    if context.is_file() && context.metadata()?.len() > 0 {
        let db =
            Connection::open_with_flags(context.canonicalize()?, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(10))?;
        let root: String =
            db.query_row("SELECT root FROM state WHERE id=1", [], |row| row.get(0))?;
        if !root.is_empty() {
            candidates.push(owner_path(Path::new(&root)));
        }
    }
    let owner = candidates
        .first()
        .ok_or("Project storage owner is unknown.")?;
    if candidates.iter().any(|candidate| !candidate.is_absolute()) {
        return Err("Project storage owner path must be absolute.".into());
    }
    let identity = config::workspace_metadata(owner)["workspace_id"].clone();
    if candidates
        .iter()
        .any(|candidate| config::workspace_metadata(candidate)["workspace_id"] != identity)
    {
        return Err("Project storage has conflicting owner paths.".into());
    }
    if identities.iter().any(|id| identity != id.as_str()) {
        return Err("Conversation owner path and workspace identity conflict.".into());
    }
    if !name_matches(&config::project_name(owner), actual)
        && !name_matches(&digest_name(owner), actual)
    {
        return Err("Project storage directory does not match its owner path.".into());
    }
    Ok(owner.clone())
}

impl Kernel {
    /// Discover a reviewable project allocation without opening SQLite, selecting a
    /// workspace, reading conversation records or making any changes.
    pub(crate) fn preview_project_data_deletion(
        &self,
        payload: &Value,
    ) -> Result<(&'static str, Value)> {
        let raw = Path::new(crate::string(payload, "projectRoot")?);
        if !raw.is_absolute() {
            return Err("The preview requires an absolute project path.".into());
        }
        let project = config::verify_recorded_project(raw)?
            .ok_or("The project path does not match its current directory.")?;
        let (status, records) = deletion_storage_preview(&self.app_root, &project)?;
        Ok((
            "project.deletion-preview",
            json!({
                "project_root": project,
                "storage_status": status,
                "observed_records": records,
                "can_delete": false,
            }),
        ))
    }
}

type DeletionStoragePreview = (&'static str, Vec<&'static str>);

fn deletion_storage_preview(app: &Path, project: &Path) -> Result<DeletionStoragePreview> {
    // Only inspect bounded directory markers inside the trusted app root.
    // This is not authorization to move or delete any data.
    let mut dir = Dir::open_ambient_dir(app, cap_std::ambient_authority())?;
    for component in [".reverie", "projects"] {
        dir = match dir.open_dir_nofollow(component) {
            Ok(next) => next,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(("no_owned_allocation", Vec::new()));
            }
            Err(error) => return Err(error.into()),
        };
    }
    let mut owned = 0usize;
    let mut unverified = false;
    let mut records = Vec::new();
    for name in [digest_name(project), config::project_name(project)] {
        let allocation = match dir.open_dir_nofollow(&name) {
            Ok(allocation) => allocation,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No).nonblock(true);
        let marker = match allocation.open_with("project_metadata.json", &options) {
            Ok(marker) => marker,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                unverified = true;
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let metadata = marker.metadata()?;
        if !metadata.is_file() || metadata.len() > 8_192 {
            return Err("The project marker is not a small regular file.".into());
        }
        let mut bytes = Vec::new();
        marker.take(8_193).read_to_end(&mut bytes)?;
        if bytes.len() > 8_192 {
            return Err("The project marker changed or exceeded its size limit.".into());
        }
        let marker: Value = serde_json::from_slice(&bytes)?;
        let path = marker["project_path"].as_str().map(Path::new);
        if marker["schema"] != "reverie.project_storage.v4"
            || !marker["project_data_name"]
                .as_str()
                .is_some_and(|actual| name_matches(&name, actual))
            || path.is_none_or(|path| !path.is_absolute())
        {
            unverified = true;
            continue;
        }
        if path.is_some_and(|path| owner_path(path) == project) {
            owned += 1;
            let (observed, unsafe_entry) = deletion_record_categories(&allocation)?;
            records = observed;
            unverified |= unsafe_entry;
        }
    }
    Ok(match (owned, unverified) {
        (2.., _) => ("ambiguous_allocation", Vec::new()),
        (_, true) => ("unverified_allocation", Vec::new()),
        (1, false) => ("owned_marker", records),
        (0, false) => ("no_owned_allocation", Vec::new()),
    })
}

fn deletion_record_categories(allocation: &Dir) -> Result<(Vec<&'static str>, bool)> {
    // These are known project data categories, not deletion targets. Inspect
    // only the top-level entries themselves; never open a conversation DB or
    // traverse a user's workspace, even if a link uses a recognized name.
    let names = [
        ("conversations.sqlite3", "sessions", false),
        ("sessions", "sessions", true),
        ("context", "context", true),
        ("memory", "memory", true),
        ("views", "views", true),
        ("config.json", "settings", false),
    ];
    let mut records = Vec::new();
    let mut unsafe_entry = false;
    for (path, category, directory) in names {
        let metadata = match allocation.symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        let verified = !metadata.file_type().is_symlink()
            && if directory {
                metadata.is_dir() && allocation.open_dir_nofollow(path).is_ok()
            } else {
                metadata.is_file()
            };
        if !verified {
            unsafe_entry = true;
        } else if !records.contains(&category) {
            records.push(category);
        }
    }
    Ok((records, unsafe_entry))
}

fn claim(base: &Path, project: &Path) -> io::Result<()> {
    fs::create_dir_all(base)?;
    // tempfile also needs the verbatim Windows parent for deeply nested execution storage.
    #[cfg(windows)]
    let base = base.canonicalize()?;
    config::atomic_json(
        &base.join("project_metadata.json"),
        &json!({
            "schema":"reverie.project_storage.v4", "project_path":project,
            "project_data_name":base.file_name().unwrap().to_string_lossy()
        }),
    )
    .map_err(|error| {
        io::Error::other(format!(
            "Cannot claim project storage at {}: {error}",
            base.display()
        ))
    })
}

/// Read an existing allocation without claiming an empty workspace or taking the writer lock.
pub(crate) fn find_existing(parent: &Path, project: &Path) -> Result<Option<PathBuf>> {
    find_owned_allocation(parent, project, true, false)
}

/// Exports require an exact owner path; the legacy case-folded ID alone is not proof.
pub(crate) fn find_existing_exact(parent: &Path, project: &Path) -> Result<Option<PathBuf>> {
    find_owned_allocation(parent, project, true, true)
}

/// LSP authorizations can exist before the first conversation is created.
pub(crate) fn find_owned_data(parent: &Path, project: &Path) -> Result<Option<PathBuf>> {
    find_owned_allocation(parent, project, false, false)
}

fn find_owned_allocation(
    parent: &Path,
    project: &Path,
    require_conversation: bool,
    exact_owner: bool,
) -> Result<Option<PathBuf>> {
    let project = config::canonical_project(project)?;
    let parent = match parent.canonicalize() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let workspace_id = config::workspace_metadata(&project)["workspace_id"].clone();
    for candidate in [
        parent.join(digest_name(&project)),
        parent.join(config::project_name(&project)),
    ] {
        let resolved = match candidate.canonicalize() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        if resolved.parent() != Some(parent.as_path()) || !resolved.is_dir() {
            return Err("Invalid stored project directory.".into());
        }
        let database = resolved.join("conversations.sqlite3");
        match database.canonicalize() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let metadata = resolved.join("project_metadata.json");
                if require_conversation
                    || !metadata
                        .symlink_metadata()
                        .is_ok_and(|entry| entry.file_type().is_file())
                {
                    continue;
                }
            }
            Ok(canonical) if canonical == database && database.is_file() => {}
            _ => return Err("Invalid stored conversation database.".into()),
        }
        if exact_owner {
            crate::session::SessionStore::check_closed_export_schema(&database)?;
        }
        let found = owner(&resolved, None)?;
        let same_owner = if exact_owner {
            found == project
        } else {
            config::workspace_metadata(&found)["workspace_id"] == workspace_id
        };
        if same_owner {
            return Ok(Some(resolved));
        }
    }
    Ok(None)
}

pub(crate) fn resolve(parent: &Path, project: &Path) -> io::Result<PathBuf> {
    let project = config::canonical_project(project)?;
    fs::create_dir_all(parent)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(parent.join(".project-storage.lock"))?;
    lock.lock()?;
    let inspect = |base: &Path| {
        owner(base, None).map_err(|error| {
            io::Error::other(format!(
                "Project storage at {} cannot be resolved: {error}",
                base.display()
            ))
        })
    };
    let same_owner = |owner: &Path| {
        config::workspace_metadata(owner)["workspace_id"]
            == config::workspace_metadata(&project)["workspace_id"]
    };
    // Prefer an existing allocation even if its original collision has since disappeared.
    let digest = parent.join(digest_name(&project));
    if digest.try_exists()? {
        if !same_owner(&inspect(&digest)?) {
            return Err(io::Error::other(format!(
                "Project storage at {} belongs to another project.",
                digest.display()
            )));
        }
        return Ok(digest);
    }
    let legacy = parent.join(config::project_name(&project));
    if legacy.try_exists()? {
        let existing = config::canonical_project(&legacy)?;
        if fs::read_dir(&existing)?.next().transpose()?.is_some() {
            if same_owner(&inspect(&existing)?) {
                return Ok(existing);
            }
            claim(&digest, &project)?;
            return Ok(digest);
        }
    }
    claim(&legacy, &project)?;
    config::canonical_project(&legacy)
}
