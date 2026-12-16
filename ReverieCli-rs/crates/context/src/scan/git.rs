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
        let reference = directory.join(".git");
        let git_dir = if reference.is_dir() {
            absolute(&reference)?
        } else {
            let contents = fs::read_to_string(&reference).ok()?;
            let path = contents.lines().next()?.strip_prefix("gitdir: ")?;
            if path.is_empty() {
                return None;
            }
            absolute(&directory.join(path))?
        };
        let common_dir = fs::read_to_string(git_dir.join("commondir"))
            .ok()
            .and_then(|contents| {
                let path = contents.lines().next().filter(|path| !path.is_empty())?;
                absolute(&git_dir.join(path))
            })
            .unwrap_or_else(|| git_dir.clone());
        Some(Self {
            git_dir,
            common_dir,
        })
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

fn rules(root: &Path, file: &Path) -> Gitignore {
    let mut builder = GitignoreBuilder::new(root);
    // Like the walker, retain valid lines from partially invalid ignore files.
    let _ = builder.add(file);
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

struct Layer {
    repository: bool,
    exclude: Gitignore,
    higher: [Gitignore; 3],
}

impl Layer {
    fn read(path: &Path) -> Self {
        let metadata = Metadata::read(path);
        Self {
            repository: path.join(".git").exists(),
            exclude: metadata.map_or_else(Gitignore::empty, |metadata| {
                rules(path, &metadata.common_dir.join("info/exclude"))
            }),
            higher: [".reverieignore", ".ignore", ".gitignore"]
                .map(|name| rules(path, &path.join(name))),
        }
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
        let mut excluded = false;
        for layer in self.layers.iter().rev() {
            let matched = layer.exclude.matched(path, is_dir);
            if !matched.is_none() {
                excluded = matched.is_ignore();
                break;
            }
            if layer.repository {
                break;
            }
        }
        if excluded {
            'priority: for priority in 0..3 {
                for layer in self.layers.iter().rev() {
                    let matched = layer.higher[priority].matched(path, is_dir);
                    if !matched.is_none() {
                        excluded = matched.is_ignore();
                        break 'priority;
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
