use super::{KernelHost, Result, Run, RunControl};
use crate::modes;
use reverie_platform::ToolResult;
use serde_json::{Value, json};

impl KernelHost {
    pub(super) async fn atlas_contract(
        &self,
        run: &Run,
        control: &RunControl,
        args: &Value,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        let root = run.execution_root.clone();
        let arguments = args.clone();
        let cancel = control.cancel.clone();
        let request = tokio::task::spawn_blocking(move || {
            if cancel.is_cancelled() {
                return Err("Atlas confirmation was cancelled before review.".into());
            }
            modes::atlas_confirmation_request(&root, &arguments)
        })
        .await??;
        let decision = self.user_question_with_options(run, control, &json!({
            "question":request.question.clone(),
            "reason":serde_json::to_string(&json!({"contract_digest":request.contract_digest,
                "expected_revision":request.expected_revision}))?,
            "options":["Confirm contract","Revise contract","Cancel"]
        }),Some(&request.option_ids),emit).await?;
        if !decision.success {
            return Ok(decision);
        }
        let approval = request.approve(
            decision.data["question_id"]
                .as_str()
                .ok_or("Atlas answer has no question identity.")?
                .into(),
            run.id.clone(),
            run.session.clone(),
            decision.data["selectedOptionId"]
                .as_str()
                .ok_or("Atlas contract requires an explicit option selection.")?
                .into(),
        )?;
        let root = run.execution_root.clone();
        let arguments = args.clone();
        let run_id = run.id.clone();
        let session = run.session.clone();
        let cancel = control.cancel.clone();
        let result = tokio::task::spawn_blocking(move || {
            modes::execute_atlas_confirmed(&root, &arguments, &approval, &run_id, &session, &|| {
                cancel.is_cancelled()
            })
        })
        .await??;
        Ok(ToolResult::ok(
            result["output"].as_str().unwrap_or_default(),
            result["data"].clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kernel, config};

    #[tokio::test]
    async fn atlas_only_commits_the_exact_explicit_user_choice_and_document_baseline() {
        for outcome in ["selected", "free-text", "changed", "stop"] {
            let project = tempfile::tempdir().unwrap();
            let app = tempfile::tempdir().unwrap();
            std::fs::write(
                project.path().join("contract.md"),
                "# Exact scope\nOriginal contract bytes\n",
            )
            .unwrap();
            let kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
            config::atomic_json(&kernel.config.path,&json!({"mode":"reverie-atlas","auto_index":false,
                "models":[{"model":"fixture","profile_id":"fixture","provider":"openai-chat","base_url":"http://127.0.0.1:1/v1"}],
                "active_model_source":"standard","active_model_index":0,
                "security":{"permission_mode":"full_access","permission_level":"full_control"}})).unwrap();
            let host = KernelHost::new(kernel);
            let pending = host
                .begin_prompt(&json!({"prompt":"Review this exact contract","noIndex":true}))
                .unwrap();
            let args = json!({"action":"register_contract","objective":"Implement the reviewed scope",
                "contract_summary":"Keep exact evidence","master_document_path":"contract.md","contract_confirmed":true});
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let emit = |event| sender.send(event).unwrap();
            let execution = host.atlas_contract(&pending.run, &pending.control, &args, &emit);
            let answer = async {
                let event = receiver.recv().await.unwrap();
                assert_eq!(
                    event["option_ids"],
                    json!(["confirm_contract", "revise_contract", "cancel"])
                );
                if outcome == "stop" {
                    pending.control.request_cancel().unwrap();
                    return;
                }
                if outcome == "changed" {
                    std::fs::write(
                        project.path().join("contract.md"),
                        "# Changed while waiting\n",
                    )
                    .unwrap();
                }
                let mut payload = json!({"questionId":event["question_id"],"runId":pending.run.id,"sessionId":pending.run.session});
                if outcome == "free-text" {
                    payload["answer"] = json!("Confirm contract");
                } else {
                    payload["selectedOptionId"] = json!("confirm_contract");
                }
                host.resolve(&payload, true).unwrap();
            };
            let (result, ()) = tokio::join!(execution, answer);
            let state = project.path().join("artifacts/atlas/atlas_state.json");
            if outcome == "selected" {
                assert!(result.unwrap().success);
                let state: Value = serde_json::from_slice(&std::fs::read(state).unwrap()).unwrap();
                assert_eq!(state["contract_confirmed"], true);
                assert_eq!(state["contract_confirmation"]["run_id"], pending.run.id);
                assert_eq!(
                    state["contract_confirmation"]["session_id"],
                    pending.run.session
                );
                assert_eq!(
                    state["contract_confirmation"]["selected_option_id"],
                    "confirm_contract"
                );
            } else {
                assert!(result.is_err(), "{outcome}");
                assert!(!state.exists(), "{outcome} changed Atlas state");
            }
        }
    }
}
