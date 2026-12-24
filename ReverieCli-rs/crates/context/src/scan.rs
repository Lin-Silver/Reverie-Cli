use ignore::WalkBuilder;
use ignore::gitignore::GitignoreBuilder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs;
use std::path::{Component, Path};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

mod git;

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const EXTENSIONS: &[&str] = &[
    "py", "pyi", "pyw", "js", "jsx", "mjs", "cjs", "ts", "tsx", "c", "h", "cpp", "cc", "cxx",
    "hpp", "hh", "hxx", "cs", "rs", "go", "java", "zig", "html", "htm", "css", "scss", "sass",
    "less", "lua", "gd", "md", "mdx", "rst", "txt", "json", "yaml", "yml", "xml", "toml", "ini",
    "cfg", "conf", "shader", "glsl", "hlsl", "vert", "frag", "tscn", "tres", "tmx", "gltf", "obj",
    "svg",
];

const IGNORE_DIRS: &[&str] = &[
    ".git",
    ".reverie",
    ".kernel",
    ".runtime",
    ".cache",
    ".vite-cache",
    "__pycache__",
    "node_modules",
    ".venv",
    "venv",
    "env",
    "dist",
    "build",
    "release",
    "target",
    ".mypy_cache",
    ".pytest_cache",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: i64,
    pub modified_ns: i64,
    #[serde(default)]
    pub content_hash: String,
}

#[derive(Debug, Deserialize)]
pub struct ScanOptions {
    pub extensions: Vec<String>,
    pub rules: Vec<String>,
}

pub fn changes(previous: Vec<FileEntry>, current: Vec<FileEntry>) -> (Vec<FileEntry>, Vec<String>) {
    let mut previous: HashMap<_, _> = previous
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let changed = current
        .into_iter()
        .filter(|entry| previous.remove(&entry.path).as_ref() != Some(entry))
        .collect();
    let mut removed: Vec<String> = previous.into_keys().collect();
    removed.sort_unstable();
    (changed, removed)
}

pub fn default_options(_root: &Path) -> Result<ScanOptions> {
    let rules: Vec<String> = IGNORE_DIRS.iter().map(|name| format!("{name}/")).collect();
    Ok(ScanOptions {
        extensions: EXTENSIONS
            .iter()
            .map(|extension| (*extension).to_owned())
            .collect(),
        rules,
    })
}

fn unix_nanos(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX),
        Err(error) => -i64::try_from(error.duration().as_nanos()).unwrap_or(i64::MAX),
    }
}

pub fn relative_path(path: &Path) -> Result<String> {
    let pieces: Option<Vec<&str>> = path
        .components()
        .map(|component| match component {
            Component::Normal(piece) => piece.to_str(),
            _ => None,
        })
        .collect();
    pieces
        .filter(|pieces| !pieces.is_empty())
        .map(|pieces| pieces.join("/"))
        .ok_or_else(|| format!("Invalid workspace-relative path: {}", path.display()).into())
}

pub fn files(root: &Path, options: &ScanOptions) -> Result<Vec<FileEntry>> {
    files_with_cancel(root, options, &|| false)
}

pub fn files_with_cancel(
    root: &Path,
    options: &ScanOptions,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<FileEntry>> {
    files_with_previous(root, options, None, true, cancelled)
}

pub(crate) fn files_with_previous(
    root: &Path,
    options: &ScanOptions,
    previous: Option<&HashMap<&str, &FileEntry>>,
    hash_changed: bool,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<FileEntry>> {
    let walk = walk(root, options)?;
    let extensions: HashSet<&str> = options
        .extensions
        .iter()
        .map(|item| item.trim_start_matches('.'))
        .collect();
    let now_ns = unix_nanos(SystemTime::now());
    let mut files = Vec::new();
    for item in walk {
        if cancelled() {
            return Err("Context indexing cancelled.".into());
        }
        let entry = item?;
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !extensions.contains(ext.as_str()) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error)
                if error
                    .io_error()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let rel = relative_path(path.strip_prefix(root)?)?;
        let size: i64 = metadata.len().try_into()?;
        let modified_ns = unix_nanos(metadata.modified()?);
        // Classic racy-git guard: only reuse a cached digest when the file's
        // mtime is strictly older than 2 seconds so same-tick writes in tests
        // or rapid edits always re-hash from disk.
        let reused_hash = previous.and_then(|map| {
            map.get(rel.as_str()).and_then(|prev| {
                if prev.size == size
                    && prev.modified_ns == modified_ns
                    && now_ns.saturating_sub(modified_ns) > 2_000_000_000
                    && (metadata.len() > 1024 * 1024 || !prev.content_hash.is_empty())
                {
                    Some(prev.content_hash.clone())
                } else {
                    None
                }
            })
        });
        let content_hash = match reused_hash {
            Some(hash) => hash,
            None if hash_changed && metadata.len() <= 1024 * 1024 => hash_bytes(&fs::read(path)?),
            None => String::new(),
        };
        files.push(FileEntry {
            path: rel,
            size,
            modified_ns,
            content_hash,
        });
    }
    Ok(files)
}

pub struct WatchPaths {
    pub directories: Vec<std::path::PathBuf>,
    pub git_metadata: Vec<std::path::PathBuf>,
}

pub fn watch_directories(
    root: &Path,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<std::path::PathBuf>> {
    Ok(watch_paths(root, cancelled)?.directories)
}

pub fn watch_paths(root: &Path, cancelled: &impl Fn() -> bool) -> Result<WatchPaths> {
    let mut directories = Vec::new();
    let mut git_metadata = Vec::new();
    for entry in walk(root, &default_options(root)?)? {
        if cancelled() {
            return Err("Context directory discovery cancelled.".into());
        }
        let entry = entry?;
        if entry.file_type().is_some_and(|kind| kind.is_dir()) {
            if let Some(metadata) = git::Metadata::read(entry.path()) {
                git_metadata.extend([
                    entry.path().join(".git"),
                    metadata.git_dir.join("commondir"),
                    metadata.common_dir.join("info/exclude"),
                ]);
                for path in [
                    metadata.git_dir,
                    metadata.common_dir.clone(),
                    metadata.common_dir.join("info"),
                ] {
                    if let Some(parent) = path.ancestors().find(|path| path.is_dir()) {
                        directories.push(parent.to_owned());
                    }
                }
            }
            directories.push(entry.into_path());
        }
    }
    Ok(WatchPaths {
        directories,
        git_metadata,
    })
}

pub fn watch_event_relevant(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    let mut components = relative.components();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return false;
        };
        if name == ".git" {
            let remaining = components.as_path();
            return remaining.as_os_str().is_empty()
                || remaining == Path::new("info")
                || remaining == Path::new("info/exclude");
        }
        if IGNORE_DIRS
            .iter()
            .any(|ignored| name == std::ffi::OsStr::new(ignored))
        {
            return false;
        }
    }
    true
}

fn walk(root: &Path, options: &ScanOptions) -> Result<ignore::Walk> {
    let mut builder = GitignoreBuilder::new(root);
    for rule in &options.rules {
        builder.add_line(None, rule)?;
    }
    let ignore = builder.build()?;
    let excludes = Mutex::new(git::Excludes::new(root));
    Ok(WalkBuilder::new(root)
        .follow_links(false)
        .hidden(false)
        .parents(false)
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .add_custom_ignore_filename(".reverieignore")
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |entry| {
            let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
            if entry.depth() != 0
                && ignore
                    .matched_path_or_any_parents(entry.path(), is_dir)
                    .is_ignore()
            {
                return false;
            }
            excludes
                .lock()
                .expect("Context exclude lock was poisoned.")
                .include(entry)
        })
        .build())
}

pub fn hash_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitfile_common_exclude_preserves_workspace_scope_and_negation() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("workspace");
        let common = directory.path().join("common.git");
        let git = common.join("worktrees/workspace");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&git).unwrap();
        fs::create_dir_all(common.join("info")).unwrap();
        fs::write(root.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        fs::write(git.join("commondir"), "../..\n").unwrap();
        fs::write(common.join("info/exclude"), "/source.md\n/kept.md\n").unwrap();
        fs::write(root.join(".gitignore"), "!kept.md\n").unwrap();
        fs::write(root.join("source.md"), "# Excluded workspace source\n").unwrap();
        fs::write(
            root.join("kept.md"),
            "# Explicitly included workspace source\n",
        )
        .unwrap();
        fs::write(common.join("outside.md"), "# Outside the workspace\n").unwrap();

        let paths = files(&root, &default_options(&root).unwrap())
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["kept.md"]);
    }

    #[test]
    fn gitfile_relative_directory_without_commondir_applies_exclude() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("workspace");
        let git = directory.path().join("metadata");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(git.join("info")).unwrap();
        fs::write(root.join(".git"), "gitdir: ../metadata\n").unwrap();
        fs::write(git.join("info/exclude"), "/source.md\n").unwrap();
        fs::write(root.join("source.md"), "# Excluded source\n").unwrap();
        fs::write(root.join("visible.md"), "# Visible source\n").unwrap();

        let paths = files(&root, &default_options(&root).unwrap())
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["visible.md"]);
    }

    #[test]
    fn gitfile_exclude_is_below_workspace_ignore_files_and_prunes_parents() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("workspace");
        let git = directory.path().join("metadata");
        fs::create_dir_all(root.join("pruned")).unwrap();
        fs::create_dir_all(git.join("shared/info")).unwrap();
        fs::write(root.join(".git"), "gitdir: ../metadata\r\n").unwrap();
        fs::write(git.join("commondir"), "shared\r\n").unwrap();
        fs::write(
            git.join("shared/info/exclude"),
            "/hidden.md\n/git.md\n/ignore.md\n/reverie.md\n/pruned/\n",
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "!git.md\n!pruned/keep.md\n").unwrap();
        fs::write(root.join(".ignore"), "!ignore.md\n").unwrap();
        fs::write(root.join(".reverieignore"), "!reverie.md\n").unwrap();
        for name in [
            "hidden.md",
            "git.md",
            "ignore.md",
            "reverie.md",
            "pruned/keep.md",
        ] {
            fs::write(root.join(name), "# Exclude precedence\n").unwrap();
        }
        let paths = files(&root, &default_options(&root).unwrap())
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["git.md", "ignore.md", "reverie.md"]);
    }

    #[test]
    fn gitfile_exclude_does_not_cross_a_nested_repository_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("workspace");
        let git = directory.path().join("metadata");
        fs::create_dir_all(root.join("nested/.git/info")).unwrap();
        fs::create_dir_all(git.join("info")).unwrap();
        fs::write(root.join(".git"), "gitdir: ../metadata\n").unwrap();
        fs::write(git.join("info/exclude"), "/hidden.md\n/nested/source.md\n").unwrap();
        fs::write(root.join("nested/.git/info/exclude"), "/hidden.md\n").unwrap();
        for name in ["hidden.md", "nested/hidden.md", "nested/source.md"] {
            fs::write(root.join(name), "# Repository boundary\n").unwrap();
        }
        let paths = files(&root, &default_options(&root).unwrap())
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        assert_eq!(paths, vec!["nested/source.md"]);
    }

    #[test]
    fn git_exclude_events_preserve_ignored_directory_boundaries() {
        let root = Path::new("workspace");
        for relative in [
            ".git",
            ".git/info",
            ".git/info/exclude",
            "nested/.git/info/exclude",
            "source.md",
        ] {
            assert!(
                watch_event_relevant(root, &root.join(relative)),
                "{relative}"
            );
        }
        for relative in [
            ".git/HEAD",
            ".git/index",
            ".git/info/refs",
            ".git/info/exclude.lock",
            ".git/objects/source.md",
            ".runtime/.git/info/exclude",
            "nested/target/.git/info/exclude",
            "nested/node_modules/package.md",
        ] {
            assert!(
                !watch_event_relevant(root, &root.join(relative)),
                "{relative}"
            );
        }
        assert!(!watch_event_relevant(
            root,
            Path::new("other/.git/info/exclude")
        ));
    }
}
