use super::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn verified_runtime_rechecks_authorization_after_configuration_before_any_spawn()
-> crate::Result<()> {
    let project = tempfile::tempdir()?;
    std::fs::write(project.path().join("fixture.rs"), "fn fixture() {}\n")?;
    let mut config = ServerConfig::parse(
        "fixture",
        "manual",
        &json!({
            "command":std::env::current_exe()?, "extensions":[".rs"], "language_id":"rust"
        }),
    )?;
    config.trusted = true;
    config.enabled = true;
    let allowed = Arc::new(AtomicBool::new(true));
    let current = allowed.clone();
    let verify: runtime::Verify = Arc::new(move |_| {
        if current.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err("Explicit authorization was revoked.".into())
        }
    });
    let runtime = LspRuntime::new();
    runtime
        .configure_verified(project.path(), vec![config], Arc::new(|_| {}), verify)
        .await?;
    allowed.store(false, Ordering::Release);
    let query = Query {
        action: Action::DocumentSymbols,
        query: "fixture.rs".into(),
        ..Query::default()
    };
    let error = runtime
        .query(project.path(), query, &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("revoked"), "{error}");
    let state = runtime.status(project.path())?;
    assert!(state["servers"][0]["pid"].is_null());
    assert_eq!(state["servers"][0]["status"], "closed");
    runtime.close().await;
    Ok(())
}
