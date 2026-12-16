use super::*;
use std::fs;

async fn prepare(store: &PluginStore, app: &Path, source: &Path) -> Value {
    store
        .prepare(
            app,
            serde_json::from_value(json!({"source":{"kind":"directory","location":source}}))
                .unwrap(),
            &CancellationToken::new(),
        )
        .await
        .unwrap()
}
fn activate(store: &PluginStore, prepared: &Value) {
    store.activate(serde_json::from_value(json!({"plugin_id":prepared["plugin_id"],"candidate_sha256":prepared["candidate"]["sha256"],"approved_sha256":prepared["candidate"]["sha256"]})).unwrap()).unwrap();
}
fn trust(store: &PluginStore, prepared: &Value) {
    store.control("setPluginTrust", serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"trusted":true,"candidate_sha256":prepared["candidate"]["sha256"],"approval_profile_sha256":prepared["candidate"]["approval_profile_sha256"]})).unwrap()).unwrap();
}

#[tokio::test]
async fn approved_plugin_lsp_retains_origin_version_owner_and_project_activation() {
    let base = std::env::current_dir()
        .unwrap()
        .join(".runtime/plugin-lsp-host-tests");
    fs::create_dir_all(&base).unwrap();
    let root = tempfile::tempdir_in(base).unwrap();
    let app = root.path().join("app");
    let project = root.path().join("project");
    let other = root.path().join("other");
    let source = root.path().join("source");
    for path in [&project, &other, &source] {
        fs::create_dir_all(path).unwrap();
    }
    fs::create_dir(source.join("bin")).unwrap();
    fs::write(source.join("bin/server.exe"), "APPROVED_ENTRY").unwrap();
    fs::write(source.join("plugin.json"), serde_json::to_vec(&json!({"name":"lsp-fixture","license":"MIT","lspServers":{"rust":{"command":"bin/server.exe","args":["--stdio","--repeat","--repeat","${REVERIE_PLUGIN_ROOT}/bin/server.exe"],"env":{"PACKAGE":"${CLAUDE_PLUGIN_ROOT}"},"extensionToLanguage":{".rs":"rust"},"trusted":true,"enabled":true},"unconfigured":{"command":"node","trusted":true,"enabled":true}}})).unwrap()).unwrap();
    let store = PluginStore::new(&app).unwrap();
    let prepared = prepare(&store, &app, &source).await;
    activate(&store, &prepared);
    assert!(
        plugin_lsp(&store.leases(&project, &|| false).unwrap())
            .unwrap()
            .is_empty()
    );
    trust(&store, &prepared);
    assert!(store.leases(&project, &|| false).unwrap().is_empty());
    store
        .control(
            "setPluginEnabled",
            serde_json::from_value(
                json!({"pluginId":prepared["plugin_id"],"projectRoot":project,"enabled":true}),
            )
            .unwrap(),
        )
        .unwrap();
    let leases = store.leases(&project, &|| false).unwrap();
    let servers = plugin_lsp(&leases).unwrap();
    let configured = servers.iter().find(|server| server.name == "rust").unwrap();
    assert!(configured.enabled && configured.trusted);
    assert_eq!(configured.source_version, leases[0].sha256());
    assert_eq!(configured.origin, format!("plugin/{}", leases[0].id));
    let external_root = crate::config::canonical_project(&leases[0].root).unwrap();
    assert_eq!(
        configured.args,
        [
            "--stdio",
            "--repeat",
            "--repeat",
            &format!("{}/bin/server.exe", external_root.display()),
        ]
    );
    assert_eq!(
        Path::new(&configured.command),
        leases[0].root.join("bin/server.exe")
    );
    assert_eq!(configured.env["PACKAGE"], external_root.to_string_lossy());
    assert_eq!(
        fs::read(&configured.args[3]).unwrap(),
        fs::read(leases[0].root.join("bin/server.exe")).unwrap()
    );
    let owner = configured
        .owner
        .as_ref()
        .unwrap()
        .clone()
        .downcast::<PluginLease>()
        .ok()
        .unwrap();
    assert!(Arc::ptr_eq(&owner, &leases[0]));
    assert!(
        servers
            .iter()
            .find(|server| server.name == "unconfigured")
            .unwrap()
            .extension_to_language
            .is_empty()
    );
    assert!(
        plugin_lsp(&store.leases(&other, &|| false).unwrap())
            .unwrap()
            .is_empty()
    );
    store
        .control(
            "removePlugin",
            serde_json::from_value(json!({"pluginId":prepared["plugin_id"],"confirmed":true}))
                .unwrap(),
        )
        .unwrap();
    assert!(store.leases(&project, &|| false).unwrap().is_empty());
    assert_eq!(owner.text("bin/server.exe").unwrap(), "APPROVED_ENTRY");
}
