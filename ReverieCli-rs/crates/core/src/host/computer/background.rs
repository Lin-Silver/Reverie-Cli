use super::failure;
use serde_json::Value;

/// Returns true when the run configuration enforces zero-OS-change background computer control.
pub(super) fn policy_active(config: &Value) -> bool {
    config["computer"]["background"] == true
        || config["computer"]["mode"].as_str() == Some("background")
        || config["desktop"]["background"] == true
        || config["desktop"]["mode"].as_str() == Some("background")
        || config["security"]["computer_background_only"] == true
}

/// Returns true when a target window is known to reside on an inactive virtual desktop.
pub(super) fn target_is_inactive_desktop(window: Option<&Value>) -> bool {
    let Some(window) = window else {
        return false;
    };
    if window["desktop_active"] == false
        || window["background"] == true
        || window["cloaked"] == true
    {
        return true;
    }
    #[cfg(windows)]
    if let Some(id) = window["id"].as_str()
        && reverie_platform::desktop::is_window_on_current_desktop(id) == Some(false)
    {
        return true;
    }
    false
}

/// Enforce the zero-OS-change background policy gate.
///
/// When `background_active` is false, existing foreground behavior is preserved untouched.
/// When `background_active` is true, model arguments can never force `physical`, `focus`,
/// global `SendInput`, OLE drag-and-drop, native global shortcuts, or real Windows system IME.
pub(super) fn enforce_policy(name: &str, p: &Value, background_active: bool) -> Option<Value> {
    if !background_active {
        return None;
    }
    let command = name.trim_start_matches("computer_").replace('_', "-");
    if p.get("ime").and_then(Value::as_bool) == Some(true) {
        return Some(denied_action(&command, Denial::SystemIme));
    }
    if p.get("drag_and_drop").and_then(Value::as_bool) == Some(true) {
        return Some(denied_action(&command, Denial::OleDragAndDrop));
    }
    match name {
        "computer_drag" => Some(denied_action(&command, Denial::OleDragAndDrop)),
        "computer_press_key" => Some(denied_action(&command, Denial::NativeGlobalShortcut)),
        "computer_focus" => Some(denied_action(&command, Denial::WindowFocus)),
        "computer_window" if p["action"].as_str() == Some("focus") => {
            Some(denied_action(&command, Denial::WindowFocus))
        }
        "computer_click" if p["physical"] == true || p.get("image_id").is_some() => {
            Some(denied_action(&command, Denial::PhysicalPointerClick))
        }
        "computer_type_text" if p["physical"] == true => {
            Some(denied_action(&command, Denial::PhysicalKeyboardInput))
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Denial {
    PhysicalPointerClick,
    OleDragAndDrop,
    WindowFocus,
    NativeGlobalShortcut,
    PhysicalKeyboardInput,
    SystemIme,
}

fn denied_action(command: &str, denial: Denial) -> Value {
    #[cfg(windows)]
    {
        use reverie_platform::desktop::{BackgroundAction, check_background_action};
        let action = match denial {
            Denial::PhysicalPointerClick => BackgroundAction::PhysicalPointerClick,
            Denial::OleDragAndDrop => BackgroundAction::OleDragAndDrop,
            Denial::WindowFocus => BackgroundAction::WindowFocus,
            Denial::NativeGlobalShortcut => BackgroundAction::NativeGlobalShortcut,
            Denial::PhysicalKeyboardInput => BackgroundAction::PhysicalKeyboardInput,
            Denial::SystemIme => BackgroundAction::SystemImeComposition,
        };
        let err =
            check_background_action(action).expect_err("denied background action must fail closed");
        failure(command, err.code, err.message, err.uncertain)
    }
    #[cfg(not(windows))]
    {
        let message = match denial {
            Denial::PhysicalPointerClick => {
                "Physical pointer clicks and global SendInput fallback are prohibited in zero-OS-change background mode."
            }
            Denial::OleDragAndDrop => {
                "Native pointer drag and OLE drag-and-drop are unsupported in zero-OS-change background mode."
            }
            Denial::WindowFocus => {
                "Focusing a window or control is prohibited in background mode because it may switch the active desktop or steal foreground focus."
            }
            Denial::NativeGlobalShortcut => {
                "Native global shortcuts and keyboard SendInput are unsupported in zero-OS-change background mode."
            }
            Denial::PhysicalKeyboardInput => {
                "Physical keyboard input is prohibited in zero-OS-change background mode; use semantic literal text input instead."
            }
            Denial::SystemIme => {
                "Real Windows system IME composition is unsupported in zero-OS-change background mode."
            }
        };
        failure(command, "BACKGROUND_UNSUPPORTED", message, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn foreground_config_leaves_existing_operations_unblocked() {
        assert!(!policy_active(&json!({})));
        assert!(enforce_policy("computer_drag", &json!({}), false).is_none());
        assert!(enforce_policy("computer_press_key", &json!({"key":"Ctrl+S"}), false).is_none());
        assert!(enforce_policy("computer_focus", &json!({"ref":"@e1"}), false).is_none());
        assert!(
            enforce_policy(
                "computer_type_text",
                &json!({"ref":"@e1","text":"hi","physical":true}),
                false
            )
            .is_none()
        );
    }

    #[test]
    fn background_policy_config_detection_handles_supported_keys() {
        for cfg in [
            json!({"computer":{"background":true}}),
            json!({"computer":{"mode":"background"}}),
            json!({"desktop":{"background":true}}),
            json!({"desktop":{"mode":"background"}}),
            json!({"security":{"computer_background_only":true}}),
        ] {
            assert!(policy_active(&cfg), "{cfg}");
        }
        assert!(!policy_active(&json!({"computer":{"mode":"foreground"}})));
    }

    #[test]
    fn background_policy_refuses_physical_focus_shortcuts_ole_and_ime() {
        let denied_cases = [
            (
                "computer_drag",
                json!({"from_image_id":"img-1","from_x":1,"from_y":1,"to_image_id":"img-1","to_x":2,"to_y":2}),
            ),
            (
                "computer_press_key",
                json!({"window_id":"w-1","key":"Ctrl+S"}),
            ),
            ("computer_focus", json!({"ref":"@e1"})),
            (
                "computer_window",
                json!({"window_id":"w-1","action":"focus"}),
            ),
            (
                "computer_click",
                json!({"image_id":"img-1","x":10,"y":20,"physical":true}),
            ),
            (
                "computer_type_text",
                json!({"ref":"@e1","text":"abc","physical":true}),
            ),
            (
                "computer_type_text",
                json!({"ref":"@e1","text":"中文","ime":true}),
            ),
            ("computer_click", json!({"ref":"@e1","drag_and_drop":true})),
        ];
        for (name, args) in denied_cases {
            let reply = enforce_policy(name, &args, true)
                .unwrap_or_else(|| panic!("{name} with {args} must be refused"));
            assert_eq!(reply["ok"], false, "{name}");
            assert_eq!(reply["error"]["code"], "BACKGROUND_UNSUPPORTED", "{name}");
            assert_eq!(reply["error"]["disposition"]["delivery"], "not_delivered");
            assert_eq!(reply["error"]["disposition"]["retry"], "safe");
        }
    }

    #[test]
    fn background_policy_allows_semantic_and_virtual_desktop_operations() {
        let allowed_cases = [
            ("computer_status", json!({})),
            ("computer_create_desktop", json!({})),
            ("computer_click", json!({"ref":"@e1"})),
            ("computer_type_text", json!({"ref":"@e1","text":"literal"})),
            ("computer_set_value", json!({"ref":"@e1","value":"v"})),
            (
                "computer_window",
                json!({"window_id":"w-1","action":"resize","width":800,"height":600}),
            ),
            ("computer_screenshot", json!({"window_id":"w-1"})),
        ];
        for (name, args) in allowed_cases {
            assert!(
                enforce_policy(name, &args, true).is_none(),
                "{name} with {args} should be allowed"
            );
        }
    }

    #[test]
    fn inactive_desktop_metadata_activates_background_gate() {
        assert!(!target_is_inactive_desktop(None));
        assert!(!target_is_inactive_desktop(Some(
            &json!({"desktop_active":true})
        )));
        assert!(target_is_inactive_desktop(Some(
            &json!({"desktop_active":false})
        )));
        assert!(target_is_inactive_desktop(Some(
            &json!({"background":true})
        )));
        assert!(target_is_inactive_desktop(Some(&json!({"cloaked":true}))));
    }
}
