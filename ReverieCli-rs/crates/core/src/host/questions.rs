use super::*;

#[derive(Debug)]
pub(super) struct CancelledQuestion;
impl std::fmt::Display for CancelledQuestion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("User cancelled the question.")
    }
}
impl std::error::Error for CancelledQuestion {}

pub(super) struct InterruptedQuestion {
    index: usize,
    event_id: String,
    previous: Value,
    call: ToolCall,
    arguments: Value,
}

struct QuestionGuard<'a, F: Fn(Value)> {
    id: &'a str,
    run: &'a Run,
    control: &'a RunControl,
    emit: &'a F,
}

impl<F: Fn(Value)> Drop for QuestionGuard<'_, F> {
    fn drop(&mut self) {
        let removed = self
            .control
            .questions
            .lock()
            .ok()
            .and_then(|mut questions| questions.remove(self.id))
            .is_some();
        if removed && !self.control.cancel.is_cancelled() {
            if let Ok(mut store) = self.run.store.lock() {
                let _ = store.set_running_state(&self.run.session, &self.run.id, "running");
            }
            (self.emit)(json!({"type":"run.control","state":"running"}));
        }
    }
}

pub(super) fn interrupted(messages: &[Value]) -> Result<Option<InterruptedQuestion>> {
    let start = messages
        .iter()
        .rposition(|message| message["role"] == "user")
        .map_or(0, |index| index + 1);
    for (index, message) in messages.iter().enumerate().skip(start).rev() {
        if message["role"] != "tool" || message["name"] != "userInput" {
            continue;
        }
        let result: Value = serde_json::from_str(
            message["content"]
                .as_str()
                .ok_or("Saved question result has no content.")?,
        )?;
        let Some(saved) = result["data"].get("interrupted_question") else {
            continue;
        };
        let event_id = saved["event_id"]
            .as_str()
            .ok_or("Saved question has no event identity.")?
            .to_owned();
        let arguments = saved["arguments"]
            .as_object()
            .ok_or("Saved question has no arguments.")?;
        let arguments = Value::Object(arguments.clone());
        return Ok(Some(InterruptedQuestion {
            index,
            event_id,
            previous: message.clone(),
            call: ToolCall {
                id: message["tool_call_id"]
                    .as_str()
                    .ok_or("Saved question has no tool identity.")?
                    .to_owned(),
                name: "userInput".into(),
                arguments: serde_json::to_string(&arguments)?,
            },
            arguments,
        }));
    }
    Ok(None)
}

impl KernelHost {
    pub(super) async fn user_question(
        &self,
        run: &Run,
        control: &RunControl,
        args: &Value,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        if args.get("option_ids").is_some() || args.get("optionIds").is_some() {
            return Err(
                "Question option identities are supplied only by trusted core workflows.".into(),
            );
        }
        self.user_question_with_options(run, control, args, None, emit)
            .await
    }

    pub(super) async fn user_question_with_options(
        &self,
        run: &Run,
        control: &RunControl,
        args: &Value,
        option_ids: Option<&[String]>,
        emit: &impl Fn(Value),
    ) -> Result<ToolResult> {
        let question = args["question"]
            .as_str()
            .filter(|question| !question.trim().is_empty())
            .ok_or("A question is required.")?;
        let options = args["options"].as_array().cloned().unwrap_or_default();
        if options.len() > 3
            || options
                .iter()
                .any(|option| option.as_str().is_none_or(|text| text.trim().is_empty()))
        {
            return Err("Use at most three options plus a custom answer.".into());
        }
        if let Some(ids) = option_ids
            && (ids.len() != options.len()
                || ids.iter().any(String::is_empty)
                || ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len())
        {
            return Err("Trusted question options require unique, matching identities.".into());
        }
        let id = Uuid::new_v4().simple().to_string();
        let (sender, receiver) = oneshot::channel();
        let _question = QuestionGuard {
            id: &id,
            run,
            control,
            emit,
        };
        {
            let _commit = lock(&control.commit_gate)?;
            if control.cancel.is_cancelled() {
                return Err("Run cancelled before user question registration.".into());
            }
            let choices = option_ids.map(|ids| {
                ids.iter()
                    .cloned()
                    .zip(
                        options
                            .iter()
                            .map(|option| option.as_str().unwrap().to_owned()),
                    )
                    .collect()
            });
            lock(&control.questions)?.insert(
                id.clone(),
                Waiter {
                    sender,
                    options: choices,
                    once_only: false,
                },
            );
            lock(&run.store)?.set_running_state(&run.session, &run.id, "waiting_user")?;
        }
        emit({
            let mut event = serde_json::to_value(reverie_protocol::UserQuestion {
                question_id: id.clone(),
                question: question.into(),
                reason: args["reason"].as_str().unwrap_or_default().into(),
                options: options
                    .into_iter()
                    .map(|option| option.as_str().unwrap().to_owned())
                    .collect(),
                option_ids: option_ids.map(<[String]>::to_vec),
                custom_answer: true,
                multiple: args["multiple"].as_bool().unwrap_or(false),
            })?;
            event["type"] = json!("user.question");
            event
        });
        let answer = tokio::select! {
            biased;
            answer=receiver=>answer.map_err(|_|"User question is no longer active."),
            _=control.cancel.cancelled()=>Err("Run cancelled while waiting for user input.")
        };
        lock(&control.questions)?.remove(&id);
        if answer.is_err() && control.shutdown_question.load(Ordering::SeqCst) {
            let mut result =
                ToolResult::not_started("Application exited while waiting for user input.");
            result.data["interrupted_question"] = json!({"arguments":args});
            return Ok(result);
        }
        let mut answer = answer?;
        answer["question_id"] = json!(id);
        lock(&run.store)?.set_running_state(&run.session, &run.id, "running")?;
        emit(json!({"type":"run.control","state":"running"}));
        if answer["cancelled"] == true {
            return Err(CancelledQuestion.into());
        }
        let response = answer["answer"]
            .as_str()
            .filter(|answer| !answer.trim().is_empty())
            .ok_or("Explicit user answer is required.")?
            .to_owned();
        Ok(ToolResult::ok(response, answer))
    }

    pub(super) async fn resume_question(
        &self,
        run: &mut Run,
        control: &RunControl,
        emit: &impl Fn(Value),
    ) -> Result<()> {
        let Some(saved) = run.resume_question.take() else {
            return Ok(());
        };
        if control.cancel.is_cancelled() {
            return Err("Run cancelled before the saved question was presented.".into());
        }
        let mut result = self
            .tool(run, control, &saved.call, &saved.arguments, emit)
            .await;
        if let Ok(result) = &mut result
            && result.data["interrupted_question"].is_object()
        {
            result.data["interrupted_question"]["event_id"] = json!(saved.event_id);
        }
        let (message, activity) = Self::tool_message(run, control, &saved.call, result)?;
        lock(&run.store)?.resolve_pending_tool(
            &run.session,
            &saved.event_id,
            &saved.previous,
            &message,
        )?;
        run.messages[saved.index] = message;
        run.tool_activity(activity, emit);
        if control.cancel.is_cancelled() {
            return Err("Run ended while waiting for the saved question.".into());
        }
        Ok(())
    }
}
