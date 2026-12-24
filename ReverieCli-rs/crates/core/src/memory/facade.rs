use super::*;

#[derive(Clone, Debug)]
pub struct MemoryOs {
    pub store: MemoryStore,
}

impl MemoryOs {
    pub fn with_event_projector(mut self, projector: EventProjector) -> Self {
        self.store.event_projector = Some(projector);
        self
    }

    pub fn open(data: &Path, project: &Path) -> Result<Self> {
        Self::open_with_cancel(data, project, &|| false)
    }

    pub fn open_with_cancel(
        data: &Path,
        project: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self> {
        Ok(Self {
            store: MemoryStore::open_with_cancel(data, project, cancelled)?,
        })
    }

    /// Read an existing project store without initializing one after a missing-file race.
    pub fn open_existing(data: &Path, project: &Path) -> Result<Option<Self>> {
        Self::open_existing_with_cancel(data, project, &|| false)
    }

    pub fn open_existing_with_cancel(
        data: &Path,
        project: &Path,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Self>> {
        Ok(
            MemoryStore::open_existing_with_cancel(data, project, cancelled)?
                .map(|store| Self { store }),
        )
    }

    pub fn record_event(
        &self,
        event: MemoryEvent,
        consolidate: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryEvent> {
        let event = self.store.append_event(event, cancelled)?;
        if consolidate {
            self.store.consolidate_events(std::slice::from_ref(&event), cancelled).map_err(|error|
                format!("Memory event {} committed; consolidation is pending and may be retried: {error}", event.id))?;
        }
        Ok(event)
    }

    pub fn manage(
        &self,
        arguments: &Value,
        session: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        check(cancelled)?;
        match string(arguments, "action", "")?.as_str() {
            "remember" => {
                let mut item = MemoryItem::new(
                    &required(arguments, "content")?,
                    &nonempty(arguments, "memory_type", "fact")?,
                    &nonempty(arguments, "source", "agent")?,
                    &nonempty(arguments, "provenance", "explicit_statement")?,
                )?;
                if matches!(
                    item.provenance.trim(),
                    "validated_feedback" | "user_confirmed_feedback"
                ) {
                    return Err(
                        "Confirmed or validated feedback requires an applied learning proposal."
                            .into(),
                    );
                }
                item.scope = nonempty(arguments, "scope", "project")?;
                item.tags = strings(arguments, "tags")?;
                item.confidence = number(arguments, "confidence", 0.8)?;
                item.supersedes = strings(arguments, "supersedes")?;
                item.metadata.insert("session_id".into(), json!(session));
                let topic = string(arguments, "topic", "")?.trim().to_lowercase();
                if !topic.is_empty() {
                    item.metadata.insert("topic".into(), json!(topic));
                }
                item = self.store.prepare(item)?;
                let mut event = self.event(
                    "memory_remembered",
                    json!({"content":item.content,
                    "memory_type":item.memory_type,"scope":item.scope,"topic":topic}),
                    &item.source,
                    session,
                )?;
                event.tags.clone_from(&item.tags);
                item.source_event_ids.push(event.id.clone());
                item.evidence.push(json!({"event_id":event.id,"event_type":event.event_type,"timestamp":event.timestamp}));
                Ok(serde_json::to_value(self.store.remember_event(
                    item,
                    Some(&event),
                    cancelled,
                )?)?)
            }
            "correct" => {
                let id = required(arguments, "memory_id")?;
                self.check_session(&id, session)?;
                let content = required(arguments, "content")?;
                let event = self.event(
                    "memory_corrected",
                    json!({"memory_id":id,"content":content}),
                    "tool",
                    session,
                )?;
                let memory = self
                    .store
                    .correct_event(
                        &id,
                        &content,
                        &strings(arguments, "tags")?,
                        Some(&event),
                        cancelled,
                    )?
                    .ok_or("MemoryItem not found or inactive.")?;
                Ok(json!({"memory":memory}))
            }
            "delete" => {
                let id = required(arguments, "memory_id")?;
                self.check_session(&id, session)?;
                let hard = boolean(arguments, "hard", false)?;
                let event = self.event(
                    "memory_deleted",
                    json!({"memory_id":id,"hard":hard}),
                    "tool",
                    session,
                )?;
                if !self
                    .store
                    .delete_event(&id, hard, Some(&event), cancelled)?
                {
                    return Err("MemoryItem not found.".into());
                }
                Ok(
                    json!({"memory_id":id,"deleted":true,"hard":hard,"source_events_preserved":true,"secure_erase":false}),
                )
            }
            "get" => {
                let memory = self
                    .store
                    .get(&required(arguments, "memory_id")?, true)?
                    .ok_or("MemoryItem not found.")?;
                let memory = self
                    .store
                    .model_item(memory, cancelled)?
                    .ok_or("Memory evidence is unavailable to this model view.")?;
                if memory.scope == "session"
                    && memory.metadata["session_id"].as_str() != Some(session)
                {
                    return Err("MemoryItem belongs to a different session.".into());
                }
                Ok(json!({"memory":memory}))
            }
            "list" => {
                let mut filter = filter(arguments, session)?;
                let query = string(arguments, "query", "")?;
                if query.is_empty() {
                    let mut memories = Vec::new();
                    let limit = filter.limit.take();
                    for item in self.store.load_items(&filter, cancelled)? {
                        if limit == Some(memories.len()) {
                            break;
                        }
                        if let Some(item) = self.store.model_item(item, cancelled)? {
                            memories.push(item);
                        }
                    }
                    Ok(json!({"memories":memories}))
                } else {
                    Ok(
                        json!({"memories":self.store.recall(&query,&filter,limit(arguments,20)?,cancelled)?}),
                    )
                }
            }
            "conflicts" => {
                let mut conflicts = Vec::new();
                for mut conflict in self.store.conflicts_for_session(session, cancelled)? {
                    let item = serde_json::from_value(conflict["memory"].clone())?;
                    if let Some(item) = self.store.model_item(item, cancelled)? {
                        conflict["memory"] = serde_json::to_value(item)?;
                        conflicts.push(conflict);
                    }
                }
                Ok(json!({"conflicts":conflicts}))
            }
            "consolidate" => Ok(
                json!({"memory_ids":self.store.consolidate_recent(limit(arguments,200)?,cancelled)?
                .iter().map(|item|&item.id).collect::<Vec<_>>()}),
            ),
            "status" => self.store.status(),
            _ => Err("Unknown memory manager action.".into()),
        }
    }

    pub fn retrieve(
        &self,
        arguments: &Value,
        session: &str,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Value> {
        let query = required(arguments, "query")?;
        let mode = match string(arguments, "action", "recall")?.as_str() {
            "recall" => retrieval::RetrievalMode::Recall,
            "answer" => retrieval::RetrievalMode::Answer,
            _ => return Err("Unknown memory retrieval action.".into()),
        };
        let (revision, hits, _) = self.store.ranked_snapshot(
            &query,
            &filter(arguments, session)?,
            limit(arguments, 8)?,
            mode,
            cancelled,
        )?;
        self.store.touch_access(
            &hits.iter().map(|hit| hit.item.clone()).collect::<Vec<_>>(),
            cancelled,
        )?;
        let mut records = Vec::new();
        for hit in &hits {
            let mut record = serde_json::to_value(&hit.item)?;
            record["score"] = json!(hit.score);
            if boolean(arguments, "explain", true)? {
                record["reasons"] = json!(hit.reasons);
            }
            record["components"] = json!(hit.components);
            record["evidence_event_ids"] = json!(hit.item.source_event_ids);
            records.push(record);
        }
        if matches!(mode, retrieval::RetrievalMode::Answer) {
            let answer = if hits.is_empty() {
                "No project memory supports an answer.".into()
            } else {
                format!(
                    "Project memory evidence:\n{}",
                    hits.iter()
                        .map(|hit| format!("- {}", hit.item.content))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            Ok(
                json!({"answer":answer,"sources":hits.iter().map(|hit|json!({"memory_id":hit.item.id,
                "type":hit.item.memory_type,"score":hit.score,"confidence":hit.item.confidence,
                "provenance":hit.item.provenance,"source":hit.item.source,"version":hit.item.version,
                "evidence_event_ids":hit.item.source_event_ids})).collect::<Vec<_>>(),"grounded":!hits.is_empty()}),
            )
        } else {
            Ok(json!({"memories":records,"revision":revision}))
        }
    }

    pub fn context(
        &self,
        query: &str,
        session: &str,
        max_tokens: usize,
        count_tokens: &impl Fn(&str) -> usize,
        cancelled: &impl Fn() -> bool,
    ) -> Result<MemoryContextPackage> {
        self.store
            .context(query, session, max_tokens, count_tokens, cancelled)
    }

    pub(super) fn event(
        &self,
        kind: &str,
        payload: Value,
        actor: &str,
        session: &str,
    ) -> Result<MemoryEvent> {
        let mut event = MemoryEvent::new(kind, payload, actor, session, &self.store.workspace_id);
        let mut value = serde_json::to_value(&event)?;
        safety::redact_value(&mut value)?;
        event = serde_json::from_value(value)?;
        event.validate(&self.store.workspace_id)?;
        Ok(event)
    }

    fn check_session(&self, id: &str, session: &str) -> Result<()> {
        if let Some(record) = self.store.get(id, true)?
            && record.scope == "session"
            && record.metadata["session_id"].as_str() != Some(session)
        {
            return Err("MemoryItem belongs to a different session.".into());
        }
        Ok(())
    }
}

pub(super) fn string(arguments: &Value, key: &str, default: &str) -> Result<String> {
    match arguments.get(key) {
        None => Ok(default.into()),
        Some(value) => value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{key} must be a string.").into()),
    }
}
fn nonempty(arguments: &Value, key: &str, default: &str) -> Result<String> {
    let value = string(arguments, key, default)?;
    Ok(if value.trim().is_empty() {
        default.into()
    } else {
        value
    })
}
pub(super) fn required(arguments: &Value, key: &str) -> Result<String> {
    let value = string(arguments, key, "")?;
    if value.trim().is_empty() {
        return Err(format!("{key} is required.").into());
    }
    Ok(value)
}
fn strings(arguments: &Value, key: &str) -> Result<Vec<String>> {
    match arguments.get(key) {
        None => Ok(vec![]),
        Some(value) => value
            .as_array()
            .ok_or("Expected string array.")?
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "Expected string array.".into())
            })
            .collect(),
    }
}
pub(super) fn number(arguments: &Value, key: &str, default: f64) -> Result<f64> {
    match arguments.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{key} must be a finite number.").into()),
    }
}
pub(super) fn boolean(arguments: &Value, key: &str, default: bool) -> Result<bool> {
    match arguments.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| format!("{key} must be boolean.").into()),
    }
}
fn limit(arguments: &Value, default: usize) -> Result<usize> {
    match arguments.get("limit") {
        None => Ok(default),
        Some(value) => value
            .as_u64()
            .filter(|value| *value <= 500)
            .map(|value| value as usize)
            .ok_or_else(|| "limit must be an integer from 0 to 500.".into()),
    }
}
fn filter(arguments: &Value, session: &str) -> Result<MemoryFilter> {
    Ok(MemoryFilter {
        scope: string(arguments, "scope", "")?,
        memory_type: string(arguments, "memory_type", "")?,
        session_id: session.into(),
        min_confidence: number(arguments, "min_confidence", 0.0)?,
        as_of: string(arguments, "as_of", "")?,
        changed_since: string(arguments, "changed_since", "")?,
        limit: Some(limit(arguments, 20)?),
        ..MemoryFilter::default()
    })
}
