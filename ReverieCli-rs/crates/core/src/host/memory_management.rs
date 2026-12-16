use super::{KernelHost, lock};
use crate::{
    Result,
    context_jobs::ContextControl,
    memory::{MemoryManagementSnapshot, MemoryStore},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use uuid::Uuid;

mod mutations;

#[cfg(test)]
#[path = "memory_management/write_tests.rs"]
mod write_tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadPayload {
    project_root: Option<String>,
    operation_id: Option<String>,
}

struct Registration {
    id: String,
    control: Arc<ContextControl>,
    jobs: Arc<Mutex<HashMap<String, Arc<ContextControl>>>>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock()
            && jobs
                .get(&self.id)
                .is_some_and(|control| Arc::ptr_eq(control, &self.control))
        {
            jobs.remove(&self.id);
        }
    }
}

impl KernelHost {
    pub(super) async fn memory_management_read(&self, payload: &Value) -> Result<Value> {
        let payload: ReadPayload = serde_json::from_value(payload.clone())?;
        if self.context_cancel.is_cancelled() {
            return Err("Kernel is shutting down.".into());
        }
        let id = payload
            .operation_id
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        if id.is_empty() || id.len() > 200 {
            return Err("Invalid memory management operation identity.".into());
        }
        let (root, data) = {
            let mut kernel = lock(&self.kernel)?;
            kernel.configure_assistant(&json!({}))?;
            if let Some(root) = payload.project_root {
                kernel.configure_project(&root)?;
            }
            (kernel.project_root.clone(), kernel.project_data_dir.clone())
        };
        let control = Arc::new(ContextControl::new(
            "getMemoryManagement",
            root.clone(),
            self.context_cancel.child_token(),
        ));
        {
            let mut jobs = lock(&self.context_jobs)?;
            if jobs.contains_key(&id) {
                return Err("An operation already uses this identity.".into());
            }
            jobs.insert(id.clone(), control.clone());
        }
        let registration = Registration {
            id,
            control,
            jobs: self.context_jobs.clone(),
        };
        tokio::task::spawn_blocking(move || {
            let cancelled = || registration.control.cancel.is_cancelled();
            let store = MemoryStore::open_existing_with_cancel(&data, &root, &cancelled)?;
            let available = store.is_some();
            let snapshot = match store {
                Some(store) => store.management_snapshot(&cancelled)?,
                None => MemoryManagementSnapshot {
                    native_revision: 0,
                    native_items: Vec::new(),
                    linked_events: Default::default(),
                    retained_event_links: Vec::new(),
                    legacy: MemoryStore::legacy_management_preview(&data, &root, &cancelled)?,
                    native_model_projection_applied: false,
                    native_payloads_returned_as_stored: true,
                },
            };
            if cancelled() {
                return Err("Memory management read cancelled.".into());
            }
            Ok(json!({"memory":{"project_root":root,"native_available":available,"snapshot":snapshot},"operation_id":registration.id}))
        }).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Kernel,
        memory::{MemoryEvent, MemoryItem},
    };
    use reverie_protocol::Request;

    fn fixture() -> (tempfile::TempDir, tempfile::TempDir, Arc<KernelHost>) {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        crate::config::atomic_json(&kernel.config.path, &json!({"mode":"reverie","auto_index":false,"security":{"permission_level":"read_only"}})).unwrap();
        (project, app, Arc::new(KernelHost::new(kernel)))
    }

    async fn read(host: &KernelHost, payload: Value) -> reverie_protocol::Reply {
        host.dispatch(
            Request {
                id: json!("read"),
                action: "getMemoryManagement".into(),
                payload,
            },
            Arc::new(|_| {}),
        )
        .await
    }

    #[tokio::test]
    async fn absent_raw_read_rejects_model_authority_and_never_initializes_memory() {
        let (_project, _app, host) = fixture();
        let data = lock(&host.kernel).unwrap().project_data_dir.clone();
        let reply = read(&host, json!({})).await;
        assert_eq!(reply.kind, "memory.management", "{reply:?}");
        let snapshot = &reply.fields["memory"]["snapshot"];
        assert_eq!(reply.fields["memory"]["native_available"], false);
        assert_eq!(snapshot["native_revision"], 0);
        assert_eq!(snapshot["native_items"], json!([]));
        assert_eq!(snapshot["native_model_projection_applied"], false);
        assert!(!data.join("memory").exists());
        for payload in [
            json!({"force":true}),
            json!({"actor":"model"}),
            json!({"assistantId":"aio"}),
            json!({"path":"foreign"}),
        ] {
            assert_eq!(read(&host, payload).await.kind, "error");
        }
        assert!(!data.join("memory").exists());
        assert!(lock(&host.context_jobs).unwrap().is_empty());
    }

    #[tokio::test]
    async fn native_raw_snapshot_keeps_stored_user_only_source_and_actual_revision() {
        let (project, _app, host) = fixture();
        let data = lock(&host.kernel).unwrap().project_data_dir.clone();
        let store = MemoryStore::open(&data, project.path()).unwrap();
        let event = MemoryEvent::new(
            "user_message",
            json!({"content":"  user-only evidence\r\n😀  ","audience":["user"]}),
            "user",
            "native-session",
            &store.workspace_id,
        );
        let event = store.append_event(event, &|| false).unwrap();
        let mut item = MemoryItem::new(
            "original inferred record",
            "fact",
            "user",
            "inferred_from_event",
        )
        .unwrap();
        item.source_event_ids.push(event.id.clone());
        let item = store.upsert(item, &|| false).unwrap();
        let expected = store.management_snapshot(&|| false).unwrap();
        let reply = read(&host, json!({})).await;
        assert_eq!(reply.kind, "memory.management", "{reply:?}");
        assert_eq!(reply.fields["memory"]["native_available"], true);
        assert_eq!(
            reply.fields["memory"]["snapshot"],
            serde_json::to_value(expected).unwrap()
        );
        assert_eq!(
            reply.fields["memory"]["snapshot"]["native_items"][0]["id"],
            item.id
        );
        assert_eq!(
            reply.fields["memory"]["snapshot"]["linked_events"][&event.id]["payload"]["content"],
            "  user-only evidence\r\n😀  "
        );
        assert!(lock(&host.context_jobs).unwrap().is_empty());
    }

    #[tokio::test]
    async fn legacy_only_preview_retains_records_and_source_bytes_without_native_lock_or_database()
    {
        let (project, _app, host) = fixture();
        let data = lock(&host.kernel).unwrap().project_data_dir.clone();
        std::fs::create_dir_all(data.join("memory")).unwrap();
        let mut item = MemoryItem::new(
            "  legacy original\r\n😀  ",
            "fact",
            "user",
            "explicit_statement",
        )
        .unwrap();
        let canonical = crate::config::canonical_project(project.path()).unwrap();
        item.metadata.insert(
            "workspace_id".into(),
            json!(crate::memory::identity(&canonical)),
        );
        let bytes = serde_json::to_vec(&json!({"items":[item.clone()]})).unwrap();
        let source = data.join("memory/memory_items.json");
        std::fs::write(&source, &bytes).unwrap();
        let reply = read(&host, json!({})).await;
        assert_eq!(reply.kind, "memory.management", "{reply:?}");
        assert_eq!(reply.fields["memory"]["native_available"], false);
        assert_eq!(
            reply.fields["memory"]["snapshot"]["legacy"]["records"],
            json!([item])
        );
        assert_eq!(std::fs::read(source).unwrap(), bytes);
        assert!(!data.join("memory/rust-3.0.sqlite3").exists());
        assert!(!data.join("memory/.rust-3.0.lock").exists());
        assert_eq!(std::fs::read_dir(data.join("memory")).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn pending_read_uses_existing_project_cancellation_and_releases_its_registry_entry() {
        let (project, _app, host) = fixture();
        let data = lock(&host.kernel).unwrap().project_data_dir.clone();
        MemoryStore::open(&data, project.path()).unwrap();
        let original = std::fs::read(data.join("memory/rust-3.0.sqlite3")).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(data.join("memory/.rust-3.0.lock"))
            .unwrap();
        held.lock().unwrap();
        let worker = host.clone();
        let task = tokio::spawn(async move {
            read(&worker, json!({"operationId":"memory-read-cancel"})).await
        });
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if lock(&host.context_jobs)
                    .unwrap()
                    .contains_key("memory-read-cancel")
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert!(!task.is_finished());
        let foreign = tempfile::tempdir().unwrap();
        assert!(
            host.stop_context_job(
                &json!({"operationId":"memory-read-cancel","projectRoot":foreign.path()})
            )
            .is_err()
        );
        host.stop_context_job(
            &json!({"operationId":"memory-read-cancel","projectRoot":project.path()}),
        )
        .unwrap();
        let result = task.await.unwrap();
        assert_eq!(result.kind, "error", "{result:?}");
        assert!(
            result.fields["error"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("cancel")
        );
        assert!(lock(&host.context_jobs).unwrap().is_empty());
        assert_eq!(
            std::fs::read(data.join("memory/rust-3.0.sqlite3")).unwrap(),
            original
        );
    }
}
