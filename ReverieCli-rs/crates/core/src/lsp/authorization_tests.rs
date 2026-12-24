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
    let (review, effective) = authorization.inspect_and_apply(config.clone()).unwrap();
    assert_eq!(review["authorization_revision"], 2);
    assert_eq!(review["trusted"], effective.trusted);
    assert_eq!(review["enabled"], effective.enabled);
    assert_eq!(review["identity_sha256"], effective.source_version);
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
    let (review, effective) = authorization.inspect_and_apply(config).unwrap();
    assert_eq!(review["authorization_revision"], 3);
    assert_eq!(review["trusted"], effective.trusted);
    assert_eq!(review["enabled"], effective.enabled);
    assert!(!effective.enabled && !effective.trusted);
}

#[tokio::test]
async fn existing_host_revoke_rechecks_the_identity_without_repeating_the_status_review()
-> crate::Result<()> {
    use super::authorization::{observe_file_hashes, take_file_hashes};
    use crate::{Kernel, host::KernelHost};
    use reverie_protocol::{Reply, Request};
    use serde_json::Value;
    use std::sync::Arc;

    async fn revoke(host: &KernelHost, payload: Value) -> Reply {
        host.dispatch(
            Request {
                id: json!("revoke"),
                action: "setLspTrust".into(),
                payload,
            },
            Arc::new(|_| {}),
        )
        .await
    }

    let temp = tempfile::tempdir()?;
    let project = temp.path().join("target");
    let foreign = temp.path().join("foreign");
    fs::create_dir_all(project.join(".reverie"))?;
    fs::create_dir_all(foreign.join(".reverie"))?;
    let executable = project.join("test-server.exe");
    fs::write(&executable, b"synthetic executable bytes, never launched")?;
    let lsp = serde_json::to_vec(&json!({
        "fixture":{"command":executable,"extensions":[".rs"],"language_id":"rust"}
    }))?;
    fs::write(project.join(".reverie/lsp.json"), &lsp)?;
    fs::write(foreign.join(".reverie/lsp.json"), &lsp)?;
    let app = temp.path().join("app");
    fs::create_dir_all(&app)?;
    let kernel = Kernel::with_app_root(project.clone(), app.clone())?;
    let store = Authorizations::open(&kernel.project_data_dir, &project)?;
    let config = crate::lsp::load_manual(&project)?.pop().unwrap();
    let review = store.inspect(&config)?;
    let identity = review["identity_sha256"].as_str().unwrap();
    store.set_trust(&config, identity, 0, true, &|| false)?;
    store.set_enabled(&config, identity, 1, true, &|| false)?;
    let effective = store.apply(config.clone())?;
    let host = KernelHost::new(kernel);

    let mut request = json!({"serverId":"manual:fixture",
        "identitySha256":identity,"authorizationRevision":2,"trusted":false});
    let mut stale = request.clone();
    stale["authorizationRevision"] = json!(1);
    assert_eq!(revoke(&host, stale).await.kind, "error");
    let mut wrong_identity = request.clone();
    wrong_identity["identitySha256"] = json!("0".repeat(64));
    assert_eq!(revoke(&host, wrong_identity).await.kind, "error");
    let mut wrong_project = request.clone();
    wrong_project["projectRoot"] = json!(foreign);
    assert_eq!(revoke(&host, wrong_project).await.kind, "error");
    assert!(store.verify_effective(&effective).is_ok());
    assert_eq!(
        fs::read_dir(app.join(".reverie/projects"))?
            .filter(|entry| {
                entry
                    .as_ref()
                    .is_ok_and(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            })
            .count(),
        1
    );

    request["projectRoot"] = json!(project);
    let measured_path = PathBuf::from(review["executable"].as_str().unwrap());
    observe_file_hashes(&measured_path);
    let result = revoke(&host, request).await;
    let hashes = take_file_hashes(&measured_path);
    assert_eq!(result.kind, "lsp.status");
    let row = result.fields["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["server_id"] == "manual:fixture")
        .unwrap();
    assert_eq!(row["authorization_revision"], 3);
    assert_eq!(row["identity_sha256"], identity);
    assert_eq!(row["trusted"], false);
    assert_eq!(row["enabled"], false);
    assert!(store.verify_effective(&effective).is_err());
    assert_eq!(
        hashes, 3,
        "two transaction identity checks plus the final runtime status"
    );
    Ok(())
}

#[test]
fn live_verification_rechecks_replaced_executables_once_per_gate() -> crate::Result<()> {
    use super::authorization::{observe_file_hashes, take_file_hashes};

    let (_, project, data, config) = fixture();
    let store = Authorizations::open(&data, &project)?;
    let review = store.inspect(&config)?;
    let identity = review["identity_sha256"].as_str().unwrap();
    store.set_trust(&config, identity, 0, true, &|| false)?;
    store.set_enabled(&config, identity, 1, true, &|| false)?;
    let effective = store.apply(config.clone())?;
    let executable = PathBuf::from(review["executable"].as_str().unwrap());

    // The same effective server is checked both before startup and before sending a query.
    observe_file_hashes(&executable);
    let before_start = store.verify_current(config.clone(), &effective);
    let start_hashes = take_file_hashes(&executable);
    before_start?;

    let mut changed = config.clone();
    changed.args.push("--different".into());
    assert!(store.verify_current(changed, &effective).is_err());
    let mut replacement = fs::read(&executable)?;
    replacement[0] ^= 1;
    fs::rename(&executable, executable.with_extension("previous"))?;
    fs::write(&executable, replacement)?;

    observe_file_hashes(&executable);
    let before_send = store.verify_current(config.clone(), &effective);
    let send_hashes = take_file_hashes(&executable);
    assert!(
        before_send.is_err(),
        "same-size replacement must invalidate approval"
    );
    let invalidated = store.inspect(&config)?;
    assert_eq!(invalidated["status"], "approval_invalidated");
    assert_eq!(invalidated["authorization_revision"], 2);
    assert_ne!(invalidated["identity_sha256"], identity);
    assert_eq!(
        (start_hashes, send_hashes),
        (1, 1),
        "each authorization gate must read fresh bytes exactly once"
    );
    Ok(())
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
