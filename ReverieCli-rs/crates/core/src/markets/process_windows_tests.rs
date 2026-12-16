use super::*;
use std::{fs, io::Read, os::windows::ffi::OsStrExt};

#[tokio::test]
async fn deep_bare_cache_keeps_its_identity_and_original_archive_bytes() {
    deep_cache("fixed-repository-cache", 290).await;
}

#[tokio::test]
async fn deep_bare_cache_without_a_short_name_keeps_all_original_archive_assertions() {
    deep_cache("x", 420).await;
}

async fn deep_cache(component: &str, minimum: usize) {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("source");
    fs::create_dir(&source).unwrap();
    let bytes = "---\nname: deep-cache\ndescription: exact bytes\n---\n中文 λ\n".as_bytes();
    fs::write(source.join("SKILL.md"), bytes).unwrap();
    let cancel = CancellationToken::new();
    let source_text = source.to_string_lossy().into_owned();
    git(&["init".into(), source_text.clone()], &cancel)
        .await
        .unwrap();
    for args in [
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Deep cache fixture",
            "-c",
            "user.email=fixture@localhost",
            "commit",
            "-m",
            "Original bytes",
        ],
    ] {
        let mut command = vec!["-C".into(), source_text.clone()];
        command.extend(args.into_iter().map(str::to_owned));
        git(&command, &cancel).await.unwrap();
    }
    let mut repository = temporary.path().join("deep-bare-cache");
    while repository.as_os_str().encode_wide().count() < minimum {
        repository.push(component);
    }
    fs::create_dir_all(&repository).unwrap();
    let original = crate::config::canonical_project(&repository).unwrap();
    let directory = original.to_string_lossy().into_owned();
    let (alias, cwd, alias_guard) = windows::repository(&repository, &cancel).await.unwrap();
    assert_eq!(
        crate::config::canonical_project(std::path::Path::new(&alias)).unwrap(),
        original
    );
    assert!(alias.encode_utf16().count() < 240);
    assert!(cwd.unwrap().as_os_str().encode_wide().count() < 200);
    let temporary_alias = alias_guard.is_some();
    drop(alias_guard);
    if temporary_alias {
        assert!(fs::metadata(&alias).is_err());
        assert!(!original.join(".reverie-git-device.json").exists());
    }
    bare_git(&directory, &["init".into(), "--bare".into()], &cancel)
        .await
        .unwrap();
    let common = bare_git(
        &directory,
        &[
            "rev-parse".into(),
            "--path-format=absolute".into(),
            "--git-common-dir".into(),
        ],
        &cancel,
    )
    .await
    .unwrap();
    let common = String::from_utf8(common).unwrap();
    assert_eq!(
        crate::config::canonical_project(std::path::Path::new(common.trim())).unwrap(),
        original
    );
    let location = format!("file:///{}", source_text.replace('\\', "/"));
    fetch_catalog(&directory, &location, &cancel).await.unwrap();
    let commit = String::from_utf8(
        bare_git(
            &directory,
            &["rev-parse".into(), "FETCH_HEAD".into()],
            &cancel,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    let commit = commit.trim();
    prefetch_package_objects(&directory, &location, commit, &cancel)
        .await
        .unwrap();
    let archive = original.join("original.zip");
    catalog_git(
        &directory,
        &location,
        &[
            "-c".into(),
            "core.autocrlf=false".into(),
            "archive".into(),
            "--format=zip".into(),
            format!("--output={}", archive.display()),
            commit.into(),
        ],
        &cancel,
    )
    .await
    .unwrap();
    let mut zip = zip::ZipArchive::new(fs::File::open(archive).unwrap()).unwrap();
    let mut archived = Vec::new();
    zip.by_name("SKILL.md")
        .unwrap()
        .read_to_end(&mut archived)
        .unwrap();
    assert_eq!(archived, bytes);
    assert_eq!(
        catalog_git(
            &directory,
            &location,
            &["show".into(), format!("{commit}:SKILL.md")],
            &cancel
        )
        .await
        .unwrap(),
        bytes
    );
    assert!(original.join("HEAD").is_file());
    let config = fs::read_to_string(original.join("config")).unwrap();
    assert!(!config.contains("reverie-market"));
    assert!(!config.contains("MARKET~"));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(
        bare_git(&directory, &["rev-parse".into(), "HEAD".into()], &cancelled)
            .await
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
}

fn unshortenable_repository(root: &std::path::Path) -> std::path::PathBuf {
    let mut repository = root.join("cache-中文😀");
    while repository.as_os_str().encode_wide().count() < 420 {
        repository.push("x");
    }
    fs::create_dir_all(&repository).unwrap();
    repository
}

#[tokio::test]
async fn git_device_lock_wait_is_cancellable_without_releasing_the_owner() {
    let temporary = tempfile::tempdir().unwrap();
    let repository = unshortenable_repository(temporary.path());
    let cancel = CancellationToken::new();
    let (alias, _, owner) = windows::repository(&repository, &cancel).await.unwrap();
    let owner = owner.expect("420 one-letter components require the device fallback");
    let waiting = windows::repository(&repository, &cancel);
    tokio::pin!(waiting);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut waiting)
            .await
            .is_err()
    );
    cancel.cancel();
    let result = tokio::time::timeout(std::time::Duration::from_secs(1), &mut waiting)
        .await
        .unwrap();
    assert!(
        result
            .err()
            .expect("cancelled lock wait must fail")
            .to_string()
            .contains("cancelled")
    );
    assert!(fs::metadata(&alias).unwrap().is_dir());
    drop(owner);
    assert!(fs::metadata(alias).is_err());
    assert!(!repository.join(".reverie-git-device.json").exists());
}

#[tokio::test]
async fn git_device_killed_owner_recovers_only_its_exact_journal() {
    const CHILD: &str = "REVERIE_GIT_DEVICE_CRASH_CHILD";
    const TEST: &str =
        "markets::process::windows_tests::git_device_killed_owner_recovers_only_its_exact_journal";
    if let Some(repository) = std::env::var_os(CHILD) {
        let repository = std::path::PathBuf::from(repository);
        let cancel = CancellationToken::new();
        let (alias, _, owner) = windows::repository(&repository, &cancel).await.unwrap();
        let _owner = owner.expect("child must hold the actual device lease");
        fs::write(repository.join("child-ready"), alias).unwrap();
        std::future::pending::<()>().await;
        unreachable!();
    }
    let temporary = tempfile::tempdir().unwrap();
    let repository = unshortenable_repository(temporary.path());
    fs::write(repository.join("sentinel.bin"), b"original managed cache").unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST, "--nocapture"])
        .env(CHILD, &repository)
        .stdout(fs::File::create(temporary.path().join("child.stdout.log")).unwrap())
        .stderr(fs::File::create(temporary.path().join("child.stderr.log")).unwrap())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let ready = loop {
        if repository.join("child-ready").is_file() {
            break true;
        }
        if child.try_wait().unwrap().is_some() || std::time::Instant::now() >= deadline {
            break false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    };
    // Never leave our own helper running when a readiness assertion fails.
    let killed = child.kill();
    let exit = child.wait().unwrap();
    assert!(
        ready,
        "actual child did not create its verified device lease"
    );
    killed.unwrap();
    assert!(!exit.success());
    let old_journal = fs::read(repository.join(".reverie-git-device.json")).unwrap();
    let old_alias = fs::read_to_string(repository.join("child-ready")).unwrap();
    assert!(fs::metadata(&old_alias).unwrap().is_dir());
    let cancel = CancellationToken::new();
    let (alias, _, owner) = windows::repository(&repository, &cancel).await.unwrap();
    let mut owner = owner.unwrap();
    assert_eq!(alias, old_alias);
    assert_ne!(
        fs::read(repository.join(".reverie-git-device.json")).unwrap(),
        old_journal
    );
    assert_eq!(
        fs::read(repository.join("sentinel.bin")).unwrap(),
        b"original managed cache"
    );
    owner.close().unwrap();
    assert!(fs::metadata(alias).is_err());
    assert!(!repository.join(".reverie-git-device.json").exists());
}

#[tokio::test]
async fn git_device_rejects_foreign_recovery_journal_without_changing_it() {
    let temporary = tempfile::tempdir().unwrap();
    let repository = unshortenable_repository(temporary.path());
    let bytes = br#"{"schema":1,"name":"C:","target":"unrelated target","nonce":"00000000-0000-0000-0000-000000000000"}"#;
    let journal = repository.join(".reverie-git-device.json");
    fs::write(&journal, bytes).unwrap();
    let error = windows::repository(&repository, &CancellationToken::new())
        .await
        .err()
        .expect("foreign journal must fail closed");
    assert!(error.to_string().contains("another cache"));
    assert_eq!(fs::read(journal).unwrap(), bytes);
}

#[tokio::test]
async fn git_device_running_child_cancel_and_future_drop_both_release_the_alias() {
    let temporary = tempfile::tempdir().unwrap();
    let repository = unshortenable_repository(temporary.path());
    let directory = repository.to_string_lossy().into_owned();
    bare_git(
        &directory,
        &["init".into(), "--bare".into()],
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let fixture = temporary.path().join("owned-child.cjs");
    fs::write(&fixture, "require('node:fs').writeFileSync(process.argv[2],String(process.pid));setInterval(()=>{},1000)").unwrap();
    let node = std::env::var("MARKETS_TEST_NODE").unwrap_or_else(|_| "node".into());
    for abort in [false, true] {
        let marker = temporary
            .path()
            .join(if abort { "drop.pid" } else { "cancel.pid" });
        let command = format!(
            "alias.device-fixture=!\"{}\" \"{}\" \"{}\"",
            node.replace('\\', "/"),
            fixture.to_string_lossy().replace('\\', "/"),
            marker.to_string_lossy().replace('\\', "/")
        );
        let args = vec!["-c".into(), command, "device-fixture".into()];
        let cancel = CancellationToken::new();
        let running = cancel.clone();
        let root = directory.clone();
        let task = tokio::spawn(async move { bare_git(&root, &args, &running).await });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !marker.is_file() && !task.is_finished() && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let started = marker.is_file();
        if !started {
            task.abort();
            let _ = task.await;
            panic!("actual Git-owned Node did not start");
        }
        let journal: serde_json::Value =
            serde_json::from_slice(&fs::read(repository.join(".reverie-git-device.json")).unwrap())
                .unwrap();
        let alias = format!("\\\\.\\{}\\", journal["name"].as_str().unwrap());
        assert!(fs::metadata(&alias).unwrap().is_dir());
        let pid = fs::read_to_string(&marker).unwrap();
        if abort {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        } else {
            cancel.cancel();
            let result = tokio::time::timeout(std::time::Duration::from_secs(2), task)
                .await
                .unwrap()
                .unwrap();
            assert!(result.unwrap_err().to_string().contains("cancelled"));
        }
        assert!(fs::metadata(alias).is_err());
        assert!(!repository.join(".reverie-git-device.json").exists());
        let exited = std::process::Command::new(&node).args(["-e", "try{process.kill(Number(process.argv[1]),0);process.exit(1)}catch{process.exit(0)}", pid.trim()]).status().unwrap();
        assert!(
            exited.success(),
            "owned Git child survived cancellation/drop"
        );
    }
}
