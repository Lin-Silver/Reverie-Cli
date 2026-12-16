use super::tests::server;
use super::*;

#[tokio::test]
async fn opencode_api_inventory_keeps_unknown_models_and_authoritative_empty() {
    let (url, request) = server(json!({"data":[
        {"id":"brand-new","name":"New Responses","type":"chat",
         "recommended_api":"responses","api":{"responses":{"base_url":"http://localhost:9911/native"}},
         "limit":{"context":123456,"output":4567},
         "capabilities":{"tools":{"supported":true},"reasoning":{"supported":false}},
         "modalities":{"input":["text","image/png"],"output":["text"]}},
        {"id":"future-protocol","recommended_api":"unknown","api":{"unknown":{}}},
        {"id":"embedding-new","type":"embedding","recommended_api":"embeddings"}
    ]}),200).await;
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let kernel = Kernel::with_app_root(project, dir.path().join("app")).unwrap();
    let config = ConfigStore::at(kernel.config.path.clone());
    crate::config::atomic_json(
        &config.path,
        &json!({"active_model_source":"opencode",
      "opencode":{"api_url":url,"api_key":"synthetic-open-code","selected_model_id":"brand-new"}}),
    )
    .unwrap();
    let host = KernelHost::new(kernel);
    let reply = host
        .begin_model_refresh(&json!({"source":"opencode"}))
        .expect("Rust must refresh the existing OpenCode source")
        .fetch()
        .await
        .unwrap();
    let state = &reply["models"]["sources"];
    let source = state
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "opencode")
        .unwrap();
    assert_eq!(source["models"].as_array().unwrap().len(), 3);
    let model = source["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "brand-new")
        .unwrap();
    assert_eq!(model["transport"], "openai-responses");
    assert_eq!(model["context_length"], 123456);
    assert_eq!(model["max_output_tokens"], 4567);
    assert_eq!(model["vision"], true);
    assert_eq!(model["selectable"], true);
    assert!(
        source["models"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["id"] != "brand-new")
            .all(|m| m["selectable"] == false)
    );
    let wire = request.await.unwrap().to_lowercase();
    assert!(wire.starts_with("get /v1/models "));
    assert!(wire.contains("user-agent: opencode/"));
    assert!(wire.contains("authorization: bearer synthetic-open-code"));
    let (empty_url, empty_request) = server(json!({"data":[]}), 200).await;
    config
        .update_provider("opencode", false, |cfg| {
            cfg["api_url"] = json!(empty_url);
            Ok(())
        })
        .unwrap();
    let reply = host
        .begin_model_refresh(&json!({"source":"opencode"}))
        .unwrap()
        .fetch()
        .await
        .unwrap();
    let source = reply["models"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "opencode")
        .unwrap();
    assert_eq!(source["models"], json!([]));
    assert_eq!(source["catalog_live"], true);
    assert_eq!(source["selected_model_id"], "brand-new");
    empty_request.await.unwrap();
}
