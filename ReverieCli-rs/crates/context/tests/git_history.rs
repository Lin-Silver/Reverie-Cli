use reverie_context::ContextEngine;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=Context Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn task(engine: &ContextEngine, extra: Value) -> Value {
    let mut request = json!({"query_type":"task","query":"renderer","max_tokens":12000});
    request
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    engine.lookup(&request).unwrap()
}

#[test]
fn task_git_history_is_a_separate_commit_bound_lane_and_respects_the_flag() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    git(&project, &["init", "--quiet"]);
    fs::write(
        project.join("renderer.py"),
        "def renderer():\n    return 'Vulkan'\n",
    )
    .unwrap();
    git(&project, &["add", "--", "renderer.py"]);
    git(
        &project,
        &["commit", "--quiet", "-m", "renderer 中文😀 initial source"],
    );
    let first = git(&project, &["rev-parse", "HEAD"]);
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let disabled = task(&engine, json!({"include_history":false}));
    assert_eq!(disabled["history"], json!([]));
    assert_eq!(disabled["git_history"]["status"], "not_requested");
    assert_eq!(disabled["components"]["history"], false);
    let result = task(&engine, json!({}));
    assert_eq!(result["components"]["history"], true);
    assert_eq!(result["git_history"]["head"], first);
    let commit = &result["history"][0];
    assert_eq!(commit["source"], "git_history");
    assert_eq!(commit["commit_id"], first);
    assert_eq!(commit["message"], "renderer 中文😀 initial source");
    assert_eq!(commit["files_changed"], json!(["renderer.py"]));
    assert_eq!(commit["message_sha256"].as_str().unwrap().len(), 64);
    assert!(
        commit["content_hash"].is_null(),
        "commit metadata cannot impersonate current file evidence"
    );
    assert!(result["evidence"].as_array().unwrap().iter().all(|item| {
        item["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|source| source != "git_history")
    }));
    fs::write(
        project.join("renderer.py"),
        "def renderer():\n    return 'Direct3D'\n",
    )
    .unwrap();
    git(&project, &["add", "--", "renderer.py"]);
    git(
        &project,
        &["commit", "--quiet", "-m", "renderer replacement"],
    );
    engine.index(false).unwrap();
    let second = git(&project, &["rev-parse", "HEAD"]);
    let updated = task(&engine, json!({}));
    assert_eq!(updated["git_history"]["head"], second);
    assert!(
        updated["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["commit_id"] == second)
    );
    assert!(
        task(&engine, json!({"include_history":false}))["history"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        engine
            .lookup(&json!({"query_type":"task","query":"renderer","include_history":"true"}))
            .is_err()
    );
}

#[test]
fn task_history_distinguishes_non_git_and_unborn_repositories_and_stays_inside_the_project() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("plain");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("renderer.txt"), "renderer\n").unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("plain.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let result = task(&engine, json!({}));
    assert_eq!(result["git_history"]["status"], "not_a_repository");
    assert_eq!(result["history"], json!([]));
    git(&project, &["init", "--quiet"]);
    assert_eq!(task(&engine, json!({}))["git_history"]["status"], "unborn");
    let nested = project.join("inside");
    fs::create_dir(&nested).unwrap();
    fs::write(project.join("outside.txt"), "OUTSIDE_PROJECT_HISTORY\n").unwrap();
    git(&project, &["add", "--", "outside.txt"]);
    git(
        &project,
        &[
            "commit",
            "--quiet",
            "-m",
            "renderer OUTSIDE_PROJECT_HISTORY",
        ],
    );
    fs::write(nested.join("renderer.txt"), "renderer\n").unwrap();
    git(&project, &["add", "--", "inside/renderer.txt"]);
    git(
        &project,
        &["commit", "--quiet", "-m", "renderer INSIDE_PROJECT_HISTORY"],
    );
    let mut inner = ContextEngine::open(&nested, &root.path().join("inner.sqlite3")).unwrap();
    inner.index(false).unwrap();
    let result = task(&inner, json!({}));
    let text = serde_json::to_string(&result["history"]).unwrap();
    assert!(text.contains("INSIDE_PROJECT_HISTORY"));
    assert!(!text.contains("OUTSIDE_PROJECT_HISTORY"));
    assert_eq!(
        result["history"][0]["files_changed"],
        json!(["renderer.txt"])
    );
}

#[test]
fn task_history_redacts_credential_metadata_and_preserves_cancellation_and_whole_output_budget() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    git(&project, &["init", "--quiet"]);
    fs::write(project.join("renderer.txt"), "renderer\n").unwrap();
    git(&project, &["add", "--", "renderer.txt"]);
    git(
        &project,
        &[
            "commit",
            "--quiet",
            "-m",
            "renderer token = 'SYNTHETIC_SECRET_123456789'",
        ],
    );
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let result = task(&engine, json!({}));
    assert!(
        !serde_json::to_string(&result)
            .unwrap()
            .contains("SYNTHETIC_SECRET_123456789")
    );
    assert_eq!(result["history"][0]["message_status"], "redacted");
    assert_ne!(
        result["history"][0]["message_sha256"],
        result["history"][0]["rendered_message_sha256"]
    );
    let model = reverie_context::render_model_context(&result, 1200).unwrap();
    assert!(model.content.contains("git_history"));
    assert!(model.estimated_tokens <= 1200);
    assert!(
        engine
            .lookup_with_cancel(&json!({"query_type":"task","query":"renderer"}), &|| true)
            .is_err()
    );
    let explore = engine
        .lookup(&json!({"query_type":"explore","query":"renderer","include_history":true}))
        .unwrap();
    assert_eq!(explore["history"], json!([]));
    assert_eq!(explore["git_history"]["status"], "not_requested");
    assert!(explore["git_history"].get("project_root").is_none());
    let checks = std::cell::Cell::new(0);
    assert!(
        engine
            .lookup_with_cancel(&json!({"query_type":"task","query":"renderer"}), &|| {
                let next = checks.get() + 1;
                checks.set(next);
                next > 3
            })
            .is_err()
    );
    assert_eq!(git(&project, &["status", "--porcelain"]), "");
    for budget in [0, 1, 32, 100, 1200] {
        let bounded = reverie_context::bounded_output(result.clone(), budget).unwrap();
        assert!(bounded.output.chars().count() / 4 <= budget);
    }
}

#[test]
fn task_history_resolves_linked_worktrees_and_separate_git_directories_without_scanning_git_data() {
    let root = tempfile::tempdir().unwrap();
    let original = root.path().join("original");
    fs::create_dir(&original).unwrap();
    let admin = root.path().join("git-data");
    git(
        &original,
        &[
            "init",
            "--quiet",
            "--separate-git-dir",
            admin.to_str().unwrap(),
        ],
    );
    fs::write(original.join("renderer.txt"), "renderer\n").unwrap();
    git(&original, &["add", "--", "renderer.txt"]);
    git(
        &original,
        &["commit", "--quiet", "-m", "renderer linked source"],
    );
    let linked = root.path().join("linked 空格😀");
    git(
        &original,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    let head = git(&original, &["rev-parse", "HEAD"]);
    for project in [&original, &linked] {
        let mut engine = ContextEngine::open(
            project,
            &root.path().join(format!(
                "{}.sqlite3",
                project.file_name().unwrap().to_string_lossy()
            )),
        )
        .unwrap();
        assert_eq!(engine.index(false).unwrap()["indexed"], 1);
        let result = task(&engine, json!({}));
        assert_eq!(result["git_history"]["head"], head);
        assert_eq!(
            result["history"][0]["files_changed"],
            json!(["renderer.txt"])
        );
    }
    let engine = ContextEngine::from_database(&root.path().join("original.sqlite3")).unwrap();
    let branch = git(&original, &["symbolic-ref", "--short", "HEAD"]);
    let branch_ref = admin.join("refs/heads").join(branch);
    fs::write(&branch_ref, format!("{}\n", "f".repeat(40))).unwrap();
    let corrupt_head = task(&engine, json!({}));
    assert_eq!(corrupt_head["git_history"]["status"], "failed");
    fs::write(&branch_ref, format!("{head}\n")).unwrap();
    fs::write(admin.join("config"), "[malformed\n").unwrap();
    let failed = task(&engine, json!({}));
    assert_eq!(failed["git_history"]["status"], "failed");
    assert_eq!(failed["components"]["history"], false);
    assert!(failed["git_history"]["error"].is_string());
}

#[test]
fn task_history_never_executes_a_repository_configured_signature_verifier() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    git(&project, &["init", "--quiet"]);
    fs::write(project.join("renderer.txt"), "renderer\n").unwrap();
    git(&project, &["add", "--", "renderer.txt"]);
    let tree = git(&project, &["write-tree"]);
    let raw_commit = root.path().join("signed-commit.txt");
    fs::write(&raw_commit, format!("tree {tree}\nauthor Context Fixture <fixture@localhost> 1796500000 +0000\ncommitter Context Fixture <fixture@localhost> 1796500000 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n invalid-fixture-signature\n -----END PGP SIGNATURE-----\n\nrenderer signed fixture\n")).unwrap();
    let commit = git(
        &project,
        &[
            "hash-object",
            "-t",
            "commit",
            "-w",
            raw_commit.to_str().unwrap(),
        ],
    );
    git(&project, &["update-ref", "HEAD", &commit]);
    let marker = root.path().join("verifier-invoked.txt");
    #[cfg(windows)]
    let verifier = {
        let file = root.path().join("signature-verifier.cmd");
        fs::write(
            &file,
            format!(
                "@echo off\r\necho invoked>\"{}\"\r\nexit /b 1\r\n",
                marker.display()
            ),
        )
        .unwrap();
        file
    };
    #[cfg(not(windows))]
    let verifier = {
        use std::os::unix::fs::PermissionsExt;
        let file = root.path().join("signature-verifier");
        let target = marker.to_string_lossy().replace('\'', "'\\''");
        fs::write(
            &file,
            format!("#!/bin/sh\nprintf invoked > '{target}'\nexit 1\n"),
        )
        .unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        file
    };
    git(
        &project,
        &["config", "gpg.program", verifier.to_str().unwrap()],
    );
    git(&project, &["config", "log.showSignature", "true"]);
    git(
        &project,
        &["log", "--show-signature", "--max-count=1", "--format=%H"],
    );
    assert!(
        marker.is_file(),
        "The isolated signature-verifier fixture must actually execute when explicitly requested"
    );
    fs::remove_file(&marker).unwrap();
    let mut engine = ContextEngine::open(&project, &root.path().join("context.sqlite3")).unwrap();
    engine.index(false).unwrap();
    let result = task(&engine, json!({}));
    assert!(
        !marker.exists(),
        "A read-only Context history query executed the repository's external verifier"
    );
    assert_eq!(result["git_history"]["status"], "ready");
    assert_eq!(result["history"][0]["commit_id"], commit);
}
