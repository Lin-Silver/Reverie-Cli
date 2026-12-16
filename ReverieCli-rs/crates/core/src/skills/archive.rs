use super::*;
use std::{
    io::{Seek, SeekFrom},
    sync::Arc,
};
use unicode_normalization::UnicodeNormalization;

const MAX_MEMBERS: usize = 100_000;
pub(super) const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

pub(super) struct SkillArchive {
    pub path: PathBuf,
    pub hash: String,
    root: PathBuf,
    members: BTreeMap<String, (usize, u64)>,
}

fn file_hash(file: &mut fs::File) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = [0; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        if bytes > crate::plugins::package::MAX_PACKAGE_BYTES {
            return Err("Skill ZIP exceeds the extension package byte limit.".into());
        }
        hash.update(&buffer[..count]);
    }
    file.seek(SeekFrom::Start(0))?;
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn member_path(name: &str) -> Result<String> {
    let path = crate::plugins::package::relative(name)?;
    let normalized = path.to_string_lossy().replace('\\', "/");
    if normalized.is_empty()
        || normalized != name.strip_suffix('/').unwrap_or(name)
        || name.contains('\\')
    {
        return Err("Skill ZIP member paths must be explicit package-relative UTF-8 paths.".into());
    }
    Ok(normalized)
}

impl SkillArchive {
    pub fn open(path: &Path, root: &Path) -> Result<Arc<Self>> {
        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        let path = crate::plugins::package::checked_path(root, &relative)?;
        let root = root.canonicalize()?;
        let mut file = fs::File::open(&path)?;
        let hash = file_hash(&mut file)?;
        let mut zip = zip::ZipArchive::new(file)?;
        if zip.len() > MAX_MEMBERS {
            return Err("Skill ZIP contains too many members.".into());
        }
        let mut members = BTreeMap::new();
        let mut aliases = BTreeSet::new();
        let mut file_aliases = BTreeSet::new();
        let mut directories = BTreeSet::new();
        let mut total = 0u64;
        for index in 0..zip.len() {
            let entry = zip.by_index(index)?;
            let name = std::str::from_utf8(entry.name_raw())?;
            let name = member_path(name)?;
            let mode = entry.unix_mode().unwrap_or(0) & 0o170000;
            if entry.encrypted() || entry.is_symlink() || !matches!(mode, 0 | 0o100000 | 0o040000) {
                return Err(
                    "Skill ZIP cannot contain encrypted members, links or special files.".into(),
                );
            }
            if !matches!(
                entry.compression(),
                zip::CompressionMethod::Stored | zip::CompressionMethod::Deflated
            ) {
                return Err("Skill ZIP compression is unsupported.".into());
            }
            let alias = caseless::default_case_fold_str(&name.nfc().collect::<String>());
            if !aliases.insert(alias.clone()) {
                return Err("Skill ZIP member paths collide on a supported file system.".into());
            }
            if entry.is_dir() {
                directories.insert(name);
                continue;
            }
            file_aliases.insert(alias);
            total = total
                .checked_add(entry.size())
                .ok_or("Skill ZIP member size overflow.")?;
            if total > crate::plugins::package::MAX_PACKAGE_BYTES {
                return Err("Skill ZIP exceeds the extension expansion limit.".into());
            }
            members.insert(name, (index, entry.size()));
        }
        for name in members.keys().chain(directories.iter()) {
            let mut parent = Path::new(name).parent();
            while let Some(path) = parent.filter(|path| !path.as_os_str().is_empty()) {
                let parent_alias = caseless::default_case_fold_str(
                    &path.to_string_lossy().nfc().collect::<String>(),
                );
                if file_aliases.contains(&parent_alias) {
                    return Err("Skill ZIP file and directory paths collide.".into());
                }
                parent = path.parent();
            }
        }
        if file_hash(&mut zip.into_inner())? != hash {
            return Err("Skill ZIP changed while indexing; refresh before reading it.".into());
        }
        Ok(Arc::new(Self {
            path,
            hash,
            root,
            members,
        }))
    }

    pub fn skill_members(&self) -> Vec<String> {
        let mut candidates = self
            .members
            .keys()
            .filter(|name| Path::new(name).file_name() == Some(std::ffi::OsStr::new("SKILL.md")))
            .cloned()
            .collect::<Vec<_>>();
        candidates.sort_by_key(|member| (member.matches('/').count(), member.clone()));
        let mut selected: Vec<String> = Vec::new();
        for member in candidates {
            if selected.iter().any(|parent| {
                let prefix = parent.strip_suffix("SKILL.md").unwrap();
                member.starts_with(prefix)
            }) {
                continue;
            }
            selected.push(member);
        }
        selected
    }

    pub fn virtual_path(&self, member: &str) -> PathBuf {
        PathBuf::from(format!("{}!/{member}", self.path.display()))
    }

    pub fn contains(&self, member: &str) -> bool {
        self.members.contains_key(member)
    }

    pub fn read(&self, member: &str) -> Result<Vec<u8>> {
        let (index, size) = self
            .members
            .get(member)
            .ok_or("Resource is not in the selected Skill ZIP.")?;
        if *size > MAX_TEXT_BYTES as u64 {
            return Err("Skill ZIP text must be at most 2 MiB.".into());
        }
        let relative = self
            .path
            .strip_prefix(&self.root)?
            .to_string_lossy()
            .replace('\\', "/");
        let checked = crate::plugins::package::checked_path(&self.root, &relative)?;
        let mut file = fs::File::open(checked)?;
        if file_hash(&mut file)? != self.hash {
            return Err("Skill ZIP changed since discovery; refresh before reading it.".into());
        }
        let mut zip = zip::ZipArchive::new(file)?;
        let mut bytes = Vec::new();
        zip.by_index(*index)?
            .take(MAX_TEXT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != *size || bytes.len() > MAX_TEXT_BYTES {
            return Err("Skill ZIP member does not match its declared bounded size.".into());
        }
        if file_hash(&mut zip.into_inner())? != self.hash {
            return Err("Skill ZIP changed while reading; refresh before using it.".into());
        }
        Ok(bytes)
    }
}

#[cfg(test)]
#[path = "archive/security_tests.rs"]
mod security_tests;

pub(super) struct BuiltinRegistration {
    pub files: BTreeSet<PathBuf>,
    pub archives: BTreeMap<PathBuf, (String, BTreeSet<String>)>,
}

impl BuiltinRegistration {
    pub fn read(root: &Path) -> Result<Self> {
        let entries: Vec<Value> =
            serde_json::from_slice(&fs::read(root.join("reverie-builtin-skills.json"))?)?;
        let mut registered = Self {
            files: BTreeSet::new(),
            archives: BTreeMap::new(),
        };
        for entry in entries {
            if let Some(name) = entry.as_str() {
                let member = member_path(name)?;
                if Path::new(&member).file_name() != Some(std::ffi::OsStr::new("SKILL.md")) {
                    return Err("Builtin Skill manifest contains an invalid path.".into());
                }
                registered.files.insert(root.join(member));
            } else {
                let name = entry["archive"]
                    .as_str()
                    .ok_or("Builtin Skill ZIP registration needs its archive path.")?;
                let member = member_path(name)?;
                if Path::new(&member).extension() != Some(std::ffi::OsStr::new("zip")) {
                    return Err("Builtin Skill archive must be a ZIP file.".into());
                }
                let hash = entry["sha256"]
                    .as_str()
                    .filter(|hash| crate::plugins::package::valid_digest(hash))
                    .ok_or("Builtin Skill ZIP registration needs its SHA256.")?;
                let skills = entry["skills"]
                    .as_array()
                    .ok_or("Builtin Skill ZIP registration needs its Skill members.")?;
                let mut selected = BTreeSet::new();
                for skill in skills {
                    let member = member_path(
                        skill
                            .as_str()
                            .ok_or("Builtin ZIP Skill member must be a path.")?,
                    )?;
                    if Path::new(&member).file_name() != Some(std::ffi::OsStr::new("SKILL.md"))
                        || !selected.insert(member)
                    {
                        return Err("Builtin Skill ZIP registration contains an invalid or repeated member.".into());
                    }
                }
                if selected.is_empty()
                    || registered
                        .archives
                        .insert(root.join(member), (hash.to_owned(), selected))
                        .is_some()
                {
                    return Err("Builtin Skill ZIP registration is empty or repeated.".into());
                }
            }
        }
        Ok(registered)
    }
}
