use super::*;
use crate::media_generation::{
    self as media, MediaDelivery, MediaIdentity, MediaKind, MediaStatus,
};

pub(super) fn definitions(config: &Value) -> Vec<Value> {
    let configured = media::migrate_legacy_media(config);
    let mut definitions = Vec::new();
    for (name, enabled) in [
        ("text_to_image", configured.text_to_image.enabled),
        ("text_to_video", configured.text_to_video.enabled),
    ] {
        if !enabled {
            continue;
        }
        let mut properties = json!({"prompt":{"type":"string"},"model":{"type":"string"},
            "size":{"type":"string"},"output_path":{"type":"string","default":"generated-media"},
            "timeout_seconds":{"type":"integer","minimum":1,"maximum":3600}});
        if name == "text_to_image" {
            properties["n"] = json!({"type":"integer","minimum":1,"maximum":10,"default":1});
            properties["quality"] = json!({"type":"string"});
            properties["response_format"] = json!({"type":"string","enum":["url","b64_json"]});
        } else {
            properties["seconds"] = json!({"type":"integer","minimum":1});
            properties["max_poll_seconds"] = json!({"type":"integer","minimum":1,"maximum":3600});
            properties["poll_interval_seconds"] =
                json!({"type":"integer","minimum":1,"maximum":60});
        }
        definitions.push(json!({"type":"function","function":{"name":name,
            "description":"Generate media using the explicitly configured connection and model. Requires the normal workspace tool approval. Outputs and a durable call receipt stay bound to this execution root; a cancelled or interrupted remote job may continue and is never recreated automatically.",
            "parameters":{"type":"object","properties":properties,"required":["prompt"],"additionalProperties":false}}}));
    }
    definitions
}

fn delivery(delivery: MediaDelivery) -> &'static str {
    match delivery {
        MediaDelivery::NotSent => "not_started",
        MediaDelivery::Unknown => "unknown",
        MediaDelivery::Accepted => "accepted",
        MediaDelivery::Rejected => "rejected",
    }
}

fn public_outcome(outcome: &media::MediaOutcome) -> Value {
    let mut projected = json!(outcome);
    let fields = projected
        .as_object_mut()
        .expect("MediaOutcome serializes as an object");
    fields.remove("create_response");
    fields.remove("raw_response");
    models::public_view(&projected)
}

impl Kernel {
    /// Read an original generated file in this restored workspace. The caller
    /// must consume these bytes directly, without reopening the displayed path.
    pub(crate) fn read_generated_media(
        &mut self,
        session: &str,
        run: &str,
        call: &str,
        relative_path: &str,
    ) -> Result<(media::MediaArtifact, Vec<u8>)> {
        let (identity, function, saved) = self.saved_media_call(session, run, call)?;
        let outcome = media::read_call(&identity)?.ok_or("Original media call is missing.")?;
        let artifact = media::completed_artifact(&outcome, &function, relative_path)?;
        if saved != serde_json::to_value(completed_result(&outcome))? {
            return Err("Saved public result differs from the original media call.".into());
        }
        let bytes = media::read_artifact(&identity, artifact)?;
        Ok((artifact.clone(), bytes))
    }
}

fn completed_result(outcome: &media::MediaOutcome) -> ToolResult {
    let kind = match outcome.kind {
        MediaKind::Image => "image",
        MediaKind::Video => "video",
    };
    ToolResult::ok(
        format!("Generated {} {kind} artifact(s).", outcome.artifacts.len()),
        json!({"delivery":delivery(outcome.delivery),"media":public_outcome(outcome)}),
    )
}

impl KernelHost {
    pub(super) async fn media_tool(
        &self,
        run: &Run,
        control: &RunControl,
        call: &ToolCall,
        args: &Value,
    ) -> Result<ToolResult> {
        let identity = MediaIdentity {
            project_root: run.root.clone(),
            execution_root: run.execution_root.clone(),
            data_root: run.data.clone(),
            session_id: run.session.clone(),
            run_id: run.id.clone(),
            call_id: call.id.clone(),
            assistant_id: run.assistant.then(|| "aio".into()),
        };
        let configured = media::migrate_legacy_media(&run.config);
        let client = self
            .media
            .get_or_try_init(|| async { media::MediaClient::new() })
            .await?;
        let outcome = match call.name.as_str() {
            "text_to_image" => {
                client
                    .generate_image(
                        &identity,
                        &configured.text_to_image,
                        &serde_json::from_value::<media::ImageRequest>(args.clone())?,
                        control.cancel.clone(),
                    )
                    .await
            }
            "text_to_video" => {
                client
                    .generate_video(
                        &identity,
                        &configured.text_to_video,
                        &serde_json::from_value::<media::VideoRequest>(args.clone())?,
                        control.cancel.clone(),
                    )
                    .await
            }
            _ => return Err("Unknown media tool.".into()),
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                let saved = media::read_call(&identity);
                let mut result = ToolResult::fail(error);
                result.status = if control.cancel.is_cancelled() {
                    "cancelled"
                } else {
                    "error"
                }
                .into();
                result.data = match saved {
                    Ok(Some(saved)) => {
                        json!({"delivery":delivery(saved.delivery),"media":public_outcome(&saved)})
                    }
                    Ok(None) => json!({"delivery":"not_started"}),
                    Err(error) => json!({"delivery":"unknown","receipt_error":error.to_string()}),
                };
                return Ok(result);
            }
        };
        if outcome.status == MediaStatus::Completed {
            return Ok(completed_result(&outcome));
        }
        let mut result = ToolResult::fail(
            outcome
                .issue
                .as_ref()
                .map(|issue| issue.code.as_str())
                .unwrap_or("Media generation did not complete."),
        );
        result.status = match outcome.status {
            MediaStatus::Cancelled => "cancelled",
            MediaStatus::TimedOut => "timeout",
            MediaStatus::Interrupted => "interrupted",
            _ => "error",
        }
        .into();
        result.data =
            json!({"delivery":delivery(outcome.delivery),"media":public_outcome(&outcome)});
        Ok(result)
    }
}

#[cfg(test)]
mod projection_tests {
    use super::*;

    #[test]
    fn image_tool_advertises_the_existing_one_to_ten_output_contract() {
        let config = json!({"text_to_image":{"enabled":true,"base_url":"https://fixture.invalid/v1","api_key":"synthetic","default_model":"image"}});
        let image = definitions(&config)
            .into_iter()
            .find(|tool| tool["function"]["name"] == "text_to_image")
            .unwrap();
        assert_eq!(
            image["function"]["parameters"]["properties"]["n"]["minimum"],
            1
        );
        assert_eq!(
            image["function"]["parameters"]["properties"]["n"]["maximum"],
            10
        );
    }

    #[test]
    fn media_tool_preserves_artifact_identity_without_projecting_transport_bodies() {
        let outcome = media::MediaOutcome {
            identity: MediaIdentity {
                project_root: "project".into(),
                execution_root: "execution".into(),
                data_root: "data".into(),
                session_id: "session".into(),
                run_id: "run".into(),
                call_id: "call".into(),
                assistant_id: None,
            },
            kind: MediaKind::Image,
            status: MediaStatus::Completed,
            delivery: MediaDelivery::Accepted,
            remote_id: Some("remote-id".into()),
            remote_status: Some("completed".into()),
            poll_attempts: 1,
            artifacts: vec![media::MediaArtifact {
                path: "execution/generated/artifact.png".into(),
                relative_path: "generated/artifact.png".into(),
                mime_type: "image/png".into(),
                sha256: "a".repeat(64),
                byte_length: 846774,
            }],
            issue: None,
            create_response: Some(json!({"data":[{"b64_json":"secret_transport".repeat(100000)}]})),
            raw_response: Some(
                json!({"data":[{"url":"https://fixture.invalid/private?token=secret_transport"}]}),
            ),
        };
        let projected = public_outcome(&outcome);
        assert!(projected.get("create_response").is_none());
        assert!(projected.get("raw_response").is_none());
        assert_eq!(projected["identity"], json!(outcome.identity));
        assert_eq!(projected["artifacts"], json!(outcome.artifacts));
        assert_eq!(projected["status"], "completed");
        assert_eq!(projected["delivery"], "accepted");
        let wire = serde_json::to_string(&projected).unwrap();
        assert!(wire.len() < 16384);
        assert!(!wire.contains("secret_transport"));
        assert!(outcome.create_response.is_some());
        assert!(outcome.raw_response.is_some());
    }
}
