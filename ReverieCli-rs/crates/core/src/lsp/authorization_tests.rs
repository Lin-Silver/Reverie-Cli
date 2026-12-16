use super::{authorization::Authorizations, config::ServerConfig};
use serde_json::json;
use std::{fs, path::PathBuf};

fn fixture() -> (PathBuf, PathBuf, PathBuf, ServerConfig) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".runtime/lsp-authorization-tests")
        .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let executable = project.join("server.exe");
    fs::write(&executable, "synthetic local executable identity only").unwrap();
    let config = ServerConfig::parse(
        "fixture",
        "manual",
        &json!({"command":executable,
        "extensions":[".rs"],"language_id":"rust","trusted":true,"enabled":true,
        "args":["--stdio"],"env":{"TOKEN":"SYNTHETIC_PRIVATE_CREDENTIAL"}}),
    )
    .unwrap();
    (root.clone(), project, root.join("data"), config)
}

#[test]
fn approval_is_project_and_exact_identity_bound_persistent_and_revocable() {
    let (_, project, data, config) = fixture();
    let authorization = Authorizations::open(&data, &project).unwrap();
    let inspected = authorization.inspect(&config).unwrap();
    assert!(
        !inspected
            .to_string()
            .contains("SYNTHETIC_PRIVATE_CREDENTIAL")
    );
    assert_eq!(inspected["trusted"], false);
    assert_eq!(inspected["enabled"], false);
    let identity = inspected["identity_sha256"].as_str().unwrap();
    let revision = inspected["authorization_revision"].as_u64().unwrap();
    let trusted = authorization
        .set_trust(&config, identity, revision, true, &|| false)
        .unwrap();
    assert_eq!(trusted["trusted"], true);
    assert_eq!(trusted["enabled"], false);
    authorization
        .set_enabled(
            &config,
            identity,
            trusted["authorization_revision"].as_u64().unwrap(),
            true,
            &|| false,
        )
        .unwrap();
    drop(authorization);
    let authorization = Authorizations::open(&data, &project).unwrap();
    let effective = authorization.apply(config.clone()).unwrap();
    assert!(effective.enabled && effective.trusted);
    assert!(authorization.verify_effective(&effective).is_ok());
    assert!(authorization.verify_effective(&config).is_err());
    assert!(authorization.apply(effective.clone()).unwrap().enabled);
    assert!(Authorizations::open(&data, project.parent().unwrap()).is_err());
    let current = authorization.inspect(&config).unwrap();
    authorization
        .set_trust(
            &config,
            identity,
            current["authorization_revision"].as_u64().unwrap(),
            false,
            &|| false,
        )
        .unwrap();
    assert!(authorization.verify_effective(&effective).is_err());
    let effective = authorization.apply(config).unwrap();
    assert!(!effective.enabled && !effective.trusted);
}

#[test]
fn changed_config_or_executable_invalidates_and_stale_cancelled_writes_fail() {
    let (_, project, data, config) = fixture();
    let authorization = Authorizations::open(&data, &project).unwrap();
    let original = authorization.inspect(&config).unwrap();
    let identity = original["identity_sha256"].as_str().unwrap();
    authorization
        .set_trust(&config, identity, 0, true, &|| false)
        .unwrap();
    assert!(
        authorization
            .set_enabled(&config, identity, 0, true, &|| false)
            .is_err()
    );
    assert!(
        authorization
            .set_enabled(&config, identity, 1, true, &|| true)
            .is_err()
    );
    authorization
        .set_enabled(&config, identity, 1, true, &|| false)
        .unwrap();
    let approved = authorization.apply(config.clone()).unwrap();
    let mut changed = config.clone();
    changed.args.push("--new-permission".into());
    assert!(!authorization.apply(changed).unwrap().trusted);
    fs::write(&config.command, "different executable bytes").unwrap();
    assert!(authorization.verify_effective(&approved).is_err());
    assert!(!authorization.apply(config.clone()).unwrap().trusted);
    assert!(
        authorization
            .set_trust(&config, identity, 2, true, &|| false)
            .is_err()
    );
}

#[test]
fn missing_and_plugin_servers_cannot_be_granted_by_manual_authorization() {
    let (_, project, data, config) = fixture();
    let authorization = Authorizations::open(&data, &project).unwrap();
    let mut plugin = config.clone();
    plugin.origin = "plugin/example".into();
    assert!(authorization.inspect(&plugin).is_err());
    fs::remove_file(&config.command).unwrap();
    let missing = authorization.inspect(&config).unwrap();
    assert_eq!(missing["status"], "missing_executable");
    assert!(
        authorization
            .set_trust(
                &config,
                missing["identity_sha256"].as_str().unwrap(),
                0,
                true,
                &|| false
            )
            .is_err()
    );
}

#[test]
fn review_masks_literal_credential_arguments_but_binds_their_exact_identity() {
    let (_, project, data, mut config) = fixture();
    config.args.extend([
        "--token=AUTH_ARG_SECRET_0000000000".into(),
        "--password".into(),
        "AUTH_PASSWORD_0000000000".into(),
        "--ordinary-option=visible".into(),
    ]);
    let authorization = Authorizations::open(&data, &project).unwrap();
    let review = authorization.inspect(&config).unwrap();
    assert!(!review.to_string().contains("AUTH_ARG_SECRET"));
    assert!(!review.to_string().contains("AUTH_PASSWORD"));
    assert!(review.to_string().contains("ordinary-option=visible"));
    config.args[1] = "--token=DIFFERENT_PRIVATE_VALUE".into();
    assert_ne!(
        review["identity_sha256"],
        authorization.inspect(&config).unwrap()["identity_sha256"]
    );
}

#[test]
fn execution_root_resolves_relative_program_and_scripts_without_inheriting_grants() {
    let (root, project, data, _) = fixture();
    let execution = root.join("linked-worktree");
    for directory in [&project, &execution] {
        fs::create_dir_all(directory.join("bin")).unwrap();
        fs::write(
            directory.join("bin/server.exe"),
            "identical local executable",
        )
        .unwrap();
        fs::write(directory.join("server.js"), "identical script").unwrap();
    }
    let config = ServerConfig::parse(
        "relative",
        "manual",
        &json!({
            "command":"./bin/server.exe", "cwd":".", "args":["server.js"],
            "extensions":[".rs"], "language_id":"rust"
        }),
    )
    .unwrap();
    let original = Authorizations::open(&data, &project).unwrap();
    let review = original.inspect(&config).unwrap();
    let identity = review["identity_sha256"].as_str().unwrap();
    original
        .set_trust(&config, identity, 0, true, &|| false)
        .unwrap();
    original
        .set_enabled(&config, identity, 1, true, &|| false)
        .unwrap();
    let authorization =
        Authorizations::open_for_execution_with_cancel(&data, &project, &execution, &|| false)
            .unwrap();
    let other = authorization.inspect(&config).unwrap();
    assert_eq!(
        other["project_root"],
        serde_json::to_value(crate::config::canonical_project(&project).unwrap()).unwrap()
    );
    assert_eq!(
        other["execution_root"],
        serde_json::to_value(crate::config::canonical_project(&execution).unwrap()).unwrap()
    );
    assert_eq!(
        other["executable"],
        serde_json::to_value(execution.join("bin/server.exe").canonicalize().unwrap()).unwrap()
    );
    assert_ne!(review["identity_sha256"], other["identity_sha256"]);
    assert_eq!(other["trusted"], false);
    let identity = other["identity_sha256"].as_str().unwrap();
    authorization
        .set_trust(&config, identity, 2, true, &|| false)
        .unwrap();
    authorization
        .set_enabled(&config, identity, 3, true, &|| false)
        .unwrap();
    let effective = authorization.apply(config.clone()).unwrap();
    assert!(authorization.verify_effective(&effective).is_ok());
    assert!(original.verify_effective(&effective).is_err());
    fs::write(execution.join("server.js"), "changed execution-root script").unwrap();
    assert!(authorization.verify_effective(&effective).is_err());
    assert_eq!(
        authorization.inspect(&config).unwrap()["status"],
        "approval_invalidated"
    );
}

#[test]
fn authorization_initialization_lock_wait_can_be_cancelled() {
    use std::{
        io::{BufRead, Read, Write},
        process::{Command, Stdio},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };
    const CHILD: &str = "REVERIE_LSP_TEST_LOCK_PATH";
    if let Some(path) = std::env::var_os(CHILD) {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap();
        lock.lock().unwrap();
        println!("LSP_LOCK_HELD");
        std::io::stdout().flush().unwrap();
        let mut release = [0u8];
        std::io::stdin().read_exact(&mut release).unwrap();
        return;
    }
    let (_, project, data, _) = fixture();
    let authorization = Authorizations::open(&data, &project).unwrap();
    let database = data.join("lsp/approvals.sqlite3");
    let before = fs::read(&database).unwrap();
    drop(authorization);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "lsp::authorization_tests::authorization_initialization_lock_wait_can_be_cancelled",
            "--nocapture",
        ])
        .env(CHILD, data.join("lsp/.approvals.lock"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            if line.unwrap().contains("LSP_LOCK_HELD") {
                ready_tx.send(()).unwrap();
            }
        }
    });
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let worker_data = data.clone();
    let worker_project = project.clone();
    let worker = std::thread::spawn(move || {
        let result = Authorizations::open_with_cancel(&worker_data, &worker_project, &|| {
            let _ = started_tx.send(());
            worker_cancel.load(Ordering::SeqCst)
        });
        done_tx.send(result.map(|_| ())).unwrap();
    });
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    cancel.store(true, Ordering::SeqCst);
    let result = done_rx.recv_timeout(Duration::from_secs(1));
    child.stdin.take().unwrap().write_all(&[1]).unwrap();
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
    worker.join().unwrap();
    assert!(
        result
            .expect("Stop must finish while another process still holds the initialization lock")
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert_eq!(before, fs::read(database).unwrap());
}
