//! Textual presentation of an already received Context search result.
//! Never reads a workspace, queries an index, or changes the result.
use serde_json::{Map, Value, json};

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.trim().is_empty())
}

pub(super) fn format_search_results(fields: &Map<String, Value>) -> Vec<String> {
    let retrieval = fields.get("retrieval").unwrap_or(&Value::Null);
    let strategy = match nonempty(&retrieval["strategy"]) {
        Some(known @ ("basic" | "hybrid")) => known.to_owned(),
        Some(other) => format!("reported {}", json!(other)),
        None => "unconfirmed".into(),
    };
    let mut output = vec![format!("Retrieval: {strategy}")];
    if strategy == "hybrid" {
        // Use this retrieval's receipt, never a later semantic inventory.
        let manifest = nonempty(&retrieval["manifest_sha256"]).filter(|digest| {
            digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        output.push(format!(
            "Semantic resource manifest SHA-256: {}",
            manifest.unwrap_or("unconfirmed")
        ));
    }
    if let Some(reason) = nonempty(&retrieval["semantic_unavailable"]) {
        // Metadata is quoted so an unexpected label cannot mimic another field.
        output.push(format!("Semantic retrieval note: {}", json!(reason)));
    }
    let Some(results) = fields.get("results").and_then(Value::as_array) else {
        output.push("Evidence list unavailable; search results could not be confirmed.".into());
        if let Some(value) = fields.get("results") {
            output.push(format!("Reported evidence list: {value}"));
        }
        return output;
    };
    if results.is_empty() {
        output.push("No workspace evidence was returned.".into());
        return output;
    }

    let native = fields
        .get("context_engine")
        .and_then(|v| v["backend"].as_str())
        == Some("rust");
    let mut omitted = 0;
    for hit in results {
        // Unlike other labels, a source path may legitimately consist of whitespace.
        let (Some(path), Some(content)) = (
            hit["file_path"].as_str().filter(|path| !path.is_empty()),
            hit["content"].as_str(),
        ) else {
            omitted += 1;
            continue;
        };
        let range = hit["start_line"]
            .as_u64()
            .zip(hit["end_line"].as_u64())
            .filter(|&(start, end)| start > 0 && end >= start && u32::try_from(end).is_ok());
        // The terminal expands tabs and filters controls. Escape an unusual path
        // before that presentation step, without changing its reported identity.
        let mut row = if path.trim() != path || path.chars().any(char::is_control) {
            let lines = range
                .map(|(start, end)| format!("{start}-{end}"))
                .unwrap_or_else(|| "unconfirmed".into());
            format!("Source path (escaped): {path:?}\nSource lines: {lines}")
        } else if let Some((start, end)) = range {
            format!("{path}:{start}-{end}")
        } else {
            format!("{path}\nSource lines: unconfirmed")
        };
        if native && let Some((start, end)) = range {
            // Native evidence is a closed interval joined with LF. The final
            // empty field represents a blank source line, not a terminator.
            let reported_lines = end - start + 1;
            let received_lines = content.bytes().filter(|&byte| byte == b'\n').count() as u64 + 1;
            if reported_lines != received_lines {
                row.push_str(&format!(
                    "\nSource line span unconfirmed: reported {reported_lines} {}, received {received_lines}.",
                    if reported_lines == 1 { "line" } else { "lines" }
                ));
            }
            if reported_lines > 72 {
                row.push_str("\nSource line span unconfirmed: exceeds the 72-line native limit.");
            }
        }
        let revision = hit["revision"]
            .as_u64()
            .map(|n| n.to_string())
            .unwrap_or_else(|| "unconfirmed".into());
        row.push_str(&format!(
            "\n{}: {revision}",
            if native {
                "Index revision"
            } else {
                "Reported revision"
            }
        ));
        let digest = nonempty(&hit["content_hash"]);
        if native {
            let sha = digest.filter(|value| {
                value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
            row.push_str(&format!("\nFile SHA-256: {}", sha.unwrap_or("unconfirmed")));
        } else if let Some(digest) = digest {
            row.push_str(&format!("\nReported file digest: {}", json!(digest)));
        } else {
            row.push_str("\nReported file digest: unconfirmed");
        }
        let reported = hit["sources"].as_array();
        let labels: Vec<_> = reported
            .into_iter()
            .flatten()
            .filter_map(nonempty)
            .collect();
        if labels.is_empty() {
            row.push_str("\nSources: unconfirmed");
        } else {
            let incomplete = reported.is_some_and(|all| all.len() != labels.len());
            row.push_str(&format!(
                "\nSources: {}{}",
                json!(labels),
                if incomplete { " (incomplete)" } else { "" }
            ));
        }
        if let Some(symbol) = nonempty(&hit["symbol"]) {
            row.push_str(&format!("\nIndexed symbol or section: {}", json!(symbol)));
        }
        row.push('\n');
        row.push_str(content);
        output.push(row);
    }
    if omitted > 0 {
        if omitted == 1 {
            output.push("1 incomplete evidence entry was omitted.".into());
        } else {
            output.push(format!(
                "{omitted} incomplete evidence entries were omitted."
            ));
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_reported_span_conflict_preserves_the_reported_coordinates_and_text() {
        let digest = "a".repeat(64);
        let fields = json!({"context_engine":{"backend":"rust"},"results":[
            {"file_path":"guide.md","start_line":4,"end_line":7,"content":"first\nsecond",
             "revision":5,"content_hash":digest},
            {"file_path":"guide.md","start_line":8,"end_line":8,"content":"third\n",
             "revision":5,"content_hash":digest},
        ]});
        let output = format_search_results(fields.as_object().unwrap());
        for (index, prefix, note, body) in [
            (
                1,
                "guide.md:4-7\n",
                "Source line span unconfirmed: reported 4 lines, received 2.",
                "first\nsecond",
            ),
            (
                2,
                "guide.md:8-8\n",
                "Source line span unconfirmed: reported 1 line, received 2.",
                "third\n",
            ),
        ] {
            assert!(output[index].starts_with(prefix));
            assert!(output[index].contains(note));
            assert!(output[index].contains(&format!("File SHA-256: {digest}")));
            assert!(output[index].contains("Index revision: 5"));
            assert!(output[index].ends_with(&format!("\n{body}")));
        }
    }

    #[test]
    fn native_closed_line_join_preserves_final_blank_and_checks_72_line_limit_only_for_native() {
        let long = (0..73).map(|_| "line").collect::<Vec<_>>().join("\n");
        let max = (0..72).map(|_| "line").collect::<Vec<_>>().join("\n");
        for (backend, end, content, exceeds) in [
            ("rust", 1, "", false),
            ("rust", 2, "one\n", false),
            ("rust", 3, "one\n\n", false),
            ("rust", 72, max.as_str(), false),
            ("rust", 73, long.as_str(), true),
            ("legacy", 73, "excerpt", false),
        ] {
            let fields = json!({"context_engine":{"backend":backend},"results":[
                {"file_path":"guide.md","start_line":1,"end_line":end,"content":content},
            ]});
            let output = format_search_results(fields.as_object().unwrap());
            assert!(output[1].starts_with(&format!("guide.md:1-{end}\n")));
            assert!(!output[1].contains("Source line span unconfirmed: reported"));
            assert_eq!(
                output[1]
                    .contains("Source line span unconfirmed: exceeds the 72-line native limit."),
                exceeds
            );
            assert!(output[1].ends_with(&format!("\n{content}")));
        }
    }

    #[test]
    fn unusual_source_path_keeps_visible_identity_and_separate_line_range() {
        for (path, label) in [
            (
                "notes\t2026.md",
                r#"Source path (escaped): "notes\t2026.md""#,
            ),
            (
                "notes\n2026.md",
                r#"Source path (escaped): "notes\n2026.md""#,
            ),
            (" notes.md ", r#"Source path (escaped): " notes.md ""#),
            (" ", r#"Source path (escaped): " ""#),
            (
                "notes\u{85}2026.md",
                r#"Source path (escaped): "notes\u{85}2026.md""#,
            ),
        ] {
            for (start, end, range) in [(2, 3, "2-3"), (0, 3, "unconfirmed")] {
                let fields = json!({"results":[{"file_path":path,"start_line":start,"end_line":end,
                    "content":"first\nsecond"}]});
                let output = format_search_results(fields.as_object().unwrap());
                assert!(
                    output[1].starts_with(&format!("{label}\nSource lines: {range}\n")),
                    "unexpected source presentation: {:?}",
                    output[1]
                );
                assert!(output[1].ends_with("\nfirst\nsecond"));
            }
        }
    }

    #[test]
    fn plain_unicode_and_windows_paths_keep_the_existing_citation_format() {
        for path in [
            "guide/\u{8d44}\u{6599}.md",
            r"D:\Notes\draft.md",
            "chapter 2.md",
        ] {
            let fields = json!({"results":[{"file_path":path,"start_line":2,"end_line":3,
                "content":"first\nsecond"}]});
            let output = format_search_results(fields.as_object().unwrap());
            assert!(output[1].starts_with(&format!("{path}:2-3\n")));
            assert!(output[1].ends_with("\nfirst\nsecond"));
        }
    }

    #[test]
    fn retains_each_native_citation_identity_and_original_text() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let fields = json!({"retrieval":{"strategy":"hybrid"},"context_engine":{"backend":"rust"},
          "results":[{"file_path":"\u{8d44}\u{6599}/guide.md","start_line":4,"end_line":5,"content":"first\nsecond",
                "revision":7,"content_hash":a,"sources":["lexical","semantic"],"symbol":"guide.Route"},
            {"file_path":"\u{8d44}\u{6599}/guide.md","start_line":10,"end_line":10,"content":"next row",
                "revision":8,"content_hash":b,"sources":["lexical"]}]});
        let output = format_search_results(fields.as_object().unwrap());
        assert_eq!(output[0], "Retrieval: hybrid");
        assert_eq!(output[1], "Semantic resource manifest SHA-256: unconfirmed");
        assert!(output[2].starts_with("\u{8d44}\u{6599}/guide.md:4-5\n"));
        assert!(output[2].contains("Index revision: 7"));
        assert!(output[2].contains(&format!("File SHA-256: {a}")));
        assert!(output[2].contains(r#"Sources: ["lexical","semantic"]"#));
        assert!(output[2].contains(r#"Indexed symbol or section: "guide.Route""#));
        assert!(output[2].ends_with("\nfirst\nsecond"));
        assert!(output[3].starts_with("\u{8d44}\u{6599}/guide.md:10-10\n"));
        assert!(output[3].contains("Index revision: 8") && output[3].contains(&b));
        assert!(!output[3].contains(&a) && !output[3].contains("guide.Route"));
        assert!(output[3].ends_with("\nnext row"));
    }

    #[test]
    fn empty_or_invalid_result_and_missing_strategy_do_not_claim_basic_or_no_matches() {
        let empty = json!({"results":[]});
        let output = format_search_results(empty.as_object().unwrap());
        assert_eq!(
            output,
            [
                "Retrieval: unconfirmed",
                "No workspace evidence was returned."
            ]
        );
        let broken = json!({"results":null});
        let output = format_search_results(broken.as_object().unwrap());
        assert_eq!(output[0], "Retrieval: unconfirmed");
        assert!(output[1].contains("Evidence list unavailable"));
        assert!(
            !output
                .iter()
                .any(|row| row.contains("No workspace evidence was returned."))
        );
        let missing = json!({});
        assert!(
            format_search_results(missing.as_object().unwrap())[1]
                .contains("Evidence list unavailable")
        );
    }

    #[test]
    fn malformed_metadata_is_unconfirmed_without_discarding_valid_text() {
        let fields = json!({"retrieval":{"strategy":"basic","semantic_unavailable":"resource_or_index_missing"},
            "context_engine":{"backend":"rust"},"results":[null,{"file_path":"", "content":"bad"},
              {"file_path":"notes.md","start_line":0,"end_line":8,"content":"Kept text",
               "revision":"7","content_hash":"short","sources":["lexical",null,""]}]});
        let output = format_search_results(fields.as_object().unwrap());
        assert_eq!(output[0], "Retrieval: basic");
        assert!(output[1].contains("resource_or_index_missing"));
        assert!(output[2].starts_with("notes.md\n"));
        assert!(output[2].contains("Source lines: unconfirmed"));
        assert!(output[2].contains("Index revision: unconfirmed"));
        assert!(output[2].contains("File SHA-256: unconfirmed"));
        assert!(output[2].contains(r#"Sources: ["lexical"] (incomplete)"#));
        assert!(output[2].ends_with("\nKept text"));
        assert!(output[3].contains("2 incomplete evidence entries were omitted."));
    }

    #[test]
    fn legacy_identity_is_reported_without_being_promoted_to_native_sha() {
        let fields = json!({"retrieval":{"strategy":"basic"},"context_engine":{"backend":"legacy"},
            "results":[{"file_path":"old.md","start_line":1,"end_line":2,"content":"old excerpt",
              "revision":3,"content_hash":"legacy digest","sources":["legacy"]}]});
        let output = format_search_results(fields.as_object().unwrap());
        assert!(output[1].contains("Reported revision: 3"));
        assert!(output[1].contains(r#"Reported file digest: "legacy digest""#));
        assert!(!output[1].contains("File SHA-256"));
        assert!(output[1].ends_with("\nold excerpt"));
    }

    #[test]
    fn hybrid_manifest_uses_the_actual_receipt_not_current_inventory() {
        let used = "c".repeat(64);
        let current = "D".repeat(64);
        for receipt in [json!(used), json!(null), json!("not-a-sha")] {
            let fields = json!({
                "retrieval": {"strategy":"hybrid", "manifest_sha256":receipt},
                "context_engine":{"backend":"rust","semantic":{"active":{"manifest_sha256":current}}},
                "results":[]
            });
            let output = format_search_results(fields.as_object().unwrap());
            let expected = if receipt == json!(used) {
                format!("Semantic resource manifest SHA-256: {used}")
            } else {
                "Semantic resource manifest SHA-256: unconfirmed".into()
            };
            assert_eq!(output[1], expected);
            assert_eq!(output[2], "No workspace evidence was returned.");
            assert!(!output.iter().any(|line| line.contains(&current)));
        }
        let fields = json!({"retrieval":{"strategy":"basic","manifest_sha256":current},
            "context_engine":{"semantic":{"active":{"manifest_sha256":current}}},"results":[]});
        let output = format_search_results(fields.as_object().unwrap());
        assert_eq!(
            output,
            ["Retrieval: basic", "No workspace evidence was returned."]
        );
    }
}
