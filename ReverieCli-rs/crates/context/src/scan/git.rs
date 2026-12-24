use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(super) struct Metadata {
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
}

impl Metadata {
    pub fn read(directory: &Path) -> Option<Self> {
        Self::read_with_presence(directory).1
    }

    fn read_with_presence(directory: &Path) -> (bool, Option<Self>) {
        let reference = directory.join(".git");
        let Ok(meta) = fs::metadata(&reference) else {
            return (false, None);
        };
        let git_dir = if meta.is_dir() {
            let Some(dir) = absolute(&reference) else {
                return (true, None);
            };
            dir
        } else {
            let Ok(contents) = fs::read_to_string(&reference) else {
                return (true, None);
            };
            let Some(path) = contents
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("gitdir: "))
            else {
                return (true, None);
            };
            if path.is_empty() {
                return (true, None);
            }
            let Some(dir) = absolute(&directory.join(path)) else {
                return (true, None);
            };
            dir
        };
        let common_dir = fs::read_to_string(git_dir.join("commondir"))
            .ok()
            .and_then(|contents| {
                let path = contents.lines().next().filter(|path| !path.is_empty())?;
                absolute(&git_dir.join(path))
            })
            .unwrap_or_else(|| git_dir.clone());
        (
            true,
            Some(Self {
                git_dir,
                common_dir,
            }),
        )
    }
}

fn absolute(path: &Path) -> Option<PathBuf> {
    let path = path
        .canonicalize()
        .or_else(|_| std::path::absolute(path))
        .ok()?;
    #[cfg(windows)]
    let path = {
        let text = path.to_string_lossy();
        if let Some(unc) = text.strip_prefix("\\\\?\\UNC\\") {
            PathBuf::from(format!("\\\\{unc}"))
        } else if let Some(local) = text.strip_prefix("\\\\?\\") {
            PathBuf::from(local)
        } else {
            path
        }
    };
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    Some(normalized)
}

fn rules(root: &Path, file: &Path) -> Option<Gitignore> {
    if !file.is_file() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(root);
    // Like the walker, retain valid lines from partially invalid ignore files.
    let _ = builder.add(file);
    builder
        .build()
        .ok()
        .filter(|gitignore| !gitignore.is_empty())
}

struct Layer {
    path: PathBuf,
    repository: bool,
    metadata: Option<Metadata>,
    exclude: Option<Gitignore>,
    higher: Option<[Option<Gitignore>; 3]>,
}

impl Layer {
    fn read(path: &Path) -> Self {
        let (repository, metadata) = Metadata::read_with_presence(path);
        let exclude = metadata
            .as_ref()
            .and_then(|metadata| rules(path, &metadata.common_dir.join("info/exclude")));
        Self {
            path: path.to_path_buf(),
            repository,
            exclude,
            metadata,
            // Only read .reverieignore/.ignore/.gitignore when a .git/info/exclude
            // rule actually matches an entry; ignore::WalkBuilder already handles
            // ordinary ignore files on its own.
            higher: None,
        }
    }

    fn higher(&mut self) -> &[Option<Gitignore>; 3] {
        let path = &self.path;
        self.higher.get_or_insert_with(|| {
            [".reverieignore", ".ignore", ".gitignore"].map(|name| rules(path, &path.join(name)))
        })
    }
}

pub(super) struct Excludes {
    layers: Vec<Layer>,
}

impl Excludes {
    pub fn new(root: &Path) -> Self {
        // ignore::Walk does not invoke filter_entry for its root.
        Self {
            layers: vec![Layer::read(root)],
        }
    }

    pub fn include(&mut self, entry: &ignore::DirEntry) -> bool {
        self.layers.truncate(entry.depth());
        let path = entry.path();
        let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
        // A gitfile may point at an ordinary-looking directory inside the
        // project. Prune the directory itself, even if ignore rules whitelist it.
        if is_dir
            && self
                .layers
                .iter()
                .filter_map(|layer| layer.metadata.as_ref())
                .any(|meta| {
                    let same_name = |dir: &Path| dir.file_name() == path.file_name();
                    (same_name(&meta.git_dir) || same_name(&meta.common_dir))
                        && absolute(path)
                            .is_some_and(|dir| dir == meta.git_dir || dir == meta.common_dir)
                })
        {
            return false;
        }
        let mut excluded = false;
        for layer in self.layers.iter().rev() {
            if let Some(exclude) = &layer.exclude {
                let matched = exclude.matched(path, is_dir);
                if !matched.is_none() {
                    excluded = matched.is_ignore();
                    break;
                }
            }
            if layer.repository {
                break;
            }
        }
        if excluded {
            'priority: for priority in 0..3 {
                for layer in self.layers.iter_mut().rev() {
                    if let Some(gitignore) = &layer.higher()[priority] {
                        let matched = gitignore.matched(path, is_dir);
                        if !matched.is_none() {
                            excluded = matched.is_ignore();
                            break 'priority;
                        }
                    }
                    if priority == 2 && layer.repository {
                        break;
                    }
                }
            }
        }
        if excluded {
            return false;
        }
        if is_dir {
            self.layers.push(Layer::read(path));
        }
        true
    }
}
