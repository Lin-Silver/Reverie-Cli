use super::*;

fn finding(content: &str, quote: &str, kind: &str, description: &str) -> Value {
    json!({"issue_type":kind,"severity":"info","description":description,"quote":quote,
        "locations":content.lines().enumerate().filter_map(|(index,line)|line.contains(quote).then_some(index+1)).collect::<Vec<_>>(),
        "evidence_type":"text_match_review_clue","suggested_fix":"Read the cited prose and the established facts before revising; an intentional reference is valid."})
}

fn repetitions(content: &str) -> Result<Vec<String>> {
    let mut candidates = BTreeMap::<String, usize>::new();
    let chinese = Regex::new(r"[\u{3400}-\u{9fff}]+")?;
    for run in chinese.find_iter(content) {
        let chars = run.as_str().chars().collect::<Vec<_>>();
        for size in 8..=32 {
            for window in chars.windows(size) {
                *candidates.entry(window.iter().collect()).or_default() += 1;
            }
        }
    }
    let mut repeated = candidates
        .into_iter()
        .filter_map(|(text, count)| (count >= 3).then_some(text))
        .collect::<Vec<_>>();
    let words = Regex::new(r"[A-Za-z0-9]+(?:'[A-Za-z]+)?")?;
    let lower = content.to_lowercase();
    let words = words
        .find_iter(&lower)
        .map(|word| word.as_str())
        .collect::<Vec<_>>();
    let mut candidates = BTreeMap::<String, usize>::new();
    for size in 4..=14 {
        for window in words.windows(size) {
            *candidates.entry(window.join(" ")).or_default() += 1;
        }
    }
    repeated.extend(
        candidates
            .into_iter()
            .filter_map(|(text, count)| (count >= 2).then_some(text)),
    );
    repeated.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
    let mut result: Vec<String> = vec![];
    for phrase in repeated {
        if !result.iter().any(|prior| prior.contains(&phrase)) {
            result.push(phrase);
            if result.len() == 10 {
                break;
            }
        }
    }
    Ok(result)
}

pub(super) fn consistency(args: &Value, root: &Path) -> Result<Value> {
    let content = args["content"]
        .as_str()
        .ok_or("consistency_checker requires explicit prose content.")?;
    let action = text(args, "action");
    if ![
        "check_full",
        "check_repetitions",
        "check_contradictions",
        "check_timeline",
        "check_character",
        "check_context",
    ]
    .contains(&action)
    {
        return Err("Unknown consistency_checker action.".into());
    }
    let chapter = number(args, "chapter", 1)?;
    if chapter == 0 {
        return Err("Writer chapter must be positive.".into());
    }
    let mut repetitions_found = vec![];
    let mut seen = HashSet::new();
    for sentence in content
        .split(['.', '!', '?', '。', '！', '？'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if !seen.insert(sentence.to_lowercase()) && repetitions_found.len() < 10 {
            repetitions_found.push(finding(
                content,
                sentence,
                "repetition",
                "The same sentence appears more than once.",
            ));
        }
    }
    for phrase in repetitions(content)? {
        if let Some(quote) = content
            .lines()
            .flat_map(|line| line.split(['.', '!', '?', '。', '！', '？']))
            .find(|line| line.to_lowercase().contains(&phrase))
            .map(str::trim)
        {
            repetitions_found.push(finding(
                content,
                quote,
                "repetition",
                "A repeated phrase is a review clue, not a semantic defect.",
            ));
        }
    }
    let mut characters = vec![];
    let mut contradictions = vec![];
    let mut contexts = vec![];
    let story = if !text(args, "novel_id").is_empty() {
        let (project, _) = load_project(root, args)?;
        let _lock = lock(&safe_path(&project, "tracking/native.lock")?)?;
        let state = read_json(&state_path(&project)?)?;
        validate(
            &state,
            project
                .file_name()
                .unwrap()
                .to_str()
                .ok_or("Invalid novel identity.")?,
        )?;
        Some(memory(&state)?)
    } else {
        None
    };
    if let Some(story) = &story {
        for (name, record) in story["characters"].as_object().unwrap() {
            if content.contains(name) {
                if chapter < record["first_appearance_chapter"].as_u64().unwrap_or(1) {
                    characters.push(finding(content,name,"character","The character name occurs before the explicitly recorded introduction chapter; check whether this is an intentional reference."));
                }
                let traits = as_list(&record["traits"])
                    .into_iter()
                    .map(|value| display(&value).to_lowercase())
                    .collect::<Vec<_>>();
                if traits.iter().any(|value| value == "evil")
                    && traits.iter().any(|value| value == "kind")
                {
                    contradictions.push(finding(content,name,"contradiction","The saved traits include both evil and kind; their meaning requires reading the character context."));
                }
            }
        }
        let mentioned = story["locations"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(name, _)| content.contains(name.as_str()))
            .collect::<Vec<_>>();
        for (index, (name, record)) in mentioned.iter().enumerate() {
            for (other, other_record) in mentioned.iter().skip(index + 1) {
                let connected = as_list(&record["connections"])
                    .iter()
                    .any(|item| item.as_str() == Some(other.as_str()))
                    || as_list(&other_record["connections"])
                        .iter()
                        .any(|item| item.as_str() == Some(name.as_str()));
                if !connected {
                    contexts.push(finding(content,name,"context",&format!("Both {name} and {other} are mentioned without an explicitly recorded connection; this does not prove a missing transition.")));
                }
            }
        }
    }
    let temporal = Regex::new(
        r"(?i)\b(?:yesterday|today|tomorrow|next day|previous day|week ago|month ago|year ago)\b|昨天|今天|明天|次日|翌日|前一天|一周前|一月前|一年前",
    )?;
    let temporal_references = temporal.find_iter(content).take(32).map(|item|finding(content,item.as_str(),"timeline","Temporal language must be compared with explicit story chronology; a mention alone is not a contradiction.")).collect::<Vec<_>>();
    let mut issues = vec![];
    match action {
        "check_full" => {
            issues.extend(repetitions_found.clone());
            issues.extend(contradictions.clone());
            issues.extend(characters.clone());
            issues.extend(contexts.clone());
        }
        "check_repetitions" => issues.extend(repetitions_found.clone()),
        "check_contradictions" => issues.extend(contradictions.clone()),
        "check_character" => issues.extend(characters.clone()),
        "check_context" => issues.extend(contexts.clone()),
        _ => {}
    }
    object_result(
        json!({"issues":issues,"repetitions":repetitions_found,"contradictions":contradictions,"character_issues":characters,"context_issues":contexts,
        "timeline_issues":[],"temporal_references":temporal_references,"assessment":"deterministic_text_and_explicit_fact_clues_only","consistency_score":null,
        "semantic_consistency_verified":false,"source_sha256":digest(content.as_bytes()),"novel_facts_supplied":story.is_some(),
        "limitations":"Text matches, mentions and explicit records do not establish causal, timeline or semantic consistency. No inferred issue is a native chapter gate."}),
    )
}

fn tone(content: &str) -> Result<Value> {
    let lower = content.to_lowercase();
    let keywords: &[(&str, &[&str])] = &[
        (
            "happy",
            &[
                "happy",
                "joy",
                "excited",
                "delighted",
                "ecstatic",
                "cheerful",
                "bright",
            ],
        ),
        (
            "sad",
            &[
                "sad", "grief", "mourning", "tragic", "sorrow", "weeping", "tears",
            ],
        ),
        (
            "tense",
            &[
                "tension", "conflict", "danger", "threat", "fear", "anxiety", "nervous",
            ],
        ),
        (
            "calm",
            &[
                "calm", "peaceful", "serene", "tranquil", "quiet", "still", "rest",
            ],
        ),
        (
            "mysterious",
            &[
                "mystery", "secret", "unknown", "hidden", "obscure", "cryptic",
            ],
        ),
        (
            "dark",
            &[
                "darkness",
                "evil",
                "malice",
                "sinister",
                "grim",
                "bleak",
                "oppressive",
            ],
        ),
        (
            "hopeful",
            &[
                "hope",
                "promise",
                "light",
                "future",
                "possibility",
                "chance",
            ],
        ),
        (
            "nostalgic",
            &["memory", "remember", "past", "old", "long ago", "once"],
        ),
        (
            "melancholic",
            &[
                "melancholy",
                "wistful",
                "bittersweet",
                "longing",
                "yearning",
            ],
        ),
        (
            "dramatic",
            &[
                "sudden",
                "shocking",
                "surprising",
                "astonishing",
                "dramatic",
            ],
        ),
    ];
    let units = Regex::new(r"[\u{3400}-\u{9fff}]|[A-Za-z0-9]+")?
        .find_iter(content)
        .count();
    let mut scores = serde_json::Map::new();
    let mut evidence = vec![];
    let mut dominant = "neutral";
    let mut highest = 0.0f64;
    for (name, words) in keywords {
        let matches = words
            .iter()
            .filter(|word| lower.contains(**word))
            .copied()
            .collect::<Vec<_>>();
        if !matches.is_empty() {
            let score = (matches.len() as f64 / (units as f64 / 100.0).max(1.0)).min(1.0);
            scores.insert((*name).into(), json!(score));
            if score > highest {
                highest = score;
                dominant = name;
            }
            evidence.push(json!({"tone":name,"matched_keywords":matches}));
        }
    }
    let sentences = content
        .split(['.', '!', '?', '。', '！', '？'])
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>();
    let chinese = content
        .chars()
        .any(|ch| matches!(ch, '\u{3400}'..='\u{9fff}'));
    let count = if chinese {
        sentences.iter().map(|part| length(part)).sum::<usize>()
    } else {
        sentences
            .iter()
            .map(|part| part.split_whitespace().count())
            .sum::<usize>()
    };
    let average = count as f64 / sentences.len().max(1) as f64;
    let pacing = if sentences.is_empty() {
        "moderate"
    } else if average < if chinese { 18.0 } else { 10.0 } {
        "fast"
    } else if average > if chinese { 45.0 } else { 25.0 } {
        "slow"
    } else {
        "moderate"
    };
    let intensity =
        scores.values().filter_map(Value::as_f64).sum::<f64>() / scores.len().max(1) as f64;
    Ok(
        json!({"tone":dominant,"confidence":highest,"intensity":intensity,"pacing":pacing,"all_tones":scores,"evidence":evidence,
        "assessment":"lexical_heuristics_only","limitations":"English keyword matches and sentence length do not establish emotional or narrative quality; nonmatching languages may have no tone evidence."}),
    )
}

pub(super) fn plot(args: &Value) -> Result<Value> {
    let content = args["content"].as_str().unwrap_or("");
    match text(args, "action") {
        "analyze_tone" => object_result(tone(content)?),
        "detect_repetitions" => object_result(
            json!({"repetitions":repetitions(content)?,"source_sha256":digest(content.as_bytes()),"assessment":"text_matches_only","limitations":"Repeated text may be intentional; inspect its context before revising."}),
        ),
        "check_character_voice" => {
            let dialogues = strings(args, "dialogues")?;
            if dialogues.is_empty() {
                return Err("No dialogues provided for character voice analysis.".into());
            }
            let contractions = Regex::new(r"\b\w+n't\b|\b\w+'[a-z]{1,2}\b")?;
            let sentences = dialogues
                .iter()
                .map(|text| {
                    text.split(['.', '!', '?', '。', '！', '？'])
                        .filter(|part| !part.trim().is_empty())
                        .count()
                })
                .sum::<usize>();
            object_result(
                json!({"consistency_score":null,"assessment":"descriptive_only","sentence_length_unit":"non-whitespace characters","dialogue_count":dialogues.len(),"character_name":text(args,"character"),
                "speech_patterns":{"contractions":dialogues.iter().map(|text|contractions.find_iter(text).count()).sum::<usize>(),"exclamations":dialogues.iter().map(|text|text.chars().filter(|ch|matches!(ch,'!'|'！')).count()).sum::<usize>(),"questions":dialogues.iter().map(|text|text.chars().filter(|ch|matches!(ch,'?'|'？')).count()).sum::<usize>(),"average_sentence_length":dialogues.iter().map(|text|length(text)).sum::<usize>() as f64/sentences.max(1) as f64},
                "limitations":"Punctuation and length describe surface habits; they do not prove character voice or motivation consistency."}),
            )
        }
        action @ ("analyze_flow" | "summarize_arc") => {
            let chapters = args["chapters"]
                .as_array()
                .filter(|items| !items.is_empty())
                .ok_or("No chapters provided for flow or arc analysis.")?;
            let mut parsed = vec![];
            for chapter in chapters {
                let pair = chapter.as_array().filter(|pair| pair.len() == 2).ok_or(
                    "Plot chapters must be [positive chapter number, explicit prose] pairs.",
                )?;
                let number = pair[0]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .ok_or("Plot chapter must be a positive integer.")?;
                let prose = pair[1].as_str().ok_or("Plot chapter prose must be text.")?;
                parsed.push((number, prose, tone(prose)?));
            }
            let transitions=parsed.windows(2).filter(|pair|pair[0].2["intensity"].as_f64().unwrap_or(0.0)>0.7&&pair[1].2["intensity"].as_f64().unwrap_or(0.0)<0.3)
                .map(|pair|json!({"chapters":[pair[0].0,pair[1].0],"description":"A lexical tone index changes abruptly; inspect the actual transition.","evidence_type":"lexical_heuristic"})).collect::<Vec<_>>();
            let sequence = parsed
                .windows(2)
                .filter(|pair| pair[0].0.checked_add(1) != Some(pair[1].0))
                .map(|pair| json!([pair[0].0, pair[1].0]))
                .collect::<Vec<_>>();
            let summary = format!(
                "Supplied arc spans {} chapters; lexical opening tone is {}, final tone is {}. These are text observations, not an assessment of narrative quality.",
                parsed.len(),
                text(&parsed[0].2, "tone"),
                text(&parsed.last().unwrap().2, "tone")
            );
            let mut result = object_result(
                json!({"summary":summary,"logical_gaps":[],"timeline_conflicts":[],"character_teleportation":[],"unresolved_threads":[],"abrupt_transitions":transitions,"nonconsecutive_chapters":sequence,
                "chapter_evidence":parsed.iter().map(|(number,prose,tone)|json!({"chapter":number,"sha256":digest(prose.as_bytes()),"tone":tone})).collect::<Vec<_>>(),"assessment":"supplied_text_heuristics_only","semantic_flow_verified":false,"limitations":"Keyword shifts and chapter numbering do not prove causal continuity or resolve plot threads."}),
            )?;
            if action == "summarize_arc" {
                result["output"] = json!(summary);
            }
            Ok(result)
        }
        _ => Err("Unknown plot_analyzer action.".into()),
    }
}
