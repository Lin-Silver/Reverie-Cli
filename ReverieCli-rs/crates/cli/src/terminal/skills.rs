use super::{Result, Tui};
use serde_json::json;

fn skill_text_page(
    body: &str,
    complete: Option<bool>,
    offset: Option<u64>,
    total: Option<u64>,
) -> String {
    if body.is_empty() {
        return match (complete, offset, total) {
            (Some(true), Some(0), Some(0)) => "The selected text is empty.".into(),
            (Some(true), Some(offset), Some(total)) if offset == total => {
                format!("End of text at body-offset {offset}.")
            }
            (Some(true), Some(offset), Some(total)) if offset > total => {
                format!("Body-offset {offset} is beyond the end of the text ({total} characters).")
            }
            _ => "No text was returned for this page.".into(),
        };
    }
    body.chars()
        .map(|ch| {
            if ch.is_control() && !matches!(ch, '\n' | '\r' | '\t') {
                ch.escape_default().to_string()
            } else {
                ch.to_string()
            }
        })
        .collect::<String>()
}

impl Tui {
    pub(super) async fn skills_command(&mut self, args: &[String]) -> Result<()> {
        let operation = args.first().map(String::as_str).unwrap_or("list");
        let direct_pin = !matches!(
            operation,
            "list"
                | "refresh"
                | "pin"
                | "use"
                | "unpin"
                | "remove"
                | "clear"
                | "search"
                | "inspect"
                | "resource"
                | "help"
        );
        let operation = match operation {
            "use" => "pin",
            "remove" => "unpin",
            _ if direct_pin => "pin",
            other => other,
        };
        let data = match operation {
            "list" | "refresh" => {
                let action = if operation == "refresh" {
                    "refreshSkills"
                } else {
                    "listSkills"
                };
                let response = self
                    .request(action, json!({"sessionId":self.session}))
                    .await?;
                let state = &response["skills"];
                let mut lines = vec![format!(
                    "Skills: {} · invalid {} · shadowed {} · pins {}/{}",
                    state["count"],
                    state["invalid_count"],
                    state["shadowed_count"],
                    state["pinned"]["names"].as_array().map_or(0, Vec::len),
                    state["pinned"]["max"]
                )];
                for record in state["records"].as_array().into_iter().flatten() {
                    lines.push(format!(
                        "{}{}{} · {}\n  {}",
                        record["name"].as_str().unwrap_or_default(),
                        if record["pinned"] == true {
                            " [pinned]"
                        } else {
                            ""
                        },
                        if record["shadowed"] == true {
                            " [shadowed]"
                        } else {
                            ""
                        },
                        record["scope"].as_str().unwrap_or_default(),
                        record["summary"].as_str().unwrap_or_default()
                    ));
                }
                for issue in state["errors"].as_array().into_iter().flatten() {
                    lines.push(format!(
                        "Invalid {}: {}",
                        issue["path"].as_str().unwrap_or_default(),
                        issue["message"].as_str().unwrap_or_default()
                    ));
                }
                for name in state["pinned"]["unresolved"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    lines.push(format!(
                        "Unavailable pinned skill: {}",
                        name.as_str().unwrap_or_default()
                    ));
                }
                self.screen.print(&lines.join("\n"))?;
                return Ok(());
            }
            "pin" | "unpin" | "clear" => {
                let name = args
                    .iter()
                    .skip(if direct_pin { 0 } else { 1 })
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ");
                if operation != "clear" && name.is_empty() {
                    return Err("Supply a skill name.".into());
                }
                let action = match operation {
                    "pin" => "pinSkill",
                    "unpin" => "unpinSkill",
                    _ => "clearPinnedSkills",
                };
                let result = self
                    .request(action, json!({"sessionId":self.session,"skill":name}))
                    .await?;
                self.screen.print(&format!(
                    "Skill {}: {}",
                    result["status"].as_str().unwrap_or_default(),
                    result["name"].as_str().unwrap_or_default()
                ))?;
                self.refresh().await?;
                return Ok(());
            }
            "search" => {
                let query = args.iter().skip(1).cloned().collect::<Vec<_>>().join(" ");
                if query.is_empty() {
                    return Err("Use /skills search <keywords>.".into());
                }
                json!({"operation":"search","query":query,"force_refresh":true})
            }
            "inspect" | "resource" => {
                let name = args.get(1).ok_or("Supply a skill name.")?;
                let resource = operation == "resource";
                let offset = args
                    .get(if resource { 3 } else { 2 })
                    .map(|text| text.parse::<usize>())
                    .transpose()?;
                let mut request = json!({"operation":if resource {"read_resource"}else{"inspect"},"skill_name":name,"body_offset":offset,"force_refresh":true});
                if resource {
                    request["resource_path"] =
                        json!(args.get(2).ok_or("Supply a skill-relative text path.")?);
                }
                request
            }
            "help" => {
                self.screen.print("/skills list · refresh · search <keywords>\n/skills inspect <name> [body-offset]\n/skills resource <name> <relative-path> [body-offset]\n/skills pin <name> · unpin <name> · clear\nPins belong to the current conversation. Read every chunk before using a skill.")?;
                return Ok(());
            }
            _ => return Err("Unknown skills command. Use /skills help.".into()),
        };
        let mut data = data;
        data["sessionId"] = json!(self.session);
        let response = self.request("lookupSkill", data).await?;
        let result = &response["data"];
        if let Some(body) = result["body"].as_str() {
            let visible = skill_text_page(
                body,
                result["complete"].as_bool(),
                result["body_offset"].as_u64(),
                result["total_body_chars"].as_u64(),
            );
            self.screen.print(&visible)?;
            if result["complete"] == false {
                self.screen.print(&format!(
                    "More text remains. Continue with body-offset {}.",
                    result["next_body_offset"]
                ))?;
            }
        } else {
            self.screen.print(&serde_json::to_string_pretty(result)?)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod skill_text_page_tests {
    use super::skill_text_page;

    #[test]
    fn empty_text_at_a_known_end_is_distinct_from_an_offset_beyond_it() {
        assert_eq!(
            skill_text_page("", Some(true), Some(3), Some(3)),
            "End of text at body-offset 3."
        );
        assert_eq!(
            skill_text_page("", Some(true), Some(4), Some(3)),
            "Body-offset 4 is beyond the end of the text (3 characters)."
        );
    }

    #[test]
    fn genuinely_empty_source_is_distinct_from_unknown_receipt_coverage() {
        assert_eq!(
            skill_text_page("", Some(true), Some(0), Some(0)),
            "The selected text is empty."
        );
        for (complete, offset, total) in [
            (None, None, None),
            (Some(false), Some(0), Some(9)),
            (Some(true), Some(1), Some(9)),
        ] {
            assert_eq!(
                skill_text_page("", complete, offset, total),
                "No text was returned for this page."
            );
        }
    }

    #[test]
    fn nonempty_text_and_existing_control_character_escaping_are_unchanged() {
        assert_eq!(
            skill_text_page("甲😀z", Some(true), Some(0), Some(3)),
            "甲😀z"
        );
        assert_eq!(skill_text_page(" \t\r\n", None, None, None), " \t\r\n");
        assert_eq!(skill_text_page("a\u{1}b", None, None, None), "a\\u{1}b");
    }
}
