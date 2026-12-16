use crate::{Result, config};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs, io,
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
