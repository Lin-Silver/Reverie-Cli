use super::*;
use serde_json::json;
use std::fs;
use tokio_util::sync::CancellationToken;

fn directory() -> tempfile::TempDir {
    let root = std::env::current_dir()
        .unwrap()
        .join(".runtime/plugin-lsp-tests");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[tokio::test]
async fn plugin_lsp_rejects_invalid_execution_configuration_before_registration() {
    for configuration in [
        json!({"command":"fixture-lsp","args":["--stdio",9],"extensionToLanguage":{".rs":"rust"}}),
        json!({"command":"fixture-lsp","extensionToLanguage":{"../escape":"rust"}}),
        json!({"command":"fixture-lsp","transport":"tcp","extensionToLanguage":{".rs":"rust"}}),
    ] {
        let base = directory();
        let app = base.path().join("app");
        let source = base.path().join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("plugin.json"),
            serde_json::to_vec(
                &json!({"name":"lsp-fixture","lspServers":{"fixture":configuration}}),
            )
            .unwrap(),
        )
        .unwrap();
        let store = PluginStore::new(&app).unwrap();
        let result = store
            .prepare(
                &app,
                serde_json::from_value(json!({"source":{"kind":"directory","location":source}}))
                    .unwrap(),
                &CancellationToken::new(),
            )
            .await;
        assert!(
            result.is_err(),
            "Malformed LSP execution configuration was registered: {configuration}"
        );
        assert!(store.state(None).unwrap().records.is_empty());
    }
}
