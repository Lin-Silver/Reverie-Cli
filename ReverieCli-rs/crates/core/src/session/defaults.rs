use super::{SessionStore, verify_backup};
use crate::{Result, config, models};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

pub(super) fn backup_sources(base: &Path) -> Result<PathBuf> {
    let directory = base
        .join("backups")
        .join(format!("before-modelscope-{}", Uuid::new_v4().simple()));
    fs::create_dir_all(&directory)?;
    let legacy = base.join("sessions");
    if legacy.is_dir() {
        for source in json_paths(&legacy)? {
            let destination = directory.join("sessions").join(source.file_name().unwrap());
            fs::create_dir_all(destination.parent().unwrap())?;
            let bytes = fs::read(source)?;
            let mut output = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(destination)?;
            output.write_all(&bytes)?;
            output.sync_all()?;
        }
    }
    let database = base.join("conversations.sqlite3");
    if database.is_file() && database.metadata()?.len() > 0 {
        let source = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        source.busy_timeout(Duration::from_secs(10))?;
        let staged = tempfile::NamedTempFile::new_in(&directory)?;
        source.backup("main", staged.path(), rusqlite::backup::NO_PROGRESS)?;
        verify_backup(staged.path())?;
        staged.as_file().sync_all()?;
        staged
            .persist_noclobber(directory.join("conversations.sqlite3"))
            .map_err(|error| error.error)?;
    }
    Ok(directory)
}

fn json_paths(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    });
    paths.sort();
    Ok(paths)
}

fn has_sources(base: &Path) -> io::Result<bool> {
    Ok(base.join("conversations.sqlite3").is_file()
        || (base.join("sessions").is_dir() && !json_paths(&base.join("sessions"))?.is_empty()))
}

fn project_owner(base: &Path, known: Option<&Path>) -> Result<PathBuf> {
    let actual = base
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut candidates = Vec::new();
    if let Some(project) = known {
        candidates.push(project.to_owned());
    }
    let metadata_path = base.join("project_metadata.json");
    if metadata_path.is_file() {
        let metadata: Value = serde_json::from_slice(&fs::read(metadata_path)?)?;
        let project = metadata["project_path"]
            .as_str()
            .filter(|path| !path.is_empty())
            .ok_or("Project storage metadata is missing its owner path.")?;
        if !metadata["project_data_name"].as_str().is_some_and(|name| {
            name == actual || (cfg!(windows) && name.eq_ignore_ascii_case(actual))
        }) {
            return Err("Project storage metadata directory does not match its owner.".into());
        }
        candidates.push(PathBuf::from(project));
    }
    let mut add_metadata = |metadata: &Value| -> Result<()> {
        if let Some(project) = metadata["workspace_path"]
            .as_str()
            .filter(|path| !path.is_empty())
        {
            let project = PathBuf::from(project);
            if let Some(id) = metadata["workspace_id"]
                .as_str()
                .filter(|id| !id.is_empty())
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
        let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(10))?;
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='conversations')", [], |row| row.get(0)
        )?;
        if exists {
            let metadata = db
                .prepare("SELECT metadata FROM conversations")?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for encoded in metadata {
                add_metadata(&serde_json::from_str::<Value>(&encoded)?)?;
            }
        }
    }
    if base.join("sessions").is_dir() {
        for path in json_paths(&base.join("sessions"))? {
            let legacy: Value = serde_json::from_slice(&fs::read(path)?)?;
            add_metadata(&legacy["metadata"])?;
        }
    }
    let owner = candidates
        .first()
        .ok_or("Project storage owner is unknown.")?;
    if !owner.is_absolute() {
        return Err("Project storage owner path must be absolute.".into());
    }
    let identity = config::workspace_metadata(owner)["workspace_id"].clone();
    if candidates
        .iter()
        .any(|candidate| config::workspace_metadata(candidate)["workspace_id"] != identity)
    {
        return Err("Project storage has conflicting owner paths.".into());
    }
    let expected = config::project_name(owner);
    if expected != actual && !(cfg!(windows) && expected.eq_ignore_ascii_case(actual)) {
        return Err("Project storage directory does not match its owner path.".into());
    }
    Ok(owner.clone())
}

pub(crate) fn freeze_inheriting(
    app_root: &Path,
    current_data: &Path,
    current_project: &Path,
    workspace: bool,
    effective: &Value,
) -> io::Result<usize> {
    let snapshot = models::capture(effective);
    let mut count = 0;
    if workspace {
        let frozen = freeze_one(current_data, Some(current_project), false, &snapshot)
            .map_err(|error| preparation_error(current_data, count, error))?;
        count += frozen;
        return Ok(count);
    }
    let projects = app_root.join(".reverie/projects");
    if projects.is_dir() {
        let mut directories = fs::read_dir(projects)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        directories.retain(|path| path.is_dir());
        directories.sort();
        for base in directories {
            let result = (|| -> Result<usize> {
                let lock = fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .read(true)
                    .write(true)
                    .open(base.join("config.lock"))?;
                lock.lock()?;
                let configuration = config::ConfigStore::at(base.join("config.json")).load()?;
                if configuration["use_workspace_config"] == true {
                    return Ok(0);
                }
                freeze_one(
                    &base,
                    (base == current_data).then_some(current_project),
                    false,
                    &snapshot,
                )
            })();
            let frozen = result.map_err(|error| preparation_error(&base, count, error))?;
            count += frozen;
        }
    }
    let assistant = app_root.join(".reverie/aio");
    let frozen = freeze_one(&assistant, None, true, &snapshot)
        .map_err(|error| preparation_error(&assistant, count, error))?;
    count += frozen;
    Ok(count)
}

fn freeze_one(
    base: &Path,
    known: Option<&Path>,
    assistant: bool,
    snapshot: &Value,
) -> Result<usize> {
    if !has_sources(base)? {
        return Ok(0);
    }
    let scope = if assistant {
        json!({"assistant_id":"aio"})
    } else {
        config::workspace_metadata(&project_owner(base, known)?)
    };
    SessionStore::open_scoped(base, scope, Some(snapshot)).map(|(_, frozen)| frozen)
}

fn preparation_error(base: &Path, count: usize, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!(
        "ModelScope activation stopped at {} after freezing {count} conversations: {error}. Defaults were not switched; completed freezes and any legacy imports remain saved. Retry is safe.",
        base.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use serde_json::Map;

    fn effective() -> Value {
        json!({"active_model_source":"standard","active_model_index":0,"models":[{
            "model":"manual-before","profile_id":"manual-profile","provider":"openai-chat",
            "base_url":"http://localhost:1234/v1","api_key":"never-copy-this"
        }],"mode":"reverie","extension":{"untouched":true}})
    }

    fn legacy(base: &Path, id: &str, metadata: Value) -> Vec<u8> {
        fs::create_dir_all(base.join("sessions")).unwrap();
        let value = json!({"id":id,"name":"旧会话😀","created_at":"2025-01-01T01:02:03",
            "updated_at":"2025-02-03T04:05:06","metadata":metadata,
            "messages":[{"role":"user","content":"原始\r\n正文😀","private":{"keep":true}}]});
        let bytes = (serde_json::to_string_pretty(&value).unwrap() + "\r\n").into_bytes();
        fs::write(base.join("sessions").join(format!("{id}.json")), &bytes).unwrap();
        bytes
    }

    fn read_metadata(base: &Path, id: &str) -> (Value, i64) {
        let db = Connection::open_with_flags(
            base.join("conversations.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        db.query_row(
            "SELECT metadata,revision FROM conversations WHERE id=?",
            [id],
            |row| {
                let text: String = row.get(0)?;
                Ok((serde_json::from_str(&text).unwrap(), row.get(1)?))
            },
        )
        .unwrap()
    }

    fn create_legacy_row(base: &Path, project: &Path, name: &str) -> String {
        SessionStore::open(base, project)
            .unwrap()
            .create(Some(name), Map::new())
            .unwrap()
            .id
    }

    #[test]
    fn modelscope_freeze_preserves_transcript_navigation_timestamps_and_existing_keys() -> Result<()>
    {
        let temp = tempfile::tempdir()?;
        let mut store = SessionStore::open(&temp.path().join("data"), temp.path())?;
        let active = store.create(
            Some("active"),
            Map::from_iter([("private".into(), json!({"keep":["中文","😀"]}))]),
        )?;
        let archived = store.create(
            Some("archived"),
            Map::from_iter([("archived".into(), json!(true))]),
        )?;
        let deleted = store.create(Some("deleted"), Map::new())?;
        store.db.execute(
            "UPDATE conversations SET deleted=1 WHERE id=?",
            [&deleted.id],
        )?;
        let mut preserved = Vec::new();
        for (name, value) in [
            ("valid", models::capture(&effective())),
            ("null", Value::Null),
            ("invalid", json!("unrecognized")),
        ] {
            let page = store.create(
                Some(name),
                Map::from_iter([("runtime_config".into(), value)]),
            )?;
            preserved.push((page.id, page.metadata, page.revision));
        }
        store.append(
            &active.id,
            "event",
            &[json!({"role":"assistant","content":"exact\r\n😀","unknown":42})],
        )?;
        store.db.execute(
            "INSERT INTO conversation_read_states(session_id,unread) VALUES (?,1)",
            [&active.id],
        )?;
        let transcript: Vec<(String, i64, String, String, String)> = store
            .db
            .prepare("SELECT session_id,sequence,id,payload,digest FROM messages")?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let before: Vec<(String,String,String,String,i64,i64)> = store.db.prepare("SELECT id,name,created_at,updated_at,message_count,deleted FROM conversations ORDER BY id")?
            .query_map([], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
        let navigation: String = store.db.query_row(
            "SELECT value FROM navigation WHERE key='selected'",
            [],
            |row| row.get(0),
        )?;
        let original = store.page(&active.id, None, 1)?;
        let snapshot = models::capture(&effective());
        assert!(!snapshot.to_string().contains("never-copy-this"));
        assert_eq!(store.freeze_missing_runtime_config(&snapshot)?, 2);
        assert_eq!(store.freeze_missing_runtime_config(&snapshot)?, 0);
        let after: Vec<(String,String,String,String,i64,i64)> = store.db.prepare("SELECT id,name,created_at,updated_at,message_count,deleted FROM conversations ORDER BY id")?
            .query_map([], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
        assert_eq!(before, after);
        let after_transcript: Vec<(String, i64, String, String, String)> = store
            .db
            .prepare("SELECT session_id,sequence,id,payload,digest FROM messages")?
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(transcript, after_transcript);
        assert_eq!(
            store.db.query_row(
                "SELECT value FROM navigation WHERE key='selected'",
                [],
                |row| row.get::<_, String>(0)
            )?,
            navigation
        );
        assert_eq!(
            store.db.query_row(
                "SELECT unread FROM conversation_read_states WHERE session_id=?",
                [&active.id],
                |row| row.get::<_, i64>(0)
            )?,
            1
        );
        let mut expected = original.metadata;
        expected.insert("runtime_config".into(), snapshot.clone());
        let page = store.page(&active.id, None, 1)?;
        assert_eq!(page.metadata, expected);
        assert_eq!(page.revision, original.revision + 1);
        assert_eq!(
            store.page(&archived.id, None, 1)?.metadata["runtime_config"],
            snapshot
        );
        assert!(
            !read_metadata(&store.base, &deleted.id)
                .0
                .as_object()
                .unwrap()
                .contains_key("runtime_config")
        );
        for (id, metadata, revision) in preserved {
            let page = store.page(&id, None, 1)?;
            assert_eq!(page.metadata, metadata);
            assert_eq!(page.revision, revision);
        }
        let (revision, payload): (i64, String) = store.db.query_row(
            "SELECT revision,payload FROM configuration_versions WHERE session_id=?",
            [&active.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(revision, page.revision);
        assert_eq!(serde_json::from_str::<Value>(&payload)?, snapshot);
        Ok(())
    }

    #[test]
    fn modelscope_freeze_backup_precedes_import_and_includes_committed_wal() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().join("data");
        let mut original = SessionStore::open(&base, temp.path())?;
        original.db.execute_batch("PRAGMA wal_autocheckpoint=0;")?;
        let existing = original.create(Some("existing"), Map::new())?;
        original.append(
            &existing.id,
            "wal-event",
            &[json!({"role":"user","content":"committed WAL"})],
        )?;
        let raw = legacy(
            &base,
            "not-imported",
            config::workspace_metadata(temp.path()),
        );
        let snapshot = models::capture(&effective());
        let (_, count) = SessionStore::open_scoped(
            &base,
            config::workspace_metadata(temp.path()),
            Some(&snapshot),
        )?;
        assert_eq!(count, 2);
        let backup = fs::read_dir(base.join("backups"))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?
            .into_iter()
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("before-modelscope-")
            })
            .unwrap();
        assert_eq!(fs::read(backup.join("sessions/not-imported.json"))?, raw);
        assert_eq!(fs::read(base.join("sessions/not-imported.json"))?, raw);
        let db = Connection::open_with_flags(
            backup.join("conversations.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        assert_eq!(
            db.query_row("SELECT count(*) FROM messages", [], |row| row
                .get::<_, i64>(0))?,
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM conversations WHERE id='not-imported'",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        let encoded: String = db.query_row(
            "SELECT metadata FROM conversations WHERE id=?",
            [existing.id],
            |row| row.get(0),
        )?;
        assert!(
            serde_json::from_str::<Value>(&encoded)?
                .get("runtime_config")
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn modelscope_freeze_backup_failure_does_not_import_or_mutate_rows() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().join("data");
        let store = SessionStore::open(&base, temp.path())?;
        legacy(&base, "untouched", json!({}));
        fs::write(base.join("backups"), b"block backup directory")?;
        assert!(
            SessionStore::open_scoped(
                &base,
                config::workspace_metadata(temp.path()),
                Some(&models::capture(&effective()))
            )
            .is_err()
        );
        assert_eq!(
            store
                .db
                .query_row("SELECT count(*) FROM conversations", [], |row| row
                    .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }

    #[test]
    fn modelscope_freeze_global_partial_retry_and_workspace_isolation() -> Result<()> {
        let app = tempfile::tempdir()?;
        let projects = app.path().join(".reverie/projects");
        let a = app.path().join("a-project");
        let b = app.path().join("b-project");
        let c = app.path().join("c-independent");
        let data_a = projects.join(config::project_name(&a));
        let data_b = projects.join(config::project_name(&b));
        let data_c = projects.join(config::project_name(&c));
        let id_a = create_legacy_row(&data_a, &a, "a");
        let id_b = create_legacy_row(&data_b, &b, "b");
        let id_c = create_legacy_row(&data_c, &c, "c");
        config::atomic_json(
            &data_c.join("config.json"),
            &json!({"use_workspace_config":true}),
        )?;
        let aio = app.path().join(".reverie/aio");
        legacy(&aio, "aio-legacy", json!({"private":"keep"}));
        assert_eq!(
            freeze_inheriting(app.path(), &data_a, &a, true, &effective())?,
            1
        );
        assert!(
            read_metadata(&data_b, &id_b)
                .0
                .get("runtime_config")
                .is_none()
        );
        assert!(!aio.join("conversations.sqlite3").exists());
        let revision = read_metadata(&data_a, &id_a).1;
        legacy(&data_a, "a-global", config::workspace_metadata(&a));
        fs::write(data_b.join("backups"), b"block backup")?;
        let error = freeze_inheriting(app.path(), &data_a, &a, false, &effective())
            .unwrap_err()
            .to_string();
        assert!(error.contains(&data_b.display().to_string()), "{error}");
        assert!(error.contains("after freezing 1 conversations"), "{error}");
        fs::remove_file(data_b.join("backups"))?;
        assert_eq!(
            freeze_inheriting(app.path(), &data_a, &a, false, &effective())?,
            2
        );
        assert_eq!(read_metadata(&data_a, &id_a).1, revision);
        assert!(
            read_metadata(&data_b, &id_b)
                .0
                .get("runtime_config")
                .is_some()
        );
        assert!(
            read_metadata(&data_c, &id_c)
                .0
                .get("runtime_config")
                .is_none()
        );
        assert_eq!(
            read_metadata(&aio, "aio-legacy").0["runtime_config"]["model_ref"]["profile_id"],
            "manual-profile"
        );
        assert_eq!(
            freeze_inheriting(app.path(), &data_a, &a, false, &effective())?,
            0
        );
        Ok(())
    }

    #[test]
    fn modelscope_freeze_configuration_version_failure_rolls_back_whole_database() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut store = SessionStore::open(&temp.path().join("data"), temp.path())?;
        let first = store.create(Some("first"), Map::new())?;
        let second = store.create(Some("second"), Map::new())?;
        store.db.execute(
            "INSERT INTO configuration_versions VALUES (?,2,'{}','existing')",
            [&second.id],
        )?;
        assert!(
            store
                .freeze_missing_runtime_config(&models::capture(&effective()))
                .is_err()
        );
        for id in [&first.id, &second.id] {
            let page = store.page(id, None, 1)?;
            assert_eq!(page.revision, 1);
            assert!(!page.metadata.contains_key("runtime_config"));
        }
        Ok(())
    }

    #[test]
    fn modelscope_freeze_unknown_and_conflicting_owner_fail_closed() -> Result<()> {
        let app = tempfile::tempdir()?;
        let project = app.path().join("owner");
        let base = app
            .path()
            .join(".reverie/projects")
            .join(config::project_name(&project));
        legacy(&base, "unknown", json!({}));
        let error = freeze_inheriting(
            app.path(),
            Path::new("elsewhere"),
            Path::new("unknown"),
            false,
            &effective(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("owner is unknown"), "{error}");
        assert!(error.contains(&base.display().to_string()));
        assert!(!base.join("conversations.sqlite3").exists());
        config::atomic_json(
            &base.join("project_metadata.json"),
            &json!({
                "schema":"reverie.project_storage.v4","project_path":project,
                "project_data_name":base.file_name().unwrap().to_str().unwrap()
            }),
        )?;
        legacy(
            &base,
            "conflict",
            config::workspace_metadata(&app.path().join("other")),
        );
        let error = freeze_inheriting(
            app.path(),
            Path::new("elsewhere"),
            Path::new("unknown"),
            false,
            &effective(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("conflicting owner"), "{error}");
        assert!(!base.join("conversations.sqlite3").exists());
        Ok(())
    }

    #[test]
    fn modelscope_freeze_relative_owner_fails_closed() -> Result<()> {
        let app = tempfile::tempdir()?;
        let project = Path::new("relative-owner");
        let base = app
            .path()
            .join(".reverie/projects")
            .join(config::project_name(project));
        let original = legacy(&base, "relative", config::workspace_metadata(project));
        let error = freeze_inheriting(
            app.path(),
            Path::new("elsewhere"),
            Path::new("unknown"),
            false,
            &effective(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("absolute"), "{error}");
        assert!(error.contains(&base.display().to_string()), "{error}");
        assert!(!base.join("conversations.sqlite3").exists());
        assert!(!base.join("backups").exists());
        assert_eq!(fs::read(base.join("sessions/relative.json"))?, original);
        Ok(())
    }

    #[test]
    fn modelscope_freeze_owner_directory_case_follows_platform() -> Result<()> {
        let app = tempfile::tempdir()?;
        let project = app.path().join("case-owner");
        let name = config::project_name(&project);
        let base = app.path().join(name.to_uppercase());
        legacy(&base, "case-owner", config::workspace_metadata(&project));
        for with_sidecar in [false, true] {
            if with_sidecar {
                fs::write(
                    base.join("project_metadata.json"),
                    serde_json::to_vec(&json!({
                        "schema": "reverie.project_storage.v4",
                        "project_path": project,
                        "project_data_name": name,
                    }))?,
                )?;
            }
            let owner = project_owner(&base, None);
            if cfg!(windows) {
                assert_eq!(owner?, project);
            } else {
                assert!(
                    owner
                        .unwrap_err()
                        .to_string()
                        .contains("directory does not match")
                );
            }
        }
        Ok(())
    }

    #[test]
    fn modelscope_freeze_legacy_import_skips_foreign_owner_and_deleted_ids() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().join("data");
        let mut store = SessionStore::open(&base, temp.path())?;
        let deleted = store.create(Some("deleted"), Map::new())?;
        store.db.execute(
            "UPDATE conversations SET deleted=1 WHERE id=?",
            params![deleted.id],
        )?;
        legacy(&base, &deleted.id, json!({}));
        legacy(
            &base,
            "foreign",
            config::workspace_metadata(&temp.path().join("foreign")),
        );
        drop(store);
        let (store, count) = SessionStore::open_scoped(
            &base,
            config::workspace_metadata(temp.path()),
            Some(&models::capture(&effective())),
        )?;
        assert_eq!(count, 0);
        assert_eq!(
            store.db.query_row(
                "SELECT count(*) FROM conversations WHERE deleted=0",
                [],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        Ok(())
    }
}
