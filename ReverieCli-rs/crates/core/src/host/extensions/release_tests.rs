use super::*;

#[tokio::test]
async fn mcp_release_does_not_initialize_connector_credentials_or_forward_them() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    let app = root.path().join("app");
    std::fs::create_dir_all(&project).unwrap();
    let host = KernelHost::new(crate::Kernel::with_app_root(project, app).unwrap());
    let ordinary = mcp::ServerConfig::parse(
        "ordinary",
        "manual",
        &json!({"url":"https://example.test/mcp","trust":true}),
    )
    .unwrap();
    let mut account = ordinary.clone();
    account.name = "account".into();
    account.credential_ref = Some("retained-reference".into());
    let authorization = host
        .mcp_authorization(&[ordinary.clone(), account], &CancellationToken::new())
        .await
        .unwrap();
    assert!(host.connectors.lock().unwrap().is_none());
    assert!(authorization.headers.is_empty());
    assert_eq!(authorization.servers.len(), 1);
    assert_eq!(authorization.servers[0].id(), ordinary.id());
    assert_eq!(authorization.diagnostics[0]["status"], "connector_deferred");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(host.mcp_authorization(&[ordinary], &cancel).await.is_err());
    assert!(host.connectors.lock().unwrap().is_none());
}
