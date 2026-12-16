use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) async fn server(body: Value, status: u16) -> (String, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut buffer = [0; 1024];
            let count = socket.read(&mut buffer).await.unwrap();
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
            if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let body = body.to_string();
        socket.write_all(format!("HTTP/1.1 {status} fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        String::from_utf8(bytes).unwrap()
    });
    (address, server)
}

fn fixture(url: &str) -> (tempfile::TempDir, KernelHost, ConfigStore) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let kernel = Kernel::with_app_root(project, dir.path().join("app")).unwrap();
    let store = ConfigStore::at(kernel.config.path.clone());
    crate::config::atomic_json(
        &store.path,
        &json!({"mode":"reverie","auto_index":false,
        "active_model_source":"standard","models":[],
        "modelscope":{"api_key_env":"REVERIE_CATALOG_TEST_UNSET"},
        "nvidia":{"api_url":url,"api_key":"catalog-fixture-key"}}),
    )
    .unwrap();
    (dir, KernelHost::new(kernel), store)
}

fn source(reply: &Value) -> &Value {
    reply["models"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "nvidia")
        .unwrap()
}

#[tokio::test]
async fn nvidia_catalog_refresh_uses_explicit_source_and_preserves_builtin_profiles() {
    let (url, server) = server(json!({"data":[
        {"id":"minimaxai/minimax-m3.1-flash"},
        {"id":"fixture/visual","input_modalities":["text","image","video"],"max_output_tokens":7000,"capabilities":{"tool_calling":false}},
        {"id":"FIXTURE/VISUAL","display_name":"duplicate"},
        {"id":"fixture/embed","output_modalities":["embedding"]}
    ]}), 200).await;
    let (_dir, host, store) = fixture(&url);
    let reply = host
        .begin_model_refresh(&json!({"source":"nvidia"}))
        .unwrap()
        .fetch()
        .await
        .unwrap();
    let catalog = source(&reply);
    assert_eq!(catalog["catalog_live"], true);
    assert_eq!(catalog["models"].as_array().unwrap().len(), 2);
    let rows = catalog["models"].as_array().unwrap();
    let minimax = rows
        .iter()
        .find(|row| row["id"] == "minimaxai/minimax-m3.1-flash")
        .unwrap();
    assert_eq!(minimax["max_output_tokens"], 65536);
    assert!(
        minimax["reasoning"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|option| option["id"] == "xhigh")
    );
    let visual = rows
        .iter()
        .find(|row| row["id"] == "fixture/visual")
        .unwrap();
    assert_eq!(visual["vision_modalities"], json!(["image", "video"]));
    assert_eq!(visual["tool_calling"], false);
    let saved = store.effective().unwrap();
    assert!(saved["modelscope"]["model_catalog"].is_null());
    assert_eq!(saved["active_model_source"], "standard");
    assert!(!reply.to_string().contains("catalog-fixture-key"));
    let request = server.await.unwrap().to_ascii_lowercase();
    assert!(request.starts_with("get /v1/models http/1.1"));
    assert!(request.contains("authorization: bearer catalog-fixture-key"));
}

#[tokio::test]
async fn nvidia_catalog_refresh_keeps_success_on_failure_and_replaces_with_empty_success() {
    let (url, server) = server(json!({"data":[]}), 200).await;
    let (_dir, host, store) = fixture(&url);
    let old = json!({"connection_key":crate::nvidia::connection_key(&store.effective().unwrap()["nvidia"]),"models":[{"id":"old-model"}]});
    store
        .update_provider("nvidia", false, |cfg| {
            cfg["model_catalog"] = old.clone();
            Ok(())
        })
        .unwrap();
    let reply = host
        .begin_model_refresh(&json!({"source":"nvidia"}))
        .unwrap()
        .fetch()
        .await
        .unwrap();
    assert!(source(&reply)["models"].as_array().unwrap().is_empty());
    assert_eq!(source(&reply)["catalog_live"], true);
    server.await.unwrap();

    let (url, server) = self::server(json!({"error":"private body must not escape"}), 503).await;
    store
        .update_provider("nvidia", false, |cfg| {
            cfg["api_url"] = json!(url);
            Ok(())
        })
        .unwrap();
    let before = std::fs::read(&store.path).unwrap();
    let reply = host
        .begin_model_refresh(&json!({"source":"nvidia"}))
        .unwrap()
        .fetch()
        .await
        .unwrap();
    assert!(
        reply["catalog_error"]
            .as_str()
            .is_some_and(|message| message.contains("503"))
    );
    assert_eq!(std::fs::read(&store.path).unwrap(), before);
    assert!(!reply.to_string().contains("private body"));
    server.await.unwrap();
}

#[tokio::test]
async fn nvidia_catalog_refresh_never_overwrites_newer_catalog_or_connection() {
    let (url, server) = server(json!({"data":[{"id":"stale-result"}]}), 200).await;
    let (_dir, host, store) = fixture(&url);
    let pending = host
        .begin_model_refresh(&json!({"source":"nvidia"}))
        .unwrap();
    let newer = json!({"connection_key":crate::nvidia::connection_key(&store.effective().unwrap()["nvidia"]),"models":[{"id":"newer-result"}]});
    store
        .update_provider("nvidia", false, |cfg| {
            cfg["model_catalog"] = newer.clone();
            Ok(())
        })
        .unwrap();
    let reply = pending.fetch().await.unwrap();
    assert_eq!(source(&reply)["models"][0]["id"], "newer-result");
    assert_eq!(store.effective().unwrap()["nvidia"]["model_catalog"], newer);
    server.await.unwrap();

    let (url, server) = self::server(json!({"data":[{"id":"wrong-connection"}]}), 200).await;
    store
        .update_provider("nvidia", false, |cfg| {
            cfg["api_url"] = json!(url);
            Ok(())
        })
        .unwrap();
    let pending = host
        .begin_model_refresh(&json!({"source":"nvidia"}))
        .unwrap();
    store
        .update_provider("nvidia", false, |cfg| {
            cfg["api_key"] = json!("replacement-key");
            Ok(())
        })
        .unwrap();
    assert!(pending.fetch().await.is_err());
    assert_eq!(store.effective().unwrap()["nvidia"]["model_catalog"], newer);
    server.await.unwrap();
}
