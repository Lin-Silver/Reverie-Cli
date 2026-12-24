use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read},
    path::Path,
};

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

fn copy(
    source: &Path,
    target: &Path,
    base: &Path,
    skills: &mut Vec<serde_json::Value>,
) -> io::Result<()> {
    if linked(&fs::symlink_metadata(source)?)
        || fs::symlink_metadata(target).is_ok_and(|metadata| linked(&metadata))
    {
        return Err(io::Error::other(
            "Builtin build assets must not traverse links.",
        ));
    }
    if source.is_dir() {
        if source != base
            && source
                .with_file_name(format!(
                    "{}.zip",
                    source.file_name().unwrap_or_default().to_string_lossy()
                ))
                .is_file()
        {
            return Ok(());
        }
        fs::create_dir_all(target)?;
        let mut entries = fs::read_dir(source)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if source == base && entry.file_name() == ".gitattributes" {
                continue;
            }
            if source == base
                && [
                    "reverse-skill",
                    "reverse-skill.zip",
                    "reverse-skill-archive.json",
                ]
                .iter()
                .any(|name| {
                    entry
                        .file_name()
                        .eq_ignore_ascii_case(std::ffi::OsStr::new(name))
                })
            {
                continue;
            }
            if [".git", "__pycache__", "node_modules", ".venv", "venv"]
                .iter()
                .any(|skip| entry.file_name() == std::ffi::OsStr::new(skip))
            {
                continue;
            }
            copy(&entry.path(), &target.join(entry.file_name()), base, skills)?;
        }
    } else {
        fs::copy(source, target)?;
        if source.file_name() == Some(std::ffi::OsStr::new("SKILL.md")) {
            skills.push(serde_json::Value::String(
                source
                    .strip_prefix(base)
                    .map_err(io::Error::other)?
                    .to_string_lossy()
                    .replace('\\', "/"),
            ));
        } else if source.extension() == Some(std::ffi::OsStr::new("zip")) {
            let mut input = fs::File::open(target)?;
            let mut hash = Sha256::new();
            let mut buffer = [0; 65536];
            loop {
                let count = input.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
            }
            let sha256: String = hash
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let mut archive = zip::ZipArchive::new(fs::File::open(target)?)?;
            let mut members = Vec::new();
            for index in 0..archive.len() {
                let member = archive.by_index(index)?;
                if !member.is_dir()
                    && Path::new(member.name()).file_name()
                        == Some(std::ffi::OsStr::new("SKILL.md"))
                {
                    members.push(member.name().to_owned());
                }
            }
            if !members.is_empty() {
                members.sort();
                skills.push(serde_json::json!({"archive":source.strip_prefix(base).map_err(io::Error::other)?.to_string_lossy().replace('\\', "/"),"sha256":sha256,"skills":members}));
            }
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let source = std::path::PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CLI build directory is missing."))?,
    )
    .join("../../resources/builtin_skills");
    let output = std::path::PathBuf::from(
        env::var_os("OUT_DIR")
            .ok_or_else(|| io::Error::other("Cargo output directory is missing."))?,
    );
    let profile = output
        .ancestors()
        .nth(3)
        .ok_or_else(|| io::Error::other("Cargo profile directory is missing."))?;
    let target = profile.join("builtin_skills");
    println!("cargo:rerun-if-changed={}", source.display());
    let mut skills = Vec::new();
    let staging = profile.join(format!(".builtin_skills.stage-{}", std::process::id()));
    fs::create_dir(&staging)?;
    copy(&source, &staging, &source, &mut skills)?;
    skills.sort_by_key(serde_json::Value::to_string);
    let manifest = staging.join("reverie-builtin-skills.json");
    if fs::symlink_metadata(&target).is_ok_and(|metadata| linked(&metadata) || !metadata.is_dir()) {
        return Err(io::Error::other(
            "Builtin build resource directory must not be a link.",
        ));
    }
    let temporary = staging.join(format!(".manifest-{}.json", std::process::id()));
    let bytes = serde_json::to_vec_pretty(&skills)?;
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, manifest)?;
    let previous = profile.join(format!(".builtin_skills.previous-{}", std::process::id()));
    let replaced = target.exists();
    if replaced {
        fs::rename(&target, &previous)?;
    }
    if let Err(error) = fs::rename(&staging, &target) {
        if replaced {
            fs::rename(previous, target)?;
        }
        return Err(error);
    }
    Ok(())
}
