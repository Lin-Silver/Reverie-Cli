use super::*;

fn finding_at(quote: &str, kind: &str, description: &str, locations: Vec<usize>) -> Value {
    json!({"issue_type":kind,"severity":"info","description":description,"quote":quote,
        "locations":locations,
        "evidence_type":"text_match_review_clue","suggested_fix":"Read the cited prose and the established facts before revising; an intentional reference is valid."})
}

fn finding(content: &str, quote: &str, kind: &str, description: &str) -> Value {
    let locations = content
        .lines()
        .enumerate()
        .filter_map(|(index, line)| line.contains(quote).then_some(index + 1))
        .collect::<Vec<_>>();
    finding_at(quote, kind, description, locations)
}

// A longer unbroken English word is not evidence of the saved character
// name. Keep literal matching for names outside this narrow ASCII grammar;
// this is a text clue, not named-entity or alias recognition.
fn character_name_locations(content: &str, name: &str) -> Vec<usize> {
    if !content.contains(name) {
        return Vec::new();
    }
    let simple_english = name.bytes().any(|byte| byte.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b' ' | b'-' | b'\''));
    let name_matches = |line: &str| {
        if !simple_english {
            return line.contains(name);
        }
        let bytes = line.as_bytes();
        let word_byte = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
        line.match_indices(name).any(|(offset, _)| {
            let before = offset.checked_sub(1).and_then(|index| bytes.get(index));
            let after = bytes.get(offset + name.len());
            !before.is_some_and(word_byte) && !after.is_some_and(word_byte)
        })
    };
    content
        .lines()
        .enumerate()
        .filter_map(|(index, line)| name_matches(line).then_some(index + 1))
        .collect()
}

// Regex matches arrive in source order. Group by exact visible quote, retain
// the first 32 distinct cues, and calculate original line numbers from their
// actual match offsets rather than rescanning lines for arbitrary substrings.
fn located_temporal_quotes<'a>(
    content: &str,
    matches: impl IntoIterator<Item = (usize, &'a str)>,
) -> Vec<(&'a str, Vec<usize>)> {
    let mut line = 1usize;
    let mut boundaries = content
        .match_indices('\n')
        .map(|(index, _)| index)
        .peekable();
    let mut result: Vec<(&'a str, Vec<usize>)> = Vec::new();
    for (offset, quote) in matches {
        while boundaries.peek().is_some_and(|index| *index < offset) {
            boundaries.next();
            line += 1;
        }
        if let Some((_, locations)) = result.iter_mut().find(|(word, _)| *word == quote) {
            if locations.last() != Some(&line) {
                locations.push(line);
            }
        } else if result.len() < 32 {
            result.push((quote, vec![line]));
        }
    }
    result
}

// Surface sentence metrics use the same explicit delimiter set. A period
// between ASCII digits is a decimal/version separator, not a sentence break.
// Return an original byte offset with each borrowed slice for exact evidence.
fn specialist_sentence_slices(content: &str) -> impl Iterator<Item = (usize, &str)> + '_ {
    let mut chars = content.char_indices().peekable();
    let mut start = 0usize;
    let mut previous: Option<char> = None;
    let mut finished = false;
    std::iter::from_fn(move || {
        if finished {
            return None;
        }
        while let Some((offset, ch)) = chars.next() {
            let numeric_dot = ch == '.'
                && previous.is_some_and(|value| value.is_ascii_digit())
                && chars
                    .peek()
                    .is_some_and(|(_, value)| value.is_ascii_digit());
            previous = Some(ch);
            if !numeric_dot && matches!(ch, '.' | '!' | '?' | '。' | '！' | '？') {
                let slice = (start, &content[start..offset]);
                start = offset + ch.len_utf8();
                return Some(slice);
            }
        }
        finished = true;
        Some((start, &content[start..]))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SentenceOccurrence<'a> {
    quote: &'a str,
    line_start: usize,
    line_end: usize,
    byte_start: usize,
    byte_end: usize,
}

// Keep the existing sentence delimiters and case-insensitive repeat heuristic,
// but retain the actual first and later source slices and their original ranges.
fn repeated_sentence_occurrences(content: &str) -> Vec<Vec<SentenceOccurrence<'_>>> {
    let mut first = BTreeMap::<String, SentenceOccurrence<'_>>::new();
    let mut group_index = BTreeMap::<String, usize>::new();
    let mut groups: Vec<Vec<SentenceOccurrence<'_>>> = Vec::new();
    let mut line = 1usize;
    for (base, raw) in specialist_sentence_slices(content) {
        let quote = raw.trim();
        if !quote.is_empty() {
            let leading = raw.len() - raw.trim_start().len();
            let byte_start = base + leading;
            let line_start = line + raw[..leading].bytes().filter(|byte| *byte == b'\n').count();
            let occurrence = SentenceOccurrence {
                quote,
                line_start,
                line_end: line_start + quote.bytes().filter(|byte| *byte == b'\n').count(),
                byte_start,
                byte_end: byte_start + quote.len(),
            };
            let key = quote.to_lowercase();
            if let Some(index) = group_index.get(&key) {
                groups[*index].push(occurrence);
            } else if let Some(previous) = first.get(&key) {
                if groups.len() < 10 {
                    group_index.insert(key, groups.len());
                    groups.push(vec![*previous, occurrence]);
                }
            } else {
                first.insert(key, occurrence);
            }
        }
        line += raw.bytes().filter(|byte| *byte == b'\n').count();
    }
    groups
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
    for group in repeated_sentence_occurrences(content) {
        // The top-level quote is still a real repeated source slice. Other
        // case variants and every multi-line span are individually evidenced.
        let quote = group[1].quote;
        let mut locations = group
            .iter()
            .filter(|item| item.quote == quote)
            .map(|item| item.line_start)
            .collect::<Vec<_>>();
        locations.dedup();
        let mut issue = finding_at(
            quote,
            "repetition",
            "The same sentence appears more than once.",
            locations,
        );
        issue["occurrences"] = json!(
            group
                .iter()
                .map(|item| json!({
                    "quote":item.quote,
                    "line_start":item.line_start,
                    "line_end":item.line_end,
                    "byte_start":item.byte_start,
                    "byte_end":item.byte_end
                }))
                .collect::<Vec<_>>()
        );
        repetitions_found.push(issue);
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
            let locations = character_name_locations(content, name);
            if !locations.is_empty() {
                if chapter < record["first_appearance_chapter"].as_u64().unwrap_or(1) {
                    characters.push(finding_at(name,"character","The character name occurs before the explicitly recorded introduction chapter; check whether this is an intentional reference.",locations.clone()));
                }
                let traits = as_list(&record["traits"])
                    .into_iter()
                    .map(|value| display(&value).to_lowercase())
                    .collect::<Vec<_>>();
                if traits.iter().any(|value| value == "evil")
                    && traits.iter().any(|value| value == "kind")
                {
                    contradictions.push(finding_at(name,"contradiction","The saved traits include both evil and kind; their meaning requires reading the character context.",locations));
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
    let temporal_references = located_temporal_quotes(
        content,
        temporal.find_iter(content).map(|item| (item.start(), item.as_str())),
    )
    .into_iter()
    .map(|(quote, locations)| finding_at(quote, "timeline", "Temporal language must be compared with explicit story chronology; a mention alone is not a contradiction.", locations))
    .collect::<Vec<_>>();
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

// These cues are English lexical matches, not substrings of other words.
// Adjacent Han ideographs still delimit an English word in mixed prose.
fn contains_english_keyword(lower: &str, keyword: &str) -> bool {
    if keyword.is_empty() {
        return false;
    }
    let word_char = |ch: char| {
        (ch.is_alphanumeric() && !is_surface_ideograph(ch))
            || ch == '_'
            || matches!(ch,
                '\u{0300}'..='\u{036f}' | '\u{1ab0}'..='\u{1aff}'
                | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
    };
    lower.match_indices(keyword).any(|(offset, _)| {
        let before = lower[..offset].chars().next_back();
        let after = lower[offset + keyword.len()..].chars().next();
        !before.is_some_and(word_char) && !after.is_some_and(word_char)
    })
}

// A descriptive surface metric, not the persisted Writer Han-count contract.
// Preserve its historical BMP range and recognize the supplemental unified
// and compatibility ideograph blocks (including uncommon names such as 𠮷).
fn is_surface_ideograph(ch: char) -> bool {
    matches!(ch,
        '\u{3400}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{2a6df}'
        | '\u{2a700}'..='\u{2ee5f}'
        | '\u{2f800}'..='\u{2fa1f}'
        | '\u{30000}'..='\u{3347f}')
}

fn tone_surface_units(content: &str) -> (usize, bool) {
    let mut units = 0usize;
    let mut has_ideographs = false;
    let mut in_ascii_word = false;
    for ch in content.chars() {
        if is_surface_ideograph(ch) {
            units += 1;
            has_ideographs = true;
            in_ascii_word = false;
        } else if ch.is_ascii_alphanumeric() {
            if !in_ascii_word {
                units += 1;
                in_ascii_word = true;
            }
        } else {
            in_ascii_word = false;
        }
    }
    (units, has_ideographs)
}

// A delimiter inside quoted prose may leave only a closing quote in the next
// slice. That slice is not a sentence in either surface pacing or voice length.
fn has_spoken_or_narrative_text(part: &str) -> bool {
    part.chars().any(|ch| {
        !ch.is_whitespace()
            && !matches!(
                ch,
                '"' | '\'' | '“' | '”' | '‘' | '’' | '「' | '」' | '『' | '』' | '«' | '»'
            )
    })
}

fn tone_surface_pacing(content: &str, chinese: bool) -> &'static str {
    let sentences = specialist_sentence_slices(content)
        .map(|(_, part)| part)
        .filter(|part| has_spoken_or_narrative_text(part))
        .collect::<Vec<_>>();
    let count = if chinese {
        sentences.iter().map(|part| length(part)).sum::<usize>()
    } else {
        sentences
            .iter()
            .map(|part| part.split_whitespace().count())
            .sum::<usize>()
    };
    let average = count as f64 / sentences.len().max(1) as f64;
    if sentences.is_empty() {
        "moderate"
    } else if average < if chinese { 18.0 } else { 10.0 } {
        "fast"
    } else if average > if chinese { 45.0 } else { 25.0 } {
        "slow"
    } else {
        "moderate"
    }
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
    let (units, chinese) = tone_surface_units(content);
    let mut scores = serde_json::Map::new();
    let mut evidence = vec![];
    let mut dominant = "neutral";
    let mut highest = 0.0f64;
    for (name, words) in keywords {
        let matches = words
            .iter()
            .filter(|word| contains_english_keyword(&lower, word))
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
    let pacing = tone_surface_pacing(content, chinese);
    let intensity =
        scores.values().filter_map(Value::as_f64).sum::<f64>() / scores.len().max(1) as f64;
    Ok(
        json!({"tone":dominant,"confidence":highest,"intensity":intensity,"pacing":pacing,"all_tones":scores,"evidence":evidence,
        "assessment":"lexical_heuristics_only","limitations":"English whole-word and phrase keyword matches and sentence length do not establish emotional or narrative quality; nonmatching languages may have no tone evidence."}),
    )
}

fn character_voice_average_length(dialogues: &[String]) -> f64 {
    let mut sentences = 0usize;
    let mut characters = 0usize;
    for text in dialogues {
        let count = specialist_sentence_slices(text)
            .filter(|(_, part)| has_spoken_or_narrative_text(part))
            .count();
        if count != 0 {
            sentences += count;
            characters += length(text);
        }
    }
    characters as f64 / sentences.max(1) as f64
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
            let average_sentence_length = character_voice_average_length(&dialogues);
            object_result(
                json!({"consistency_score":null,"assessment":"descriptive_only","sentence_length_unit":"non-whitespace characters","dialogue_count":dialogues.len(),"character_name":text(args,"character"),
                "speech_patterns":{"contractions":dialogues.iter().map(|text|contractions.find_iter(text).count()).sum::<usize>(),"exclamations":dialogues.iter().map(|text|text.chars().filter(|ch|matches!(ch,'!'|'！')).count()).sum::<usize>(),"questions":dialogues.iter().map(|text|text.chars().filter(|ch|matches!(ch,'?'|'？')).count()).sum::<usize>(),"average_sentence_length":average_sentence_length},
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specialist_sentence_slices_keep_decimal_and_version_tokens_with_offsets() {
        let content = "读数3.14米。Version 1.2.3 is ready. Next!";
        let sentences = specialist_sentence_slices(content)
            .filter(|(_, text)| !text.trim().is_empty())
            .collect::<Vec<_>>();
        assert_eq!(
            sentences
                .iter()
                .map(|(_, text)| text.trim())
                .collect::<Vec<_>>(),
            vec!["读数3.14米", "Version 1.2.3 is ready", "Next"]
        );
        for (offset, text) in sentences {
            assert_eq!(&content[offset..offset + text.len()], text);
        }
        assert_eq!(
            specialist_sentence_slices("Wait. Really?")
                .map(|(_, part)| part)
                .collect::<Vec<_>>(),
            vec!["Wait", " Really", ""]
        );
        assert_eq!(
            specialist_sentence_slices("At 3. Next.")
                .map(|(_, part)| part)
                .collect::<Vec<_>>(),
            vec!["At 3", " Next", ""]
        );
    }

    #[test]
    fn specialist_numeric_fragments_are_not_repeated_sentences() {
        assert!(repeated_sentence_occurrences("版本1.2.3。版本4.2.5。").is_empty());
        let groups = repeated_sentence_occurrences("读数3.14米。\n读数3.14米。");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0][0].quote, "读数3.14米");
        assert_eq!(groups[0][1].line_start, 2);
    }

    #[test]
    fn voice_length_ignores_punctuation_only_dialogues_and_counts_decimal_sentence_once() {
        assert_eq!(
            character_voice_average_length(&["读数3.14。".to_owned()]),
            7.0
        );
        assert_eq!(
            character_voice_average_length(&["!!!".to_owned(), "。".to_owned()]),
            0.0
        );
        assert_eq!(
            character_voice_average_length(&["Hello.".to_owned(), "!!!".to_owned()]),
            6.0
        );
        assert_eq!(
            character_voice_average_length(&["Hello. Again.".to_owned()]),
            6.0
        );
    }

    #[test]
    fn trailing_quotation_marks_do_not_halve_a_single_dialogue_sentence() {
        for (dialogue, expected) in [("\"Wait!\"", 7.0), ("“等等！”", 5.0), ("«Partez!»", 9.0)]
        {
            assert_eq!(
                character_voice_average_length(&[dialogue.to_owned()]),
                expected
            );
        }
    }

    #[test]
    fn full_sentences_and_emoji_keep_counting_but_quote_only_entries_do_not() {
        assert_eq!(
            character_voice_average_length(&["“Wait!” “Go!”".to_owned()]),
            6.0
        );
        assert_eq!(
            character_voice_average_length(&["「 」".to_owned(), "”".to_owned()]),
            0.0
        );
        assert_eq!(
            character_voice_average_length(&["\"Wait!\" 🙂.".to_owned()]),
            4.5
        );
    }

    // Native specialist integration fixture; not run by the pure harness.
    #[test]
    fn specialist_flow_and_voice_receipts_treat_numeric_dots_as_content() {
        let narrative = "她今天走了3.14公里以后回到车站检查时钟记录。";
        assert_eq!(tone(narrative).unwrap()["pacing"], "moderate");
        let voice = plot(&json!({"action":"check_character_voice","dialogues":["读数3.14。","!!!"],"character":"A"})).unwrap();
        assert_eq!(
            voice["data"]["speech_patterns"]["average_sentence_length"],
            7.0
        );
        assert_eq!(voice["data"]["speech_patterns"]["exclamations"], 3);
        assert_eq!(voice["data"]["consistency_score"], Value::Null);
    }

    #[test]
    fn repeated_sentences_retain_exact_case_and_distinct_original_ranges() {
        let content = "Open the door.\nopen the door。\nOPEN THE DOOR!";
        let groups = repeated_sentence_occurrences(content);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(group.len(), 3);
        assert_eq!(
            group.iter().map(|item| item.quote).collect::<Vec<_>>(),
            vec!["Open the door", "open the door", "OPEN THE DOOR"]
        );
        assert_eq!(
            group
                .iter()
                .map(|item| (item.line_start, item.line_end))
                .collect::<Vec<_>>(),
            vec![(1, 1), (2, 2), (3, 3)]
        );
        for item in group {
            assert_eq!(&content[item.byte_start..item.byte_end], item.quote);
        }
    }

    #[test]
    fn repeated_sentences_retain_multiline_source_evidence_with_crlf() {
        let content = "她说\r\n回家。 Other.\n她说\r\n回家。";
        let groups = repeated_sentence_occurrences(content);
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(
            group
                .iter()
                .map(|item| (item.line_start, item.line_end))
                .collect::<Vec<_>>(),
            vec![(1, 2), (3, 4)]
        );
        for item in group {
            assert_eq!(item.quote, "她说\r\n回家");
            assert_eq!(&content[item.byte_start..item.byte_end], item.quote);
        }
    }

    #[test]
    fn repeated_sentence_limit_keeps_same_line_occurrences_and_late_evidence() {
        let mut content = (0..11)
            .map(|n| format!("Sentence {n}. Sentence {n}."))
            .collect::<Vec<_>>()
            .join("\n");
        content.push_str("\nSentence 0.");
        let groups = repeated_sentence_occurrences(&content);
        assert_eq!(groups.len(), 10);
        assert_eq!(groups[0].len(), 3);
        assert_eq!(
            groups[0]
                .iter()
                .map(|item| item.line_start)
                .collect::<Vec<_>>(),
            vec![1, 1, 12]
        );
        assert_ne!(groups[0][0].byte_start, groups[0][1].byte_start);
        assert!(groups.iter().all(|group| group[0].quote != "Sentence 10"));
    }

    // Native specialist fixture: regex-dependent phrase detection remains
    // separate; sentence occurrences must still cite exact given prose.
    #[test]
    fn consistency_repeated_sentences_expose_exact_multiline_and_case_variants() {
        let content = "Open the door.\nopen the door。\n她说\r\n回家。 Other.\n她说\r\n回家。";
        let result = consistency(
            &json!({"action":"check_repetitions","content":content}),
            Path::new("."),
        )
        .unwrap();
        let repeated = result["data"]["repetitions"].as_array().unwrap();
        let sentence = repeated
            .iter()
            .find(|item| item["quote"] == "open the door")
            .unwrap();
        assert_eq!(sentence["locations"], json!([2]));
        assert_eq!(sentence["occurrences"][0]["quote"], "Open the door");
        assert_eq!(sentence["occurrences"][0]["line_start"], 1);
        assert_eq!(sentence["occurrences"][1]["line_start"], 2);
        let multiline = repeated
            .iter()
            .find(|item| item["quote"] == "她说\r\n回家")
            .unwrap();
        assert_eq!(multiline["locations"], json!([3, 5]));
        assert_eq!(multiline["occurrences"][0]["line_end"], 4);
        assert_eq!(multiline["occurrences"][1]["line_end"], 6);
        assert_eq!(result["data"]["semantic_consistency_verified"], false);
        assert_eq!(result["data"]["source_sha256"], digest(content.as_bytes()));
    }

    #[test]
    fn temporal_cues_do_not_spend_all_slots_on_one_repeated_word() {
        let content = format!("{}\n明天再见。", "今天。".repeat(40));
        let mut matches = content.match_indices("今天").collect::<Vec<_>>();
        matches.extend(content.match_indices("明天"));
        matches.sort_by_key(|(offset, _)| *offset);
        let result = located_temporal_quotes(&content, matches);
        assert_eq!(result, vec![("今天", vec![1]), ("明天", vec![2])]);
    }

    #[test]
    fn temporal_evidence_uses_actual_offsets_case_and_original_lines() {
        let content = "Todayish\r\n她说Today、Today。\r\ntoday\r\nToday";
        let mut matches = content
            .match_indices("Today")
            .filter(|(offset, _)| *offset != 0)
            .collect::<Vec<_>>();
        matches.extend(content.match_indices("today"));
        matches.sort_by_key(|(offset, _)| *offset);
        assert_eq!(
            located_temporal_quotes(content, matches),
            vec![("Today", vec![2, 4]), ("today", vec![3])]
        );
    }

    #[test]
    fn temporal_cue_limit_keeps_existing_locations_for_retained_distinct_words() {
        let words = (0..33).map(|n| format!("cue_{n}")).collect::<Vec<_>>();
        let mut content = words.join("\n");
        content.push_str("\ncue_0");
        let mut offset = 0;
        let matches = content
            .lines()
            .map(|line| {
                let start = offset;
                offset += line.len() + 1;
                (start, line)
            })
            .collect::<Vec<_>>();
        let result = located_temporal_quotes(&content, matches);
        assert_eq!(result.len(), 32);
        assert_eq!(result[0], ("cue_0", vec![1, 34]));
        assert_eq!(result[31], ("cue_31", vec![32]));
        assert!(!result.iter().any(|(quote, _)| *quote == "cue_32"));
    }

    // Full native regex integration fixture, not run by the pure harness.
    #[test]
    fn consistency_timeline_reports_unique_exact_evidence_without_inventing_issues() {
        // The existing temporal regex uses Unicode word boundaries for English.
        let content = format!(
            "{}\n明天再见。\nTodayish\r\n她说 Today。",
            "今天。".repeat(40)
        );
        let result = consistency(
            &json!({"action":"check_timeline","content":content}),
            Path::new("."),
        )
        .unwrap();
        let references = result["data"]["temporal_references"].as_array().unwrap();
        assert_eq!(references.len(), 3);
        assert_eq!(references[0]["quote"], "今天");
        assert_eq!(references[0]["locations"], json!([1]));
        assert_eq!(references[1]["quote"], "明天");
        assert_eq!(references[1]["locations"], json!([2]));
        assert_eq!(references[2]["quote"], "Today");
        assert_eq!(references[2]["locations"], json!([4]));
        assert_eq!(result["data"]["timeline_issues"], json!([]));
        assert_eq!(result["data"]["semantic_consistency_verified"], false);
    }

    #[test]
    fn tone_surface_units_count_supplementary_ideographs_in_mixed_text() {
        assert_eq!(tone_surface_units("ABC123 𠮷﨑🙂再见 DEF_2"), (7, true));
        assert_eq!(tone_surface_units("\u{20000}\u{2f800}\u{30000}"), (3, true));
        assert_eq!(tone_surface_units("Ab12_45 中 文😀!"), (4, true));
        assert_eq!(tone_surface_units("a-b c.123"), (4, false));
        assert_eq!(tone_surface_units("🙂—"), (0, false));
    }

    #[test]
    fn a_closing_quote_is_not_an_extra_sentence_in_narrative_pacing() {
        let prose = "The tide was far out and the last light reached across the wet sand while Mara counted the boats that still lay on their sides beside the pier";
        let han = "远处的提灯在缓慢移动，守夜的人沿河岸走回那条安静的长街".repeat(2);
        for (body, punctuation, chinese) in [(prose, ".", false), (han.as_str(), "。", true)] {
            assert_eq!(
                tone_surface_pacing(&format!("{body}{punctuation}"), chinese),
                "slow"
            );
            for (open, close) in [("“", "”"), ("「", "」"), ("«", "»"), ("\"", "\"")] {
                assert_eq!(
                    tone_surface_pacing(&format!("{open}{body}{punctuation}{close}"), chinese),
                    "slow"
                );
            }
        }
    }

    #[test]
    fn quotation_marks_only_have_no_narrative_pacing_evidence() {
        for chinese in [true, false] {
            assert_eq!(tone_surface_pacing("“？” 「！」", chinese), "moderate");
            assert_eq!(tone_surface_pacing("「」  『』  ”", chinese), "moderate");
        }
        assert_eq!(tone_surface_pacing("“Go!” Then wait.", false), "fast");
        assert_eq!(
            tone_surface_pacing("“读数是 3.14。”再等一会。", true),
            "fast"
        );
    }

    #[test]
    fn tone_pacing_treats_supplementary_ideograph_prose_as_character_based() {
        let text = format!("{}。", "𠮷".repeat(23));
        let (units, chinese) = tone_surface_units(&text);
        assert_eq!((units, chinese), (23, true));
        assert_eq!(tone_surface_pacing(&text, chinese), "moderate");
        assert_eq!(tone_surface_pacing("A short text.", false), "fast");
        assert_eq!(tone_surface_pacing("。", false), "moderate");
    }

    // Full-native receipt fixture, not executed by the pure harness.
    #[test]
    fn tone_receipt_counts_supplementary_ideograph_surface_units_without_claiming_semantics() {
        let prose = format!("{}。", "𠮷".repeat(23));
        let result = tone(&prose).unwrap();
        assert_eq!(result["pacing"], "moderate");
        assert_eq!(result["assessment"], "lexical_heuristics_only");
        let mixed = format!("{} rest", "𠮷".repeat(150));
        let result = tone(&mixed).unwrap();
        let confidence = result["confidence"].as_f64().unwrap();
        assert!((confidence - (100.0 / 151.0)).abs() < 1e-10);
        assert_eq!(result["tone"], "calm");
    }

    #[test]
    fn tone_keywords_do_not_match_substrings_of_other_words() {
        let lower = "forest flight saddle unhappy behold";
        for keyword in ["rest", "light", "sad", "happy", "old"] {
            assert!(!contains_english_keyword(lower, keyword), "{keyword}");
        }
        assert!(!contains_english_keyword("resting", "rest"));
        assert!(!contains_english_keyword("a_light", "light"));
        assert!(!contains_english_keyword("light2", "light"));
    }

    #[test]
    fn tone_keywords_retain_real_english_words_phrases_and_mixed_language() {
        let lower = "她说“Happy!” Then rest, not hiding near the light.".to_lowercase();
        for keyword in ["happy", "rest", "light"] {
            assert!(contains_english_keyword(&lower, keyword), "{keyword}");
        }
        assert!(contains_english_keyword(
            "long ago, it happened",
            "long ago"
        ));
        assert!(contains_english_keyword("old-fashioned", "old"));
        assert!(contains_english_keyword("rest's", "rest"));
        assert!(contains_english_keyword("rest", "rest"));
        assert!(!contains_english_keyword("aslong ago", "long ago"));
        assert!(!contains_english_keyword("", "rest"));
        assert!(!contains_english_keyword("rest", ""));
    }

    #[test]
    fn accented_and_other_unicode_word_neighbors_do_not_invent_english_cues() {
        assert!(!contains_english_keyword("rest\u{e9}", "rest"));
        assert!(!contains_english_keyword("\u{e9}rest", "rest"));
        assert!(!contains_english_keyword("rest\u{0301}", "rest"));
        assert!(!contains_english_keyword("rest\u{0662}", "rest"));
        assert!(!contains_english_keyword("\u{e9}long ago", "long ago"));
    }

    #[test]
    fn genuine_english_cues_survive_punctuation_and_adjacent_han() {
        for prose in [
            "\u{706f}\u{4e0b}rest\u{684c}\u{8fb9}",
            "\u{20000}rest\u{30000}",
            "\u{ab}rest\u{bb}",
            "rest\u{e9}; now rest!",
        ] {
            assert!(contains_english_keyword(prose, "rest"), "{prose}");
        }
    }

    // Full native tone uses the existing regex dependency for units; this
    // fixture is authored but not exercised by the standalone pure harness.
    #[test]
    fn tone_receipt_does_not_invent_keyword_evidence_inside_other_words() {
        let absent = tone("forest flight saddle unhappy behold").unwrap();
        assert_eq!(absent["tone"], "neutral");
        assert!(absent["evidence"].as_array().unwrap().is_empty());
        assert_eq!(absent["confidence"], 0.0);
        let present = tone("她说“HAPPY!” Then rest, not hiding near the light.").unwrap();
        let found = present["evidence"].as_array().unwrap();
        assert!(
            found
                .iter()
                .any(|entry| entry["tone"] == "happy"
                    && entry["matched_keywords"] == json!(["happy"]))
        );
        assert!(
            found.iter().any(
                |entry| entry["tone"] == "calm" && entry["matched_keywords"] == json!(["rest"])
            )
        );
        assert!(found.iter().any(
            |entry| entry["tone"] == "hopeful" && entry["matched_keywords"] == json!(["light"])
        ));
        assert_eq!(present["assessment"], "lexical_heuristics_only");
    }

    #[test]
    fn tone_receipt_omits_english_rest_for_the_french_word_reste() {
        let actual = tone("Il est rest\u{e9}.").unwrap();
        assert_eq!(actual["tone"], "neutral");
        assert!(actual["evidence"].as_array().unwrap().is_empty());
    }
}

#[cfg(test)]
mod character_name_location_tests {
    use super::character_name_locations;

    #[test]
    fn a_longer_english_name_alone_is_not_evidence_of_the_saved_character() {
        let text = "Anne turned. Joanne waited. Annet opened the door.";
        assert!(character_name_locations(text, "Ann").is_empty());
    }

    #[test]
    fn crlf_line_numbers_only_include_exact_case_and_name_occurrences() {
        let text =
            "Anne turned.\r\nAnn called Ann.\r\nAnn_2 left. ANN spoke.\r\nAnn's coat was blue.";
        assert_eq!(character_name_locations(text, "Ann"), [2, 4]);
        let full_name = "Ann Leeman took the north road.\r\nAnn Lee took the south road.";
        assert_eq!(character_name_locations(full_name, "Ann Lee"), [2]);
    }

    #[test]
    fn non_english_names_and_mixed_script_do_not_acquire_new_boundaries() {
        let text = "\u{5c0f}\u{5b89}\u{5a1c}\u{6765}\u{4e86}。\n\u{770b}Ann\u{8fc7}\u{6765}。";
        assert_eq!(character_name_locations(text, "\u{5b89}\u{5a1c}"), [1]);
        assert_eq!(character_name_locations(text, "Ann"), [2]);
        assert_eq!(
            character_name_locations("We met Renée.\nNobody else.", "Renée"),
            [1]
        );
    }
}
