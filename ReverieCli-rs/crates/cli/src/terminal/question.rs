use super::Panel;
use reverie_core::Result;
use serde_json::{Value, json};

pub(super) fn response(panel: &Panel, text: &str, cancelled: bool) -> Result<Value> {
    let mut payload = json!({"questionId":panel.source["question_id"],"runId":panel.source["run_id"],"sessionId":panel.source["session_id"],"projectRoot":panel.source["project_root"]});
    if cancelled {
        payload["cancelled"] = json!(true);
        return Ok(payload);
    }
    let custom = panel.selected == panel.options.len() - 1;
    let answer = if custom {
        text.to_owned()
    } else if panel.multiple {
        panel
            .options
            .iter()
            .enumerate()
            .filter(|(index, _)| panel.checked.contains(index))
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        panel.options[panel.selected].clone()
    };
    if answer.trim().is_empty() {
        return Err("Select an option explicitly or write an answer before submitting.".into());
    }
    payload["answer"] = json!(answer);
    if !custom
        && !panel.multiple
        && let Some(id) = panel.source["option_ids"][panel.selected].as_str()
    {
        payload["selectedOptionId"] = json!(id);
    }
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{PanelKind, input::Input};
    use std::collections::HashSet;

    fn panel() -> Panel {
        Panel {
            title: "Confirm".into(),
            options: vec![
                "Apply".into(),
                "Decline".into(),
                "Write a custom answer".into(),
            ],
            selected: 2,
            multiple: false,
            checked: HashSet::new(),
            kind: PanelKind::Question,
            source: json!({"question_id":"q","run_id":"r","session_id":"s","project_root":"project","option_ids":["apply","decline"]}),
            draft: Input::default(),
        }
    }
    #[test]
    fn empty_default_and_matching_custom_text_cannot_authorize() {
        let panel = panel();
        assert!(response(&panel, "", false).is_err());
        let custom = response(&panel, "Apply", false).unwrap();
        assert_eq!(custom["answer"], "Apply");
        assert!(custom.get("selectedOptionId").is_none());
        let cancelled = response(&panel, "Apply", true).unwrap();
        assert_eq!(cancelled["cancelled"], true);
        assert!(cancelled.get("answer").is_none());
        assert!(cancelled.get("selectedOptionId").is_none());
    }
    #[test]
    fn explicit_option_keeps_the_exact_id_label_and_run_owner() {
        let mut panel = panel();
        panel.selected = 0;
        assert_eq!(
            response(&panel, "ignored draft", false).unwrap(),
            json!({"questionId":"q","runId":"r","sessionId":"s","projectRoot":"project","answer":"Apply","selectedOptionId":"apply"})
        );
        panel.source.as_object_mut().unwrap().remove("option_ids");
        assert!(
            response(&panel, "", false)
                .unwrap()
                .get("selectedOptionId")
                .is_none()
        );
        panel.multiple = true;
        panel.checked = HashSet::from([0, 1]);
        assert_eq!(
            response(&panel, "", false).unwrap()["answer"],
            "Apply\nDecline"
        );
    }
}
