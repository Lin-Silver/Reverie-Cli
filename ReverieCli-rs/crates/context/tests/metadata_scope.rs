use reverie_context::{ContextEngine, scan};
use std::fs;

#[test]
fn nonstandard_git_and_common_directories_are_not_source_files() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("workspace");
    let metadata = project.join("managed/worktrees/active");
    fs::create_dir_all(&metadata).unwrap();
    fs::create_dir_all(project.join("managed/info")).unwrap();
    fs::write(project.join(".git"), "gitdir: ./managed/worktrees/active\n").unwrap();
    fs::write(metadata.join("commondir"), "../..\n").unwrap();
    fs::write(metadata.join("notes.md"), "internal workspace data").unwrap();
    fs::write(project.join("managed/info/exclude"), "ignored.md\n").unwrap();
    fs::write(project.join("managed/config.json"), "{}").unwrap();
    fs::write(project.join("ignored.md"), "ignored").unwrap();
    fs::write(project.join("source.md"), "workspace source").unwrap();
    let mut engine = ContextEngine::open(&project, &dir.path().join("context.db")).unwrap();
    engine.index(false).unwrap();
    assert_eq!(engine.paths("", 30).unwrap(), ["source.md"]);
    let watched = scan::watch_paths(&project, &|| false).unwrap();
    assert!(
        watched
            .git_metadata
            .contains(&project.join("managed/info/exclude"))
    );
    assert!(
        !watched
            .directories
            .contains(&project.join("managed/worktrees"))
    );
}

#[test]
fn replacing_equal_size_and_time_text_refreshes_hash_and_persisted_revision() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("src");
    fs::create_dir(&project).unwrap();
    let path = project.join("file.txt");
    fs::write(&path, "before").unwrap();
    let time = path.metadata().unwrap().modified().unwrap();
    let db = dir.path().join("ctx.db");
    let mut engine = ContextEngine::open(&project, &db).unwrap();
    engine.index(false).unwrap();
    let old = engine.query("before", 1, 100).unwrap().remove(0);
    let next = project.join("other.tmp");
    fs::write(&next, "newest").unwrap();
    fs::File::options()
        .write(true)
        .open(&next)
        .unwrap()
        .set_modified(time)
        .unwrap();
    fs::rename(&next, &path).unwrap();
    assert_eq!(path.metadata().unwrap().modified().unwrap(), time);
    assert!(engine.query("before", 1, 100).is_err());
    assert_eq!(engine.index(false).unwrap()["indexed"], 1);
    drop(engine);
    let reopened = ContextEngine::from_database(&db).unwrap();
    let hit = reopened.query("newest", 1, 100).unwrap().remove(0);
    assert_ne!(hit.content_hash, old.content_hash);
    assert_eq!(hit.revision, old.revision + 1);
    assert_eq!(hit.content, "newest");
}
