use reverie_core::Result;
use reverie_core::memory::{MemoryItem, MemoryOs};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

fn fixture() -> Result<MemoryOs> {
    let root = std::env::var_os("REVERIE_MEMORY_TEST_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".runtime/memoryos-tests"))
        .join(uuid::Uuid::new_v4().to_string());
    let project = root.join("project");
    fs::create_dir_all(&project)?;
    MemoryOs::open(&root.join("data"), &project)
}

fn answer(memory: &MemoryOs, query: &str) -> Result<Value> {
    memory.retrieve(&json!({"action":"answer", "query": query}), "s1", &|| false)
}

fn assert_empty(result: &Value) {
    assert_eq!(result["grounded"], false);
    assert_eq!(result["sources"], json!([]));
    assert_eq!(result["answer"], "No project memory supports an answer.");
}

fn assert_only(result: &Value, item: &MemoryItem) {
    assert_eq!(result["grounded"], true);
    assert_eq!(result["sources"].as_array().unwrap().len(), 1);
    let source = &result["sources"][0];
    assert_eq!(source["memory_id"], item.id);
    assert_eq!(source["version"], item.version);
    assert_eq!(source["evidence_event_ids"], json!(item.source_event_ids));
    assert_eq!(
        result["answer"],
        format!("Project memory evidence:\n- {}", item.content)
    );
}

#[test]
fn answer_rejects_unrelated_durable_defaults_without_reinforcing_them() -> Result<()> {
    let memory = fixture()?;
    let item = memory.store.upsert(
        MemoryItem::new(
            "The notebook is teal.",
            "preference",
            "user",
            "explicit_statement",
        )?,
        &|| false,
    )?;
    let revision = memory.store.revision()?;
    for query in ["quasar", "火星轨道", "What is the warranty?", "星", "🪐"] {
        assert_empty(&answer(&memory, query)?);
    }
    assert_eq!(memory.store.get(&item.id, false)?.unwrap().access_count, 0);
    assert_eq!(memory.store.revision()?, revision);
    let recall = memory.retrieve(&json!({"query":"quasar"}), "s1", &|| false)?;
    assert_eq!(recall["memories"][0]["id"], item.id);
    assert_eq!(memory.store.get(&item.id, false)?.unwrap().access_count, 1);
    Ok(())
}

#[test]
fn answer_filters_before_limit_and_diversity_not_afterwards() -> Result<()> {
    let memory = fixture()?;
    for i in 0..48 {
        let mut item = MemoryItem::new(
            &format!("The notebook_marker is teal {i}."),
            "instruction",
            "user",
            "explicit_statement",
        )?;
        item.confidence = 1.0;
        memory.store.upsert(item, &|| false)?;
    }
    let mut target = MemoryItem::new("Orchard_marker: PLUM", "feedback", "user", "observed")?;
    target.confidence = 0.1;
    let target = memory.store.upsert(target, &|| false)?;
    let args = json!({"action":"answer","query":"What is the orchard_marker?","limit":1});
    let result = memory.retrieve(&args, "s1", &|| false)?;
    assert_only(&result, &target);
    assert_empty(&answer(&memory, "absent_marker")?);
    let mut floor = args.clone();
    floor["min_confidence"] = json!(0.5);
    assert_empty(&memory.retrieve(&floor, "s1", &|| false)?);
    let mut zero = args.clone();
    zero["limit"] = json!(0);
    assert_empty(&memory.retrieve(&zero, "s1", &|| false)?);
    Ok(())
}

#[test]
fn answers_keep_cjk_topic_tag_and_complete_identifier_evidence() -> Result<()> {
    let memory = fixture()?;
    let mut item = MemoryItem::new("默认果园采用梅色。", "fact", "user", "observed")?;
    item.tags.push("orchard_colour".into());
    item.metadata.insert("topic".into(), json!("palette"));
    let item = memory.store.upsert(item, &|| false)?;
    memory.store.upsert(
        MemoryItem::new(
            "The notebook_colour is teal.",
            "instruction",
            "user",
            "observed",
        )?,
        &|| false,
    )?;
    for query in [
        "果园",
        "梅",
        "果园采用什么颜色",
        "ORCHARD_COLOUR",
        "Which palette?",
    ] {
        assert_only(&answer(&memory, query)?, &item);
    }
    Ok(())
}

#[test]
fn corrected_versions_keep_their_validity_and_evidence_not_another_subjects() -> Result<()> {
    let memory = fixture()?;
    let save = |content: &str, kind: &str| -> Result<MemoryItem> {
        let result = memory.manage(
            &json!({"action":"remember","content":content,"memory_type":kind}),
            "s1",
            &|| false,
        )?;
        Ok(serde_json::from_value(result["memory"].clone())?)
    };
    save("The notebook_marker is teal.", "preference")?;
    let before = save("The orchard_marker is orange.", "fact")?;
    let edit = memory.manage(
        &json!({"action":"correct","memory_id":before.id,"content":"The orchard_marker is plum."}),
        "s1",
        &|| false,
    )?;
    let after: MemoryItem = serde_json::from_value(edit["memory"].clone())?;
    for item in [&before, &after] {
        let result = memory.retrieve(
            &json!({"action":"answer","query":"orchard_marker","as_of":item.valid_from,"limit":1}),
            "s1",
            &|| false,
        )?;
        assert_only(&result, item);
    }
    assert_only(&answer(&memory, "orchard_marker")?, &after);
    memory.store.delete(&after.id, true, &|| false)?;
    assert_empty(&answer(&memory, "orchard_marker")?);
    Ok(())
}

#[test]
fn matching_private_evidence_requires_the_owning_session_and_cancellation_aborts() -> Result<()> {
    let memory = fixture()?;
    let result = memory.manage(
        &json!({"action":"remember","content":"The sapphire_scope is private.","scope":"session"}),
        "s1",
        &|| false,
    )?;
    let private: MemoryItem = serde_json::from_value(result["memory"].clone())?;
    memory.store.upsert(
        MemoryItem::new("A public default", "preference", "user", "observed")?,
        &|| false,
    )?;
    let args = json!({"action":"answer","query":"sapphire_scope"});
    assert!(memory.retrieve(&args, "s1", &|| true).is_err());
    for session in ["", "s2"] {
        assert_empty(&memory.retrieve(&args, session, &|| false)?);
    }
    assert_only(&memory.retrieve(&args, "s1", &|| false)?, &private);
    Ok(())
}

fn ranked_budget_fixture(large: usize) -> Result<(MemoryOs, MemoryItem)> {
    let memory = fixture()?;
    for i in 0..large {
        let mut item = MemoryItem::new(
            &format!("orchard_marker field {i}"),
            "instruction",
            "fixture",
            "observed",
        )?;
        item.confidence = 1.0;
        // Large supporting notes count toward the rendered package, not just the body.
        item.metadata
            .insert("notes".into(), json!("evidence 果园 ".repeat(480)));
        memory.store.upsert(item, &|| false)?;
    }
    let mut item = MemoryItem::new("orchard_marker is plum", "feedback", "fixture", "observed")?;
    item.confidence = 0.1;
    let target = memory.store.upsert(item, &|| false)?;
    let ranked = memory.retrieve(
        &json!({"action":"recall","query":"orchard_marker","limit":50}),
        "s1",
        &|| false,
    )?;
    assert_eq!(ranked["memories"][large]["id"], target.id);
    Ok((memory, target))
}

#[test]
fn empty_bundle_can_fit_one_complete_relevant_record_from_the_same_ranked_snapshot() -> Result<()> {
    let (memory, target) = ranked_budget_fixture(10)?;
    let count = |text: &str| text.chars().count();
    let package = |budget| memory.context("orchard_marker", "s1", budget, &count, &|| false);
    let revision = memory.store.revision()?;
    let original_access = memory.store.get(&target.id, false)?.unwrap().access_count;
    let result = package(1800)?;
    assert_eq!(result.memory_ids, vec![target.id.clone()]);
    assert_eq!(result.records.len(), 1);
    assert!(result.content.contains(&target.content));
    assert!(!result.content.contains("notes"));
    assert_eq!(result.token_estimate, count(&result.content));
    assert_eq!(result.revision, revision);
    assert_eq!(
        memory.store.get(&target.id, false)?.unwrap().access_count,
        original_access + 1
    );
    assert_eq!(package(result.token_estimate)?.content, result.content);
    for budget in [0, result.token_estimate - 1] {
        let empty = package(budget)?;
        assert!(
            empty.content.is_empty() && empty.memory_ids.is_empty() && empty.records.is_empty()
        );
    }
    for row in memory.store.load_items(&Default::default(), &|| false)? {
        let expected = if row.id == target.id {
            original_access + 2
        } else {
            1
        };
        assert_eq!(row.access_count, expected);
    }
    assert_eq!(memory.store.revision()?, revision);
    Ok(())
}

#[test]
fn reserve_must_not_displace_a_regular_fit_or_scan_arbitrarily_deep() -> Result<()> {
    let count = |text: &str| text.chars().count();
    let (memory, target) = ranked_budget_fixture(10)?;
    let mut top = MemoryItem::new("orchard_marker", "instruction", "fixture", "observed")?;
    top.confidence = 1.0;
    let top = memory.store.upsert(top, &|| false)?;
    let result = memory.context("orchard_marker", "s1", 2800, &count, &|| false)?;
    assert_eq!(result.memory_ids, vec![top.id]);
    assert!(!result.content.contains(&target.content));
    let (deep, target) = ranked_budget_fixture(20)?;
    let result = deep.context("orchard_marker", "s1", 2800, &count, &|| false)?;
    assert!(result.records.is_empty());
    assert_eq!(deep.store.get(&target.id, false)?.unwrap().access_count, 1);
    Ok(())
}

#[test]
fn budget_reserve_never_revives_deleted_foreign_or_unrelated_memory() -> Result<()> {
    let (memory, target) = ranked_budget_fixture(10)?;
    memory.store.delete(&target.id, false, &|| false)?;
    memory.store.upsert(
        MemoryItem::new("unrelated_marker", "preference", "fixture", "observed")?,
        &|| false,
    )?;
    memory.manage(
        &json!({"action":"remember","scope":"session","content":"orchard_marker is private"}),
        "s2",
        &|| false,
    )?;
    let count = |text: &str| text.chars().count();
    for session in ["s1", ""] {
        let result = memory.context("orchard_marker", session, 2000, &count, &|| false)?;
        assert!(result.content.is_empty() && result.memory_ids.is_empty());
    }
    assert!(
        memory
            .context("orchard_marker", "s1", 2000, &count, &|| true)
            .is_err()
    );
    Ok(())
}

fn remember_fact(memory: &MemoryOs, session: &str, scope: &str) -> Result<MemoryItem> {
    let response = memory.manage(
        &json!({"action":"remember","scope":scope,"content":"The orchard_marker is orange."}),
        session,
        &|| false,
    )?;
    Ok(serde_json::from_value(response["memory"].clone())?)
}

#[test]
fn repeated_confirmation_keeps_the_first_instant_and_only_then_known_evidence() -> Result<()> {
    let memory = fixture()?;
    let first = remember_fact(&memory, "creator", "project")?;
    assert_only(&answer(&memory, "orchard_marker")?, &first);
    let accessed = memory.store.get(&first.id, true)?.unwrap();
    assert_eq!(accessed.access_count, 1);
    let second = remember_fact(&memory, "reader", "project")?;
    let third = remember_fact(&memory, "reviewer", "project")?;
    for (index, item) in [&second, &third].into_iter().enumerate() {
        assert_eq!(item.id, first.id);
        assert_eq!(item.version, first.version);
        assert_eq!(item.valid_from, first.valid_from);
        assert_eq!(item.created_at, first.created_at);
        assert_eq!(item.metadata["session_id"], "creator");
        assert_eq!(item.source_event_ids.len(), index + 2);
        assert_eq!(item.access_count, accessed.access_count);
        assert_eq!(item.last_accessed_at, accessed.last_accessed_at);
    }
    let offset = chrono::DateTime::parse_from_rfc3339(&first.updated_at)?
        .with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
        .to_rfc3339();
    for (at, expected) in [
        (&offset, &first),
        (&first.valid_from, &first),
        (&first.updated_at, &first),
        (&second.updated_at, &second),
        (&third.updated_at, &third),
    ] {
        let mut args = json!({"query":"orchard_marker","action":"answer","as_of":at});
        assert_only(&memory.retrieve(&args, "query", &|| false)?, expected);
        args["action"] = json!("recall");
        let recall = memory.retrieve(&args, "query", &|| false)?;
        assert_eq!(recall["memories"][0]["evidence"], json!(expected.evidence));
        assert_eq!(
            recall["memories"][0]["source_event_ids"],
            json!(expected.source_event_ids)
        );
        assert_eq!(
            recall["memories"][0]["evidence_event_ids"],
            json!(expected.source_event_ids)
        );
        let list = memory.manage(&json!({"action":"list","as_of":at}), "query", &|| false)?;
        assert_eq!(list["memories"][0]["evidence"], json!(expected.evidence));
    }
    assert_only(&answer(&memory, "orchard_marker")?, &third);
    assert_eq!(memory.store.revision()?, 3);
    Ok(())
}

#[test]
fn reconfirmation_does_not_cross_correction_delete_or_session_boundaries() -> Result<()> {
    let memory = fixture()?;
    let first = remember_fact(&memory, "one", "session")?;
    let foreign = remember_fact(&memory, "two", "session")?;
    assert_ne!(first.id, foreign.id);
    let args = json!({"action":"answer","query":"orchard_marker","as_of":first.updated_at});
    let latest = remember_fact(&memory, "one", "session")?;
    assert_eq!(latest.id, first.id);
    assert_eq!(latest.source_event_ids.len(), 2);
    assert_only(&memory.retrieve(&args, "one", &|| false)?, &first);
    assert_empty(&memory.retrieve(&args, "two", &|| false)?);
    assert_empty(&memory.retrieve(&args, "", &|| false)?);
    let edit = memory.manage(
        &json!({"action":"correct","memory_id":first.id,
        "content":"The orchard_marker is purple."}),
        "one",
        &|| false,
    )?;
    let fixed: MemoryItem = serde_json::from_value(edit["memory"].clone())?;
    assert_eq!(fixed.version, 2);
    assert_eq!(fixed.source_event_ids.len(), 3);
    assert_only(&memory.retrieve(&args, "one", &|| false)?, &first);
    let at_edit = json!({"action":"answer","query":"orchard_marker","as_of":fixed.valid_from});
    assert_only(&memory.retrieve(&at_edit, "one", &|| false)?, &fixed);
    assert!(memory.store.delete(&fixed.id, true, &|| false)?);
    assert_empty(&memory.retrieve(&at_edit, "one", &|| false)?);
    let now = json!({"action":"answer","query":"orchard_marker"});
    assert_empty(&memory.retrieve(&now, "one", &|| false)?);
    assert_only(&memory.retrieve(&now, "two", &|| false)?, &foreign);
    Ok(())
}

#[test]
fn duplicate_handling_cannot_relabel_source_or_expose_expired_or_scheduled_versions() -> Result<()>
{
    let memory = fixture()?;
    let content = "The orchard_marker is orange.";
    let first = remember_fact(&memory, "one", "project")?;
    let revision = memory.store.revision()?;
    assert!(
        memory
            .manage(
                &json!({"action":"remember","content":content}),
                "two",
                &|| true
            )
            .is_err()
    );
    assert_eq!(memory.store.revision()?, revision);
    assert_eq!(
        memory.store.get(&first.id, true)?.unwrap().source_event_ids,
        first.source_event_ids
    );
    let distinct = memory.manage(
        &json!({"action":"remember","content":content,"source":"different"}),
        "two",
        &|| false,
    )?;
    assert_ne!(distinct["memory"]["id"], first.id);
    assert_eq!(
        distinct["memory"]["source_event_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // A newer, byte-identical fact from another source must not hide the original.
    let again = remember_fact(&memory, "three", "project")?;
    assert_eq!(again.id, first.id);
    assert_eq!(again.source_event_ids.len(), 2);
    assert!(
        !again
            .source_event_ids
            .iter()
            .any(|id| distinct["memory"]["source_event_ids"][0] == *id)
    );
    for (marker, from, to) in [
        (
            "expired_marker",
            "2000-01-01T00:00:00Z",
            "2001-01-01T00:00:00Z",
        ),
        ("future_marker", "2099-01-01T00:00:00Z", ""),
    ] {
        let mut item = MemoryItem::new(marker, "fact", "agent", "explicit_statement")?;
        item.created_at = from.into();
        item.valid_from = from.into();
        item.valid_to = to.into();
        let item = memory.store.upsert(item, &|| false)?;
        assert_empty(&answer(&memory, marker)?);
        let response = memory.manage(
            &json!({"action":"remember","content":marker}),
            "one",
            &|| false,
        )?;
        assert_ne!(response["memory"]["id"], item.id);
        let current = memory.store.get(&item.id, true)?.unwrap();
        assert_eq!(current.valid_from, from);
        assert_eq!(current.valid_to, to);
        assert!(current.source_event_ids.is_empty());
    }
    Ok(())
}
