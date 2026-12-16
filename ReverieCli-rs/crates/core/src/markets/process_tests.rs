use super::*;
use reverie_platform::command::ProcessTree;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

fn node() -> String {
    std::env::var("MARKETS_TEST_NODE").unwrap_or_else(|_| "node".into())
}

fn alive(pid: u32) -> bool {
    std::process::Command::new(node()).args(["-e","try { process.kill(Number(process.argv[1]),0); process.exit(0) } catch { process.exit(1) }",&pid.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status|status.success())
}

async fn marker(path: &Path) -> u32 {
    let start = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pid) = text.parse::<u32>()
        {
            return pid;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "Missing process marker {}",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn cleanup_owned(pid: u32) {
    #[cfg(windows)]
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(unix)]
    let _ = std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[tokio::test]
async fn git_cancel_reaps_owned_descendants_and_preserves_unrelated_process() {
    let temporary = tempfile::tempdir().unwrap();
    let script = temporary.path().join("fixture.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),cp=require('node:child_process'),path=require('node:path');const [mode,root]=process.argv.slice(2);fs.writeFileSync(path.join(root,mode+'.pid'),String(process.pid));if(mode==='parent')cp.spawn(process.execPath,[__filename,'descendant',root],{stdio:'inherit',windowsHide:true});setInterval(()=>{},1000);"#).unwrap();
    let mut sentinel = Command::new(node());
    sentinel
        .arg(&script)
        .arg("unrelated")
        .arg(temporary.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let (mut unrelated, mut unrelated_tree) = ProcessTree::spawn(&mut sentinel).unwrap();
    let unrelated_pid = marker(&temporary.path().join("unrelated.pid")).await;
    let alias = format!(
        "alias.market-fixture=!\"{}\" \"{}\" parent \"{}\"",
        node().replace('\\', "/"),
        script.to_string_lossy().replace('\\', "/"),
        temporary.path().to_string_lossy().replace('\\', "/")
    );
    let cancel = CancellationToken::new();
    let request = cancel.clone();
    let pending = tokio::spawn(async move {
        git_input(
            &["-c".into(), alias, "market-fixture".into()],
            Some(&vec![7; 8 * 1024 * 1024]),
            &request,
        )
        .await
    });
    let parent = marker(&temporary.path().join("parent.pid")).await;
    let descendant = marker(&temporary.path().join("descendant.pid")).await;
    cancel.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(5), pending)
        .await
        .unwrap()
        .unwrap();
    let stopped = Instant::now();
    while (alive(parent) || alive(descendant)) && stopped.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let parent_alive = alive(parent);
    let descendant_alive = alive(descendant);
    let unrelated_alive = alive(unrelated_pid);
    if parent_alive {
        cleanup_owned(parent);
    }
    if descendant_alive {
        cleanup_owned(descendant);
    }
    unrelated_tree.stop().unwrap();
    let _ = unrelated.wait().await;
    assert!(outcome.unwrap_err().to_string().contains("cancelled"));
    assert!(
        !parent_alive,
        "Cancelled Git left its owned Node parent alive"
    );
    assert!(
        !descendant_alive,
        "Cancelled Git left its owned descendant alive"
    );
    assert!(unrelated_alive, "Cancellation killed an unrelated process");
}

#[tokio::test]
async fn git_still_returns_normal_stdout_and_errors() {
    let cancel = CancellationToken::new();
    assert!(
        String::from_utf8(git(&["--version".into()], &cancel).await.unwrap())
            .unwrap()
            .starts_with("git version")
    );
    assert!(
        git(&["not-a-market-command".into()], &cancel)
            .await
            .unwrap_err()
            .to_string()
            .contains("Git marketplace read failed")
    );
}

#[tokio::test]
async fn catalog_fetch_reads_fixed_manifest_without_downloading_unrelated_blob() {
    let temporary = tempfile::tempdir().unwrap();
    let source = temporary.path().join("source");
    let destination = temporary.path().join("catalog.git");
    fs::create_dir_all(source.join(".agents/plugins")).unwrap();
    let cancel = CancellationToken::new();
    let manifest=br#"{"plugins":[{"name":"local","source":{"source":"local","path":"./plugins/local"}},{"name":"external","source":{"source":"url","url":"https://example.invalid/must-not-fetch.git"}}]}"#;
    fs::write(source.join(".agents/plugins/marketplace.json"), manifest).unwrap();
    fs::write(source.join("unrelated.bin"), vec![7u8; 2 * 1024 * 1024]).unwrap();
    let source_text = source.to_string_lossy().into_owned();
    let destination_text = destination.to_string_lossy().into_owned();
    git(&["init".into(), source_text.clone()], &cancel)
        .await
        .unwrap();
    for args in [
        vec!["config", "uploadpack.allowFilter", "true"],
        vec!["config", "uploadpack.allowAnySHA1InWant", "true"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Market fixture",
            "-c",
            "user.email=fixture@localhost",
            "commit",
            "-m",
            "Fixed catalog fixture",
        ],
    ] {
        let mut command = vec!["-C".into(), source_text.clone()];
        command.extend(args.into_iter().map(str::to_owned));
        git(&command, &cancel).await.unwrap();
    }
    let commit = String::from_utf8(
        git(
            &[
                "-C".into(),
                source_text.clone(),
                "rev-parse".into(),
                "HEAD".into(),
            ],
            &cancel,
        )
        .await
        .unwrap(),
    )
    .unwrap()
    .trim()
    .to_owned();
    git(
        &["init".into(), "--bare".into(), destination_text.clone()],
        &cancel,
    )
    .await
    .unwrap();
    let location = if cfg!(windows) {
        format!("file:///{}", source_text.replace('\\', "/"))
    } else {
        format!("file://{source_text}")
    };
    fetch_catalog(&destination_text, &location, &cancel)
        .await
        .unwrap();
    let read = catalog_git(
        &destination_text,
        &location,
        &[
            "show".into(),
            format!("{commit}:.agents/plugins/marketplace.json"),
        ],
        &cancel,
    )
    .await
    .unwrap();
    assert_eq!(read, manifest);
    let missing = String::from_utf8(
        git(
            &[
                "-C".into(),
                destination_text.clone(),
                "rev-list".into(),
                "--objects".into(),
                "--missing=print".into(),
                commit,
            ],
            &cancel,
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert!(
        missing.lines().any(|line| line.starts_with('?')),
        "Unrelated asset blob should remain unfetched"
    );
    let config = fs::read_to_string(destination.join("config")).unwrap();
    assert!(
        !config.contains("reverie-market"),
        "Source binding must remain child-scoped"
    );
}
