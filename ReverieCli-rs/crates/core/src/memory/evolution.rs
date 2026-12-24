use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LearningProposal {
    pub id: String,
    pub proposal_type: String,
    pub summary: String,
    pub target: String,
    pub evidence: Vec<Value>,
    pub status: String,
    pub evaluation: Value,
    pub created_at: String,
    pub updated_at: String,
    pub applied_memory_id: String,
    pub metadata: Value,
}

/// Constructed from the host's actual user question result, never deserialized from tool arguments.
#[derive(Clone, Debug, Serialize)]
pub struct UserConfirmationEvidence {
    pub question_id: String,
    pub run_id: String,
    pub session_id: String,
    pub selected_option_id: String,
    pub proposal_sha256: String,
}

impl UserConfirmationEvidence {
    pub fn for_proposal(
        question_id: &str,
        run_id: &str,
        session_id: &str,
        selected_option_id: &str,
        expected_proposal: &Value,
    ) -> Result<Self> {
        let proof = Self {
            question_id: question_id.into(),
            run_id: run_id.into(),
            session_id: session_id.into(),
            selected_option_id: selected_option_id.into(),
            proposal_sha256: hex(&sha2::Sha256::digest(serde_json::to_vec(
                expected_proposal,
            )?)),
        };
        proof.verify(session_id, expected_proposal)?;
        Ok(proof)
    }
    fn verify(&self, session: &str, proposal: &Value) -> Result<()> {
        if self.question_id.trim().is_empty()
            || self.run_id.trim().is_empty()
            || session.is_empty()
            || self.session_id != session
            || self.selected_option_id != "apply_proposal"
            || !proposal.is_object()
            || proposal["id"].as_str().is_none_or(str::is_empty)
            || self.proposal_sha256 != hex(&sha2::Sha256::digest(serde_json::to_vec(proposal)?))
        {
            return Err("Feedback confirmation must match the actual user selection, session and reviewed proposal identity.".into());
        }
        Ok(())
    }
}

impl MemoryOs {
    pub fn evolve_confirmed(
        &self,
        arguments: &Value,
        session: &str,
        expected_proposal: &Value,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        if arguments["action"] != "apply" {
            return Err("A proposal confirmation may only apply that exact proposal.".into());
        }
        self.evolve_checked(arguments, session, Some(expected_proposal), None, cancelled)
    }
    pub fn evolve_confirmed_with_approval(
        &self,
        arguments: &Value,
        session: &str,
        expected_proposal: &Value,
        approval: &UserConfirmationEvidence,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        if arguments["action"] != "apply" {
            return Err("A proposal confirmation may only apply that exact proposal.".into());
        }
        approval.verify(session, expected_proposal)?;
        self.evolve_checked(
            arguments,
            session,
            Some(expected_proposal),
            Some(approval),
            cancelled,
        )
    }
    pub fn feedback_import_dry_run(&self, cancelled: &impl Fn() -> bool) -> Result<Value> {
        check(cancelled)?;
        let mut diagnostic = self.legacy_feedback_status()?;
        let records = self.read_legacy_feedback(&diagnostic)?;
        let connection = self.store.connect_readonly()?;
        self.store.verify(&connection)?;
        let exists:bool=connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_proposals')",[],|row|row.get(0))?;
        let mut conflicts = Vec::new();
        for proposal in &records {
            check(cancelled)?;
            if exists
                && connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM memory_proposals WHERE id=?1)",
                    [&proposal.id],
                    |row| row.get::<_, bool>(0),
                )?
            {
                conflicts.push(proposal.id.clone());
            }
        }
        diagnostic["can_import"] =
            json!(diagnostic["ownership"] == "verified" && conflicts.is_empty());
        diagnostic["would_import"] = json!(records.len());
        diagnostic["destination_conflicts"] = json!(conflicts);
        Ok(diagnostic)
    }
    pub fn import_feedback_legacy(
        &self,
        expected_digest: &str,
        backup: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        use std::io::Write;
        check(cancelled)?;
        let plan = self.feedback_import_dry_run(cancelled)?;
        if plan["can_import"] != true || plan["source_sha256"] != expected_digest {
            return Err(
                "Legacy feedback import is blocked or changed; review a fresh owner/digest plan."
                    .into(),
            );
        }
        let records = self.read_legacy_feedback(&plan)?;
        let bytes = fs::read(self.store.data_dir.join("memory/learning_proposals.json"))?;
        let digest = hex(&sha2::Sha256::digest(&bytes));
        if digest != expected_digest {
            return Err("Legacy feedback changed before backup.".into());
        }
        let mut saved = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(backup)?;
        saved.write_all(&bytes)?;
        saved.sync_all()?;
        if fs::read(backup)? != bytes {
            return Err("Legacy feedback backup readback failed; attempt retained.".into());
        }
        self.store.write(cancelled,|transaction,_| {
            proposal_schema(transaction)?;
            for proposal in &records {
                check(cancelled)?;
                let exists:bool=transaction.query_row("SELECT EXISTS(SELECT 1 FROM memory_proposals WHERE id=?1)",[&proposal.id],|row|row.get(0))?;
                if exists {return Err("Legacy feedback destination changed after review; backup retained.".into());}
                save_proposal(transaction,proposal)?;
            }
            if self.legacy_feedback_status()?["source_sha256"]!=expected_digest {
                return Err("Legacy feedback source changed during import; transaction rolled back and backup retained.".into());
            }
            Ok((json!({"imported":records.len(),"source_sha256":expected_digest,"backup":backup,
                "original_preserved":true,"automatic_import":false}),false))
        })
    }
    /// force_confirmed is supplied by the host's actual user approval, never by model JSON.
    pub fn evolve(
        &self,
        arguments: &Value,
        session: &str,
        _force_confirmed: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        self.evolve_checked(arguments, session, None, None, cancelled)
    }

    fn evolve_checked(
        &self,
        arguments: &Value,
        session: &str,
        expected_proposal: Option<&Value>,
        approval: Option<&UserConfirmationEvidence>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        use super::facade::{boolean, number, required, string};
        check(cancelled)?;
        let action = string(arguments, "action", "")?;
        if action == "list" {
            let connection = self.store.connect_readonly()?;
            self.store.verify(&connection)?;
            let exists: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='memory_proposals')",[],|row|row.get(0))?;
            let mut proposals = Vec::new();
            if exists {
                let mut statement = connection
                    .prepare("SELECT payload FROM memory_proposals ORDER BY created_at,id")?;
                for payload in statement.query_map([], |row| row.get::<_, String>(0))? {
                    check(cancelled)?;
                    let proposal = decode_proposal(&payload?, &self.store.workspace_id)?;
                    proposals.push(proposal);
                }
            }
            let legacy = self.legacy_feedback_status()?;
            for proposal in self.read_legacy_feedback(&legacy)? {
                if !proposals
                    .iter()
                    .any(|native: &LearningProposal| native.id == proposal.id)
                {
                    proposals.push(proposal);
                }
            }
            return Ok(json!({"proposals":proposals,"legacy":legacy}));
        }
        if action == "observe" || action == "propose" {
            let summary = safety::redact(&required(arguments, "feedback")?)?;
            let target = string(arguments, "target", "workflow_memory")?;
            if ![
                "workflow_memory",
                "tool_manifest_guidance",
                "retrieval_ranking",
                "prompt_digest",
            ]
            .contains(&target.as_str())
            {
                return Err("Unsupported feedback target; no action was applied.".into());
            }
            let event = self.event(
                "explicit_feedback",
                json!({"feedback":summary,"target":target}),
                "user",
                session,
            )?;
            let proposal = LearningProposal {
                id: format!("learn_{}", uuid::Uuid::new_v4().simple()),
                proposal_type: target.clone(),
                summary,
                target,
                evidence: if action == "observe" {
                    vec![
                        json!({"event_id":event.id,"event_type":event.event_type,"timestamp":event.timestamp}),
                    ]
                } else {
                    vec![]
                },
                status: "pending_validation".into(),
                evaluation: json!({}),
                created_at: models::now(),
                updated_at: models::now(),
                applied_memory_id: String::new(),
                metadata: json!({"workspace_id":self.store.workspace_id,"session_id":session,"requires_validation":true,
                    "pipeline":"Observe -> Extract -> Propose -> Evaluate -> Apply","direct_execution":false}),
            };
            return self.store.write(cancelled, |transaction, _| {
                proposal_schema(transaction)?;
                if action == "observe" {
                    events::insert_event(transaction, &event)?;
                }
                save_proposal(transaction, &proposal)?;
                Ok((json!({"proposal":proposal}), false))
            });
        }
        let id = required(arguments, "proposal_id")?;
        if !["evaluate", "apply"].contains(&action.as_str()) {
            return Err("Unknown feedback action.".into());
        }
        self.store.write(cancelled,|transaction,next| {
            proposal_schema(transaction)?;
            let encoded: Option<String> = transaction.query_row("SELECT payload FROM memory_proposals WHERE id=?1",[&id],|row|row.get(0)).optional()?;
            let mut proposal = decode_proposal(&encoded.ok_or("LearningProposal not found; import legacy proposals explicitly before changing them.")?,&self.store.workspace_id)?;
            if proposal.id != id { return Err("LearningProposal payload does not match the requested id.".into()); }
            if let Some(expected)=expected_proposal
                && serde_json::to_value(&proposal)?!=*expected {
                return Err("LearningProposal changed after user review; confirm the current proposal again.".into());
            }
            if let Some(proof)=approval {
                proof.verify(session,&serde_json::to_value(&proposal)?)?;
            }
            if action == "evaluate" {
                if proposal.status == "applied" { return Err("Applied feedback cannot be reevaluated into an unapplied state.".into()); }
                let approved = boolean(arguments,"approved",false)?;
                let score = number(arguments,"score",if approved {1.0}else{0.0})?;
                if !(0.0..=1.0).contains(&score) { return Err("Feedback score must be from 0 to 1.".into()); }
                proposal.status = if approved || score >= 0.7 {"validated"} else {"rejected"}.into();
                proposal.evaluation = json!({"approved":approved,"score":score,"method":"user_confirmation_or_evaluation",
                    "notes":safety::redact(&string(arguments,"notes","")?)?,"evaluated_at":models::now()});
                proposal.updated_at = models::now();
                save_proposal(transaction,&proposal)?;
                return Ok((json!({"proposal":proposal}),false));
            }
            if proposal.status == "applied" {
                let memory = get_record(transaction,&proposal.applied_memory_id)?
                    .filter(|item|item.status=="active").ok_or("Applied memory was deleted or superseded; feedback cannot recreate it.")?;
                self.store.verify_item(&memory)?;
                if memory.id != proposal.applied_memory_id || memory.source != "evolution_feedback"
                    || memory.metadata.get("learning_proposal_id").and_then(Value::as_str) != Some(&proposal.id)
                    || !matches!(memory.provenance.as_str(), "validated_feedback" | "user_confirmed_feedback") {
                    return Err("Applied memory does not identify this learning proposal.".into());
                }
                return Ok((json!({"memory":memory,"already_applied":true}),false));
            }
            let force = boolean(arguments,"force",false)?;
            if proposal.status != "validated" && !(force && expected_proposal.is_some()) {
                return Err("LearningProposal requires validation; force requires explicit user confirmation.".into());
            }
            let kind = match proposal.target.as_str() {
                "workflow_memory"=>"success_workflow","tool_manifest_guidance"=>"tool_guidance",
                "retrieval_ranking"=>"retrieval_ranking","prompt_digest"=>"prompt_digest",
                _=>return Err("Stored LearningProposal has an unsupported target.".into()),
            };
            let label=if proposal.status=="validated" {"Validated"}else{"User-confirmed"};
            let mut memory = MemoryItem::new(&format!("{label} learning proposal ({}): {}",proposal.target,proposal.summary),
                kind,"evolution_feedback",if proposal.status=="validated" {"validated_feedback"}else{"user_confirmed_feedback"})?;
            memory.scope = if proposal.target == "prompt_digest" {"procedural"}else{"workflow"}.into();
            memory.evidence = proposal.evidence.clone();
            memory.source_event_ids = proposal.evidence.iter().filter_map(|e|e["event_id"].as_str().map(str::to_owned)).collect();
            memory.confidence = if proposal.status=="validated" {0.9}else{0.72};
            memory.tags = vec!["learning".into(),proposal.target.clone()];
            memory.decay = 0.01;
            memory.metadata.insert("learning_proposal_id".into(),json!(proposal.id));
            if let Some(proof)=approval {
                let proof=serde_json::to_value(proof)?;
                let event=self.event("user_confirmation",json!({"proposal_id":proposal.id,"user_confirmation":proof}),"user",session)?;
                memory.evidence.push(json!({"event_id":event.id,"event_type":event.event_type,"timestamp":event.timestamp,"user_confirmation":proof}));
                memory.source_event_ids.push(event.id.clone());
                memory.metadata.insert("user_confirmation".into(),proof.clone());
                proposal.metadata["user_confirmation"]=proof;
                events::insert_event(transaction,&event)?;
            }
            let event = self.event("learning_proposal_applied",json!({"proposal_id":proposal.id,
                "memory_id":memory.id,"target":proposal.target}),"memory_os",session)?;
            memory.evidence.push(json!({"event_id":event.id,"event_type":event.event_type,"timestamp":event.timestamp}));
            memory.source_event_ids.push(event.id.clone());
            memory = self.store.prepare(memory)?;
            put(transaction,&memory,next,"learning_proposal_applied")?;
            events::insert_event(transaction,&event)?;
            proposal.status = "applied".into();
            proposal.applied_memory_id = memory.id.clone();
            proposal.updated_at = models::now();
            save_proposal(transaction,&proposal)?;
            Ok((json!({"memory":memory}),true))
        })
    }

    fn legacy_feedback_status(&self) -> Result<Value> {
        use sha2::Sha256;
        let path = self.store.data_dir.join("memory/learning_proposals.json");
        if !path.try_exists()? {
            return Ok(json!({"present":false}));
        }
        let bytes = fs::read(&path)?;
        let source_sha256 = hex(&Sha256::digest(&bytes));
        let raw: Value = match serde_json::from_slice(&bytes) {
            Ok(raw) => raw,
            Err(_) => {
                return Ok(
                    json!({"present":true,"path":path,"source_sha256":source_sha256,
                "ownership":"unreadable","issue":"Malformed original feedback proposals; preserved."}),
                );
            }
        };
        let Some(proposals) = raw["proposals"].as_array() else {
            return Ok(json!({"present":true,"path":path,
            "source_sha256":source_sha256,"ownership":"unreadable","issue":"Legacy proposal array missing; original preserved."}));
        };
        let verified = !proposals.is_empty()
            && proposals
                .iter()
                .all(|proposal| proposal["metadata"]["workspace_id"] == self.store.workspace_id);
        Ok(
            json!({"present":true,"path":path,"source_sha256":source_sha256,"records":proposals.len(),
            "ownership":if verified {"verified"}else{"unknown_or_mixed"},"automatic_import":false,
            "issue":if verified {"Explicit backup/import required before mutation."}else{"Project ownership must be explicitly established; original preserved and not injected."}}),
        )
    }

    fn read_legacy_feedback(&self, diagnostic: &Value) -> Result<Vec<LearningProposal>> {
        if diagnostic["ownership"] != "verified" {
            return Ok(vec![]);
        }
        let bytes = fs::read(self.store.data_dir.join("memory/learning_proposals.json"))?;
        if hex(&sha2::Sha256::digest(&bytes)) != diagnostic["source_sha256"] {
            return Err("Legacy feedback changed during read; original preserved.".into());
        }
        let raw: Value = serde_json::from_slice(&bytes)?;
        let mut records = Vec::new();
        for original in raw["proposals"]
            .as_array()
            .ok_or("Legacy feedback array missing.")?
        {
            let mut safe = original.clone();
            safety::redact_value(&mut safe)?;
            let proposal =
                decode_proposal(&serde_json::to_string(&safe)?, &self.store.workspace_id)?;
            if records
                .iter()
                .any(|existing: &LearningProposal| existing.id == proposal.id)
            {
                return Err("Legacy feedback contains duplicate ids; original preserved.".into());
            }
            records.push(proposal);
        }
        Ok(records)
    }
}

fn proposal_schema(connection: &Connection) -> Result<()> {
    connection.execute_batch("CREATE TABLE IF NOT EXISTS memory_proposals(id TEXT PRIMARY KEY,created_at TEXT NOT NULL,payload TEXT NOT NULL)")?;
    Ok(())
}
fn save_proposal(connection: &Connection, proposal: &LearningProposal) -> Result<()> {
    connection.execute("INSERT INTO memory_proposals(id,created_at,payload) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload",
        params![proposal.id,proposal.created_at,serde_json::to_string(proposal)?])?;
    Ok(())
}
fn decode_proposal(encoded: &str, owner: &str) -> Result<LearningProposal> {
    let proposal: LearningProposal = serde_json::from_str(encoded)?;
    if proposal.id.trim().is_empty() {
        return Err("LearningProposal requires a nonempty id.".into());
    }
    if proposal.metadata["workspace_id"] != owner {
        return Err("LearningProposal has a conflicting or unknown project owner.".into());
    }
    Ok(proposal)
}
