use crate::{Kernel, Result, config, session};
use serde_json::{Map, json};
use std::{
    fs,
    path::Path,
    sync::{Arc, Barrier},
    thread,
};

fn projects(root: &Path) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    let a = root.join("collision/a/b");
    let b = root.join("collision/a_b");
    fs::create_dir_all(&a)?;
    fs::create_dir_all(&b)?;
    let a = config::canonical_project(&a)?;
    let b = config::canonical_project(&b)?;
    assert_eq!(config::project_name(&a), config::project_name(&b));
    Ok((a, b))
}

fn sidecar(base: &Path, project: &Path) -> Result<Vec<u8>> {
    fs::create_dir_all(base)?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "schema":"reverie.project_storage.v4", "project_path":project,
        "project_data_name":base.file_name().unwrap().to_str().unwrap(),
        "unknown":{"preserve":"原文😀"}
    }))?;
    fs::write(base.join("project_metadata.json"), &bytes)?;
    Ok(bytes)
}

#[test]
fn storage_collision_reuses_legacy_and_isolates_new_project_after_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let legacy = app.join(".reverie/projects").join(config::project_name(&a));
    let original = sidecar(&legacy, &a)?;
    let mut old = session::SessionStore::open(&legacy, &a)?;
    let page = old.create(Some("old owner"), Map::new())?;
    old.append(
        &page.id,
        "original",
        &[json!({"role":"user","content":"旧项目原文\r\n😀"})],
    )?;
    let history = old.history(&page.id)?;
    drop(old);
    let mut first = Kernel::with_app_root(a.clone(), app.clone())?;
    let mut second = Kernel::with_app_root(b.clone(), app.clone())?;
    let legacy_path = config::canonical_project(&legacy)?;
    assert_eq!(first.project_data_dir, legacy_path);
    assert_ne!(
        second.project_data_dir, legacy_path,
        "colliding projects must not share storage"
    );
    assert_eq!(second.session_store()?.list()?["items"], json!([]));
    assert_eq!(first.session_store()?.history(&page.id)?, history);
    let allocated = second.project_data_dir.clone();
    drop(second);
    assert_eq!(Kernel::with_app_root(b, app)?.project_data_dir, allocated);
    assert_eq!(fs::read(legacy.join("project_metadata.json"))?, original);
    Ok(())
}

#[test]
fn storage_collision_rejects_unknown_and_mixed_legacy_without_writes() -> Result<()> {
    for mixed in [false, true] {
        let temp = tempfile::tempdir()?;
        let (a, b) = projects(temp.path())?;
        let app = temp.path().join("app");
        let base = app.join(".reverie/projects").join(config::project_name(&a));
        fs::create_dir_all(base.join("sessions"))?;
        let original = b"{\"id\":\"unknown\",\"metadata\":{},\"messages\":[]}";
        fs::write(base.join("sessions/unknown.json"), original)?;
        if mixed {
            sidecar(&base, &a)?;
            fs::write(
                base.join("sessions/foreign.json"),
                serde_json::to_vec(&json!({
                    "id":"foreign", "metadata":config::workspace_metadata(&b), "messages":[]
                }))?,
            )?;
        }
        let outcome = Kernel::with_app_root(a, app);
        assert!(
            outcome.is_err(),
            "unknown/mixed historical ownership must fail before opening storage"
        );
        assert_eq!(fs::read(base.join("sessions/unknown.json"))?, original);
        assert!(!base.join("conversations.sqlite3").exists());
        assert!(!base.join("backups").exists());
        assert_eq!(base.join("project_metadata.json").exists(), mixed);
    }
    Ok(())
}

#[test]
fn storage_collision_concurrent_first_claim_separates_projects() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let start = Arc::new(Barrier::new(2));
    let jobs: Vec<_> = [a.clone(), b.clone()]
        .into_iter()
        .map(|project| {
            let app = app.clone();
            let start = start.clone();
            thread::spawn(move || {
                start.wait();
                Kernel::with_app_root(project, app).map(|kernel| kernel.project_data_dir)
            })
        })
        .collect();
    let paths: Vec<_> = jobs
        .into_iter()
        .map(|job| job.join().unwrap().unwrap())
        .collect();
    assert_ne!(
        paths[0], paths[1],
        "first claims need cross-kernel arbitration"
    );
    for (project, allocated) in [a, b].into_iter().zip(paths) {
        assert_eq!(
            Kernel::with_app_root(project, app.clone())?.project_data_dir,
            allocated
        );
    }
    Ok(())
}

#[test]
fn storage_collision_truncated_projects_keep_distinct_configs_and_switches() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let prefix = temp.path().join("long".repeat(40));
    let a = prefix.join("first");
    let b = prefix.join("second");
    fs::create_dir_all(&a)?;
    fs::create_dir_all(&b)?;
    let a = config::canonical_project(&a)?;
    let b = config::canonical_project(&b)?;
    assert_eq!(config::project_name(&a).chars().count(), 120);
    assert_eq!(config::project_name(&a), config::project_name(&b));
    let app = temp.path().join("app");
    let mut kernel = Kernel::with_app_root(a.clone(), app.clone())?;
    let first = kernel.project_data_dir.clone();
    config::atomic_json(
        &first.join("config.json"),
        &json!({"use_workspace_config":true,"mode":"writer"}),
    )?;
    let other = Kernel::with_app_root(b.clone(), app)?;
    let second = other.project_data_dir.clone();
    assert_ne!(
        first, second,
        "120-character truncation must not share configuration"
    );
    assert!(
        second
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .chars()
            .count()
            <= 120
    );
    config::atomic_json(
        &second.join("config.json"),
        &json!({"use_workspace_config":true,"mode":"reverie"}),
    )?;
    kernel.configure_project(b.to_str().unwrap())?;
    assert_eq!(kernel.config.path, second.join("config.json"));
    assert_eq!(kernel.config.load()?["mode"], "reverie");
    kernel.configure_project(a.to_str().unwrap())?;
    assert_eq!(kernel.project_data_dir, first);
    assert_eq!(kernel.config.load()?["mode"], "writer");
    Ok(())
}

#[test]
fn storage_collision_execution_contexts_do_not_reuse_the_other_engine() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let mut kernel = Kernel::with_app_root(temp.path().to_owned(), temp.path().join("app"))?;
    let first = kernel.shared_context_for(&a)?;
    let second = kernel.shared_context_for(&b)?;
    assert!(
        !Arc::ptr_eq(&first, &second),
        "execution indexes must be owned separately"
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn storage_collision_windows_truncated_dot_or_space_reopens_without_rewriting() -> Result<()> {
    for boundary in ['.', ' '] {
        let temp = tempfile::tempdir()?;
        let root = config::canonical_project(temp.path())?;
        let prefix = config::project_name(&root).chars().count();
        let project = root.join(format!("{}{boundary}suffix", "p".repeat(118 - prefix)));
        fs::create_dir_all(&project)?;
        let name = config::project_name(&project);
        assert_eq!(name.chars().count(), 120);
        assert!(name.ends_with(boundary));
        let app = root.join("app");
        let first = Kernel::with_app_root(project.clone(), app.clone())?.project_data_dir;
        let metadata = fs::read(first.join("project_metadata.json"))?;
        let reopened = Kernel::with_app_root(project.clone(), app.clone())?;
        assert_eq!(reopened.project_data_dir, first);
        assert_eq!(fs::read(first.join("project_metadata.json"))?, metadata);
        let other = root.join(format!("{}{boundary}other", "p".repeat(118 - prefix)));
        fs::create_dir_all(&other)?;
        assert_eq!(config::project_name(&other), name);
        assert_ne!(Kernel::with_app_root(other, app)?.project_data_dir, first);
        assert_eq!(fs::read(first.join("project_metadata.json"))?, metadata);
    }
    Ok(())
}

#[test]
fn storage_collision_recognizes_sqlite_and_context_only_legacy_owners() -> Result<()> {
    for context_only in [false, true] {
        let temp = tempfile::tempdir()?;
        let (a, b) = projects(temp.path())?;
        let app = temp.path().join("app");
        let base = app.join(".reverie/projects").join(config::project_name(&a));
        if context_only {
            fs::write(a.join("unique.txt"), "legacy index owner")?;
            reverie_context::ContextEngine::open(&a, &base.join("context/rust-3.0.sqlite3"))?
                .index(false)?;
        } else {
            session::SessionStore::open(&base, &a)?.create(Some("owner"), Map::new())?;
        }
        let original = fs::read(if context_only {
            base.join("context/rust-3.0.sqlite3")
        } else {
            base.join("conversations.sqlite3")
        })?;
        let base_path = config::canonical_project(&base)?;
        let second = Kernel::with_app_root(b, app.clone())?;
        assert_ne!(
            second.project_data_dir, base_path,
            "ownership must be inferred before using a collision"
        );
        assert_eq!(Kernel::with_app_root(a, app)?.project_data_dir, base_path);
        assert_eq!(
            fs::read(if context_only {
                base.join("context/rust-3.0.sqlite3")
            } else {
                base.join("conversations.sqlite3")
            })?,
            original
        );
    }
    Ok(())
}

#[test]
fn storage_collision_rejects_foreign_workspace_id_without_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let base = app.join(".reverie/projects").join(config::project_name(&a));
    let original = sidecar(&base, &a)?;
    let mut store = session::SessionStore::open(&base, &a)?;
    store.create(Some("foreign identity"), Map::new())?;
    let metadata = json!({"workspace_id":config::workspace_metadata(&b)["workspace_id"]});
    store.db.execute(
        "UPDATE conversations SET metadata=?",
        [metadata.to_string()],
    )?;
    drop(store);
    assert!(
        Kernel::with_app_root(a, app).is_err(),
        "an owner sidecar must not conceal a foreign ID-only row"
    );
    assert_eq!(fs::read(base.join("project_metadata.json"))?, original);
    Ok(())
}

#[test]
fn storage_collision_failed_switch_preserves_current_kernel() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let mut kernel = Kernel::with_app_root(temp.path().to_owned(), app.clone())?;
    let original_root = kernel.project_root.clone();
    let original_data = kernel.project_data_dir.clone();
    let page = kernel
        .session_store()?
        .create(Some("current"), Map::new())?;
    let base = app.join(".reverie/projects").join(config::project_name(&a));
    fs::create_dir_all(&base)?;
    fs::write(base.join("unknown.txt"), "retain unknown owner")?;
    assert!(kernel.configure_project(b.to_str().unwrap()).is_err());
    assert_eq!(kernel.project_root, original_root);
    assert_eq!(kernel.project_data_dir, original_data);
    assert_eq!(
        kernel.session_store()?.page(&page.id, None, 1)?.name,
        "current"
    );
    Ok(())
}

#[test]
fn storage_collision_global_freeze_includes_legacy_and_digest_owners() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let mut first = Kernel::with_app_root(a.clone(), app.clone())?;
    let mut second = Kernel::with_app_root(b.clone(), app.clone())?;
    let old = first.session_store()?.create(Some("legacy"), Map::new())?;
    let new = second.session_store()?.create(Some("digest"), Map::new())?;
    let effective = json!({"active_model_source":"standard","active_model_index":0,"models":[{
        "model":"before","provider":"openai-chat","base_url":"http://localhost:1234/v1","api_key":"not-saved"
    }]});
    assert_eq!(
        session::defaults::freeze_inheriting(&app, &first.project_data_dir, &a, false, &effective)?,
        2
    );
    assert_eq!(
        first.session_store()?.page(&old.id, None, 1)?.metadata["runtime_config"]["model_ref"]["model"],
        "before"
    );
    assert_eq!(
        second.session_store()?.page(&new.id, None, 1)?.metadata["workspace_path"],
        json!(b)
    );
    assert_eq!(
        second.session_store()?.page(&new.id, None, 1)?.metadata["runtime_config"]["model_ref"]["model"],
        "before"
    );
    Ok(())
}

#[test]
fn storage_collision_digest_survives_missing_legacy_directory() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let first = Kernel::with_app_root(a, app.clone())?.project_data_dir;
    let allocated = Kernel::with_app_root(b.clone(), app.clone())?.project_data_dir;
    assert_ne!(first, allocated);
    fs::rename(&first, temp.path().join("retained-legacy"))?;
    assert_eq!(Kernel::with_app_root(b, app)?.project_data_dir, allocated);
    assert!(!first.exists());
    Ok(())
}

#[test]
fn storage_collision_rejects_foreign_or_damaged_digest_without_fallback() -> Result<()> {
    for damaged in [false, true] {
        let temp = tempfile::tempdir()?;
        let (a, b) = projects(temp.path())?;
        let app = temp.path().join("app");
        let legacy = Kernel::with_app_root(a.clone(), app.clone())?.project_data_dir;
        let allocated = Kernel::with_app_root(b.clone(), app.clone())?.project_data_dir;
        assert_ne!(legacy, allocated);
        let bytes = if damaged {
            b"{damaged metadata".to_vec()
        } else {
            sidecar(&allocated, &a)?
        };
        fs::write(allocated.join("project_metadata.json"), &bytes)?;
        let parent = allocated.parent().unwrap();
        let count = fs::read_dir(parent)?.count();
        assert!(Kernel::with_app_root(b, app).is_err());
        assert_eq!(fs::read(allocated.join("project_metadata.json"))?, bytes);
        assert_eq!(fs::read_dir(parent)?.count(), count);
    }
    Ok(())
}

#[test]
fn storage_collision_same_owner_first_claim_is_idempotent() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, _) = projects(temp.path())?;
    let app = temp.path().join("app");
    let start = Arc::new(Barrier::new(2));
    let jobs: Vec<_> = (0..2)
        .map(|_| {
            let app = app.clone();
            let project = a.clone();
            let start = start.clone();
            thread::spawn(move || {
                start.wait();
                Kernel::with_app_root(project, app).map(|kernel| kernel.project_data_dir)
            })
        })
        .collect();
    let paths: Vec<_> = jobs
        .into_iter()
        .map(|job| job.join().unwrap().unwrap())
        .collect();
    assert_eq!(paths[0], paths[1]);
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(paths[0].join("project_metadata.json"))?)?;
    assert_eq!(metadata["project_path"], json!(a));
    Ok(())
}

#[test]
fn storage_collision_sidecar_cannot_conceal_foreign_context() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (a, b) = projects(temp.path())?;
    let app = temp.path().join("app");
    let base = app.join(".reverie/projects").join(config::project_name(&a));
    let original = sidecar(&base, &a)?;
    reverie_context::ContextEngine::open(&b, &base.join("context/rust-3.0.sqlite3"))?
        .index(false)?;
    let database = fs::read(base.join("context/rust-3.0.sqlite3"))?;
    assert!(Kernel::with_app_root(a, app).is_err());
    assert_eq!(fs::read(base.join("project_metadata.json"))?, original);
    assert_eq!(fs::read(base.join("context/rust-3.0.sqlite3"))?, database);
    Ok(())
}
