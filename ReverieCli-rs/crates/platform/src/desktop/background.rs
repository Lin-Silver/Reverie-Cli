//! Pure safety gates shared by a future non-active-desktop backend.
//!
//! This module does not send input or enumerate Windows virtual desktops. A caller must
//! supply identities from a trusted native backend and re-read them immediately before
//! dispatch. Missing or changed identity is a refusal, never a foreground-input fallback.
use super::{Failure, refused};
use std::sync::atomic::{AtomicBool, Ordering};

/// Hard maximum number of Shell virtual desktops allowed across the current session.
pub const MAX_VIRTUAL_DESKTOPS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundAction {
    SemanticRead,
    SemanticControl,
    SemanticLiteralText,
    WindowGeometry,
    CreateVirtualDesktop,
    PhysicalPointerClick,
    OleDragAndDrop,
    WindowFocus,
    NativeGlobalShortcut,
    PhysicalKeyboardInput,
    SystemImeComposition,
}

/// Zero-OS-change background control policy gate.
///
/// Never allows physical pointer input, foreground focus steals, global shortcuts,
/// OLE drag-and-drop, or real Windows system IME composition in background mode.
pub fn check_background_action(action: BackgroundAction) -> Result<(), Failure> {
    match action {
        BackgroundAction::SemanticRead
        | BackgroundAction::SemanticControl
        | BackgroundAction::SemanticLiteralText
        | BackgroundAction::WindowGeometry
        | BackgroundAction::CreateVirtualDesktop => Ok(()),
        BackgroundAction::PhysicalPointerClick => Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Physical pointer clicks and global SendInput fallback are prohibited in zero-OS-change background mode.",
        )),
        BackgroundAction::OleDragAndDrop => Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Native pointer drag and OLE drag-and-drop are unsupported in zero-OS-change background mode.",
        )),
        BackgroundAction::WindowFocus => Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Focusing a window or control is prohibited in background mode because it may switch the active desktop or steal foreground focus.",
        )),
        BackgroundAction::NativeGlobalShortcut => Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Native global shortcuts and keyboard SendInput are unsupported in zero-OS-change background mode.",
        )),
        BackgroundAction::PhysicalKeyboardInput => Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Physical keyboard input is prohibited in zero-OS-change background mode; use semantic literal text input instead.",
        )),
        BackgroundAction::SystemImeComposition => Err(refused(
            "BACKGROUND_UNSUPPORTED",
            "Real Windows system IME composition is unsupported in zero-OS-change background mode.",
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundTarget {
    pub session_id: String,
    pub desktop_id: String,
    pub window_id: usize,
    pub process_id: u32,
    pub process_instance: String,
    pub window_instance: String,
}

impl BackgroundTarget {
    pub fn is_complete(&self) -> bool {
        !self.session_id.is_empty()
            && !self.desktop_id.is_empty()
            && self.window_id != 0
            && self.process_id != 0
            && !self.process_instance.is_empty()
            && !self.window_instance.is_empty()
    }

    /// Exact identity equality is required after an observation or approval boundary.
    pub fn still_matches(&self, current: &Self) -> bool {
        self.is_complete() && current.is_complete() && self == current
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundFrame {
    pub target: BackgroundTarget,
    pub frame_generation: u64,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
}

impl BackgroundFrame {
    pub fn is_current(&self, target: &BackgroundTarget, frame_generation: u64) -> bool {
        self.target.still_matches(target)
            && self.frame_generation == frame_generation
            && self.width > 0
            && self.height > 0
            && self.dpi > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopInventory {
    pub count: Option<u32>,
    pub active_desktop_known: bool,
}

impl DesktopInventory {
    /// Fail closed when enumeration is unknown or the five-desktop cap is reached.
    pub fn may_create(&self) -> bool {
        self.active_desktop_known && self.count.is_some_and(|count| count < MAX_VIRTUAL_DESKTOPS)
    }
}

/// Process-local winner gate. A real create operation must additionally hold the
/// existing cross-process Windows desktop mutex and re-enumerate under that mutex.
pub struct DesktopCreateGate {
    busy: AtomicBool,
}

impl DesktopCreateGate {
    pub const fn new() -> Self {
        Self {
            busy: AtomicBool::new(false),
        }
    }

    pub fn try_acquire(&self, inventory: DesktopInventory) -> Option<DesktopCreatePermit<'_>> {
        if !inventory.may_create()
            || self
                .busy
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return None;
        }
        Some(DesktopCreatePermit { gate: self })
    }
}

impl Default for DesktopCreateGate {
    fn default() -> Self {
        Self::new()
    }
}

pub struct DesktopCreatePermit<'a> {
    gate: &'a DesktopCreateGate,
}

impl Drop for DesktopCreatePermit<'_> {
    fn drop(&mut self) {
        self.gate.busy.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn target() -> BackgroundTarget {
        BackgroundTarget {
            session_id: "session-fixture".into(),
            desktop_id: "desktop-fixture-2".into(),
            window_id: 42,
            process_id: 71,
            process_instance: "process-start-fixture".into(),
            window_instance: "window-incarnation-fixture".into(),
        }
    }

    #[test]
    fn target_identity_rejects_missing_or_recreated_owners() {
        let captured = target();
        assert!(captured.still_matches(&captured));
        let mut replacement = captured.clone();
        replacement.process_instance = "replacement-process".into();
        assert!(!captured.still_matches(&replacement));
        let mut moved = captured.clone();
        moved.desktop_id = "desktop-fixture-1".into();
        assert!(!captured.still_matches(&moved));
        let mut incomplete = captured.clone();
        incomplete.session_id.clear();
        assert!(!captured.still_matches(&incomplete));
    }

    #[test]
    fn frame_token_rejects_rebuild_and_geometry_changes() {
        let frame = BackgroundFrame {
            target: target(),
            frame_generation: 9,
            width: 800,
            height: 600,
            dpi: 144,
        };
        assert!(frame.is_current(&target(), 9));
        assert!(!frame.is_current(&target(), 10));
        let mut rebuilt = target();
        rebuilt.window_instance = "new-window-incarnation".into();
        assert!(!frame.is_current(&rebuilt, 9));
        let mut invalid = frame.clone();
        invalid.width = 0;
        assert!(!invalid.is_current(&target(), 9));
    }

    #[test]
    fn unknown_or_full_inventory_denies_creation_and_four_to_five_is_allowed() {
        for inventory in [
            DesktopInventory {
                count: None,
                active_desktop_known: true,
            },
            DesktopInventory {
                count: Some(5),
                active_desktop_known: true,
            },
            DesktopInventory {
                count: Some(4),
                active_desktop_known: false,
            },
        ] {
            assert!(!inventory.may_create());
        }
        assert!(
            DesktopInventory {
                count: Some(4),
                active_desktop_known: true,
            }
            .may_create()
        );
    }

    #[test]
    fn create_gate_has_one_winner_and_releases_after_completion() {
        let gate = Arc::new(DesktopCreateGate::new());
        let inventory = DesktopInventory {
            count: Some(4),
            active_desktop_known: true,
        };
        let winner = gate.try_acquire(inventory).unwrap();
        assert!(gate.try_acquire(inventory).is_none());
        drop(winner);
        assert!(gate.try_acquire(inventory).is_some());
    }

    #[test]
    fn concurrent_create_attempts_have_exactly_one_process_local_winner() {
        use std::sync::{Barrier, atomic::AtomicUsize};

        const CALLERS: usize = 8;
        let gate = Arc::new(DesktopCreateGate::new());
        let start = Arc::new(Barrier::new(CALLERS));
        let finish = Arc::new(Barrier::new(CALLERS));
        let winners = Arc::new(AtomicUsize::new(0));
        let inventory = DesktopInventory {
            count: Some(4),
            active_desktop_known: true,
        };
        let threads: Vec<_> = (0..CALLERS)
            .map(|_| {
                let gate = Arc::clone(&gate);
                let start = Arc::clone(&start);
                let finish = Arc::clone(&finish);
                let winners = Arc::clone(&winners);
                std::thread::spawn(move || {
                    start.wait();
                    let permit = gate.try_acquire(inventory);
                    if permit.is_some() {
                        winners.fetch_add(1, Ordering::Relaxed);
                    }
                    finish.wait();
                    drop(permit);
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(winners.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn background_policy_gate_rejects_physical_focus_shortcuts_ole_and_ime() {
        for allowed in [
            BackgroundAction::SemanticRead,
            BackgroundAction::SemanticControl,
            BackgroundAction::SemanticLiteralText,
            BackgroundAction::WindowGeometry,
            BackgroundAction::CreateVirtualDesktop,
        ] {
            assert!(check_background_action(allowed).is_ok(), "{allowed:?}");
        }
        for denied in [
            BackgroundAction::PhysicalPointerClick,
            BackgroundAction::OleDragAndDrop,
            BackgroundAction::WindowFocus,
            BackgroundAction::NativeGlobalShortcut,
            BackgroundAction::PhysicalKeyboardInput,
            BackgroundAction::SystemImeComposition,
        ] {
            let err = check_background_action(denied).unwrap_err();
            assert_eq!(err.code, "BACKGROUND_UNSUPPORTED", "{denied:?}");
            assert!(!err.uncertain, "{denied:?}");
        }
    }
}
