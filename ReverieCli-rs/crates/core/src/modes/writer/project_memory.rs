use super::super::{WriterMemoryRoots, WriterProjectMemory};
use crate::{
    Result,
    memory::{AssemblyInput, MemoryOs},
};

pub(in crate::modes) fn assemble(
    roots: WriterMemoryRoots<'_>,
    session_id: &str,
    query: &str,
    max_tokens: usize,
    count_tokens: &impl Fn(&str) -> usize,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<WriterProjectMemory>> {
    let Some(memory) = MemoryOs::open_existing_with_cancel(
        roots.project_data_dir,
        roots.original_project_root,
        cancelled,
    )?
    else {
        return Ok(None);
    };
    let memory = memory.with_event_projector(roots.event_projector.clone());
    let context = memory.assemble_at(
        AssemblyInput {
            query,
            session_id,
            code_evidence: &[],
            recent_messages: &[],
            max_tokens,
        },
        roots.execution_root,
        count_tokens,
        cancelled,
    )?;
    if context.records.is_empty() && context.diagnostics.is_empty() {
        return Ok(None);
    }
    Ok(Some(WriterProjectMemory {
        workspace_id: memory.store.workspace_id,
        project_root: memory.store.project_root,
        context,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use tempfile::tempdir;

    fn identity_projector() -> crate::memory::EventProjector {
        std::sync::Arc::new(|event| Ok(Some(event.clone())))
    }

    #[test]
    fn writer_project_context_uses_the_host_projected_view_and_preserves_raw_sources() {
        use crate::memory::{EventProjector, MemoryEvent, MemoryItem};
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let data = temp.path().join("project-data");
        fs::create_dir_all(&project).unwrap();
        let memory = MemoryOs::open(&data, &project).unwrap();
        let mut event = MemoryEvent::new(
            "tool_result",
            json!({"tool_name":"mcp_fixture","success":false,"error":"PRIVATE_SOURCE_ONLY"}),
            "tool",
            "writer-session",
            &memory.store.workspace_id,
        );
        event.id = "native_writer_projection_fixture".into();
        memory.store.append_event(event.clone(), &|| false).unwrap();
        let mut item = MemoryItem::new(
            "Tool failure: mcp_fixture failed with PRIVATE_SOURCE_ONLY",
            "failure_experience",
            "tool",
            "inferred_from_event",
        )
        .unwrap();
        item.scope = "workflow".into();
        item.source_event_ids.push(event.id.clone());
        let original = memory.store.remember(item, &|| false).unwrap().memory;
        let projector: EventProjector = std::sync::Arc::new(|event| {
            let mut projected = event.clone();
            projected.payload["error"] = json!("VISIBLE_WRITER_EVIDENCE");
            Ok(Some(projected))
        });
        let visible = crate::modes::writer_project_memory(
            WriterMemoryRoots {
                project_data_dir: &data,
                original_project_root: &project,
                execution_root: &project,
                event_projector: &projector,
            },
            "writer-session",
            "failure",
            6000,
            &|text| text.chars().count() / 4,
            &|| false,
        )
        .unwrap()
        .expect("Writer must use the explicitly supplied verified view");
        assert!(visible.context.content.contains("VISIBLE_WRITER_EVIDENCE"));
        assert!(!visible.context.content.contains("PRIVATE_SOURCE_ONLY"));
        assert_eq!(
            memory
                .store
                .get(&original.id, false)
                .unwrap()
                .unwrap()
                .content,
            original.content
        );
        assert_eq!(
            memory
                .store
                .get_event(&event.id, &|| false)
                .unwrap()
                .unwrap(),
            event
        );
        let excluded: EventProjector = std::sync::Arc::new(|_| Ok(None));
        let absent = crate::modes::writer_project_memory(
            WriterMemoryRoots {
                project_data_dir: &data,
                original_project_root: &project,
                execution_root: &project,
                event_projector: &excluded,
            },
            "writer-session",
            "failure",
            6000,
            &|text| text.chars().count() / 4,
            &|| false,
        )
        .unwrap();
        assert!(
            absent.is_none_or(|result| !result.context.content.contains("VISIBLE_WRITER_EVIDENCE"))
        );
    }

    #[test]
    fn writer_project_context_reads_only_the_bound_store_and_trusted_execution_root() {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let execution = temp.path().join("task-worktree");
        let data = temp.path().join("project-data");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&execution).unwrap();
        let memory = MemoryOs::open(&data, &project).unwrap();
        memory
            .manage(
                &json!({
                    "action":"remember",
                    "content":"林岚已确认泵站位于河岸东侧。",
                    "memory_type":"fact",
                    "scope":"project",
                    "source":"user",
                    "provenance":"explicit_statement"
                }),
                "writer-session",
                &|| false,
            )
            .unwrap();

        let result = crate::modes::writer_project_memory(
            WriterMemoryRoots {
                project_data_dir: &data,
                original_project_root: &project,
                execution_root: &execution,
                event_projector: &identity_projector(),
            },
            "writer-session",
            "泵站 河岸",
            6000,
            &|text| text.chars().count() / 4,
            &|| false,
        )
        .unwrap()
        .expect("bound project memory should be assembled");

        assert_eq!(result.workspace_id, memory.store.workspace_id);
        assert_eq!(result.project_root, memory.store.project_root);
        assert_eq!(
            result.context.execution_root,
            execution.canonicalize().unwrap()
        );
        assert!(result.context.content.contains("泵站位于河岸东侧"));
        assert!(result.context.records.iter().any(|record| {
            record.content.contains("泵站位于河岸东侧")
                && record.metadata["workspace_id"] == result.workspace_id
                && record.provenance == "explicit_statement"
        }));
    }

    #[test]
    fn missing_writer_project_store_does_not_create_project_memory_files() {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let execution = temp.path().join("execution");
        let data = temp.path().join("project-data");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&execution).unwrap();
        assert!(
            crate::modes::writer_project_memory(
                WriterMemoryRoots {
                    project_data_dir: &data,
                    original_project_root: &project,
                    execution_root: &execution,
                    event_projector: &identity_projector(),
                },
                "writer-session",
                "chapter outline",
                6000,
                &|text| text.chars().count() / 4,
                &|| false,
            )
            .unwrap()
            .is_none()
        );
        assert!(!data.exists());
        assert!(
            crate::modes::writer_project_memory(
                WriterMemoryRoots {
                    project_data_dir: &data,
                    original_project_root: &project,
                    execution_root: &execution,
                    event_projector: &identity_projector(),
                },
                "writer-session",
                "chapter outline",
                6000,
                &|text| text.chars().count() / 4,
                &|| true,
            )
            .is_err()
        );
        assert!(!data.exists());
    }

    #[test]
    fn writer_project_context_rejects_wrong_owner_and_observes_cancellation() {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let other = temp.path().join("other-project");
        let execution = temp.path().join("execution");
        let data = temp.path().join("project-data");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::create_dir_all(&execution).unwrap();
        let memory = MemoryOs::open(&data, &project).unwrap();
        memory
            .manage(
                &json!({"action":"remember","content":"Project-owned fact","scope":"project"}),
                "writer-session",
                &|| false,
            )
            .unwrap();
        assert!(
            crate::modes::writer_project_memory(
                WriterMemoryRoots {
                    project_data_dir: &data,
                    original_project_root: &other,
                    execution_root: &execution,
                    event_projector: &identity_projector(),
                },
                "writer-session",
                "Project-owned fact",
                6000,
                &|text| text.chars().count() / 4,
                &|| false,
            )
            .is_err()
        );
        assert!(
            crate::modes::writer_project_memory(
                WriterMemoryRoots {
                    project_data_dir: &data,
                    original_project_root: &project,
                    execution_root: &execution,
                    event_projector: &identity_projector(),
                },
                "writer-session",
                "Project-owned fact",
                6000,
                &|text| text.chars().count() / 4,
                &|| true,
            )
            .is_err()
        );
        assert!(memory.store.database_path.is_file());
    }
}
