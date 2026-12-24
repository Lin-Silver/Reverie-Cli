//! Physical coordinates are bound to the DWM frame captured by Windows Graphics Capture.
mod background;
mod keyboard;
mod occupation;
mod virtual_desktop;
pub use background::{
    BackgroundAction, BackgroundFrame, BackgroundTarget, DesktopCreateGate, DesktopInventory,
    MAX_VIRTUAL_DESKTOPS, check_background_action,
};
pub use keyboard::WindowKey;
pub use occupation::occupy;
pub use virtual_desktop::{
    CreatedVirtualDesktop, create_virtual_desktop, is_supported_virtual_desktop_build,
    is_window_on_current_desktop,
};

use serde::Serialize;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, POINT, RECT},
    Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetThreadDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Serialize)]
pub struct ForegroundWindow {
    pub name: String,
    pub pid: u32,
    pub window_title: String,
    pub window_handle: usize,
    pub window_bounds: Bounds,
    pub status: &'static str,
}

pub struct ForegroundObservation {
    pub foreground: Option<ForegroundWindow>,
}

fn excluded_foreground(name: &str, pid: u32, excluded: &[u32]) -> bool {
    excluded.contains(&pid) || name.to_ascii_lowercase().starts_with("reverie")
}

fn process_name(pid: u32) -> String {
    // Query only the executable name; no process memory or application content is read.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return pid.to_string();
        }
        let mut buffer = vec![0u16; 32768];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(handle);
        if read != 0 {
            let path = String::from_utf16_lossy(&buffer[..length as usize]);
            if let Some(name) = std::path::Path::new(&path)
                .file_stem()
                .and_then(|v| v.to_str())
            {
                return name.to_owned();
            }
        }
    }
    pid.to_string()
}

fn foreground_window() -> Option<ForegroundWindow> {
    let mut pid = 0;
    let mut bounds = RECT::default();
    // These queries copy foreground metadata only. They never activate or capture a window.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null()
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid == 0
            || IsWindowVisible(hwnd) == 0
            || GetWindowRect(hwnd, &mut bounds) == 0
        {
            return None;
        }
        let length = GetWindowTextLengthW(hwnd);
        if !(1..32768).contains(&length) {
            return None;
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
        if copied <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buffer[..copied as usize])
            .trim()
            .to_owned();
        let frame = Bounds {
            x: bounds.left,
            y: bounds.top,
            width: bounds.right.checked_sub(bounds.left)?,
            height: bounds.bottom.checked_sub(bounds.top)?,
        };
        if title.is_empty() || frame.width <= 0 || frame.height <= 0 {
            return None;
        }
        let name = process_name(pid);
        let mut final_pid = 0;
        if GetForegroundWindow() != hwnd
            || GetWindowThreadProcessId(hwnd, &mut final_pid) == 0
            || final_pid != pid
        {
            return None;
        }
        Some(ForegroundWindow {
            name,
            pid,
            window_title: title,
            window_handle: hwnd as usize,
            window_bounds: frame,
            status: if IsIconic(hwnd) != 0 {
                "minimized"
            } else {
                "running"
            },
        })
    }
}

pub fn observe_foreground(exclude_pids: &[u32]) -> Option<ForegroundObservation> {
    let foreground = physical(foreground_window);
    if foreground
        .as_ref()
        .is_some_and(|window| excluded_foreground(&window.name, window.pid, exclude_pids))
    {
        None
    } else {
        Some(ForegroundObservation { foreground })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    handle: usize,
    pid: u32,
    tid: u32,
    pub frame: Bounds,
    dpi: u32,
    desktop: Bounds,
}

// Keep the per-monitor context on this synchronous thread only. A worker can
// be reused even if the observation unwinds, so restore on every exit path.
struct RestoreDpi<'a> {
    previous: DPI_AWARENESS_CONTEXT,
    restored: &'a mut bool,
}

impl Drop for RestoreDpi<'_> {
    fn drop(&mut self) {
        // The non-null context came from this same thread immediately before the operation.
        *self.restored = !unsafe { SetThreadDpiAwarenessContext(self.previous) }.is_null();
    }
}

fn physical<T>(operation: impl FnOnce() -> Option<T>) -> Option<T> {
    let previous =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if previous.is_null() {
        return None;
    }
    let mut restored = false;
    let guard = RestoreDpi {
        previous,
        restored: &mut restored,
    };
    let result = operation();
    drop(guard);
    if !restored {
        return None;
    }
    result
}

fn window_handle(id: &str) -> Option<usize> {
    let digits = id.strip_prefix("w-")?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let handle = digits.parse().ok()?;
    // A desktop or broadcast pseudo-handle can never identify one observed window.
    (handle != 0 && handle != HWND_BROADCAST as usize).then_some(handle)
}

impl Window {
    pub fn observe(id: &str, pid: u32) -> Option<Self> {
        let handle = window_handle(id)?;
        physical(|| Self::read(handle, pid))
    }

    fn read(handle: usize, pid: u32) -> Option<Self> {
        let hwnd = handle as HWND;
        let mut actual_pid = 0;
        let mut frame = RECT::default();
        // Read-only HWND queries; Win32 validates handles and fills the local output buffers.
        unsafe {
            if handle == 0 || pid == 0 {
                return None;
            }
            let tid = GetWindowThreadProcessId(hwnd, &mut actual_pid);
            if tid == 0
                || actual_pid != pid
                || IsWindowVisible(hwnd) == 0
                || IsIconic(hwnd) != 0
                || DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    (&raw mut frame).cast(),
                    size_of::<RECT>() as u32,
                ) < 0
            {
                return None;
            }
            let dpi = GetDpiForWindow(hwnd);
            let frame = Bounds {
                x: frame.left,
                y: frame.top,
                width: frame.right.checked_sub(frame.left)?,
                height: frame.bottom.checked_sub(frame.top)?,
            };
            let desktop = Bounds {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            };
            if dpi == 0
                || frame.width <= 0
                || frame.height <= 0
                || desktop.width <= 0
                || desktop.height <= 0
            {
                return None;
            }
            // Bounds and scale are separate reads, not an atomic OS snapshot. Do not
            // publish them if the window ceased to be observable or changed owner.
            let mut final_pid = 0;
            if IsWindowVisible(hwnd) == 0
                || IsIconic(hwnd) != 0
                || GetWindowThreadProcessId(hwnd, &mut final_pid) != tid
                || final_pid != pid
            {
                return None;
            }
            Some(Self {
                handle,
                pid,
                tid,
                frame,
                dpi,
                desktop,
            })
        }
    }
}

#[derive(Debug)]
pub struct Failure {
    pub code: &'static str,
    pub message: &'static str,
    pub uncertain: bool,
}

fn refused(code: &'static str, message: &'static str) -> Failure {
    Failure {
        code,
        message,
        uncertain: false,
    }
}

fn absolute(pixel: i32, origin: i32, size: i32) -> Option<i32> {
    let index = i64::from(pixel) - i64::from(origin);
    let size = i64::from(size);
    if !(0..size).contains(&index) || size > 65536 {
        return None;
    }
    Some(((index as u64 * 65536).div_ceil(size as u64)) as i32)
}

fn event(dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

pub enum Gesture {
    Click { button: Button, count: u8 },
    Drag { to: (i32, i32) },
}

pub enum Button {
    Left,
    Right,
    Middle,
}

pub fn escape_down() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE)) < 0 }
}

/// Queue Escape for this application's active window without changing physical keyboard state.
pub fn application_escape(id: &str, expected_pid: u64) -> Result<(), Failure> {
    let window = window_handle(id)
        .ok_or_else(|| refused("STALE_WINDOW", "Invalid window identity."))?
        as HWND;
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, &mut pid) };
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if thread == 0
        || u64::from(pid) != expected_pid
        || unsafe { GetGUIThreadInfo(thread, &mut gui) } == 0
        || gui.hwndActive != window
        || unsafe { IsWindowEnabled(window) } == 0
    {
        return Err(refused(
            "TARGET_NOT_FOCUSED",
            "Observe the active menu or dialog window.",
        ));
    }
    let owns = |handle: HWND| {
        let mut owner = 0;
        !handle.is_null()
            && unsafe { GetWindowThreadProcessId(handle, &mut owner) } == thread
            && owner == pid
            && unsafe { GetAncestor(handle, GA_ROOT) } == window
    };
    let failed = || {
        refused(
            "INPUT_REJECTED",
            "Windows refused the application Escape message.",
        )
    };
    if gui.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE) != 0 {
        if !owns(gui.hwndMenuOwner) {
            return Err(refused(
                "TARGET_NOT_FOCUSED",
                "The active menu belongs to another window.",
            ));
        }
        return if unsafe { PostMessageW(gui.hwndMenuOwner, WM_CANCELMODE, 0, 0) } != 0 {
            Ok(())
        } else {
            Err(failed())
        };
    }
    if !owns(gui.hwndFocus) {
        return Err(refused(
            "TARGET_NOT_FOCUSED",
            "The observed window has no focused input target.",
        ));
    }
    let scan = unsafe { MapVirtualKeyW(u32::from(VK_ESCAPE), MAPVK_VK_TO_VSC) };
    let down = 1 | (scan << 16);
    let posted = |message, bits: u32| unsafe {
        PostMessageW(
            gui.hwndFocus,
            message,
            usize::from(VK_ESCAPE),
            bits as i32 as isize,
        ) != 0
    };
    if !posted(WM_KEYDOWN, down) {
        return Err(failed());
    }
    if !posted(WM_KEYUP, down | 0xc0000000) {
        return Err(Failure {
            uncertain: true,
            ..failed()
        });
    }
    Ok(())
}

impl Window {
    /// The OS accepts one ordered input batch. Only the application can confirm the actual UI effect.
    pub fn dispatch(&self, from: (i32, i32), gesture: Gesture) -> Result<(), Failure> {
        physical(|| Some(self.dispatch_physical(from, gesture))).ok_or(Failure {
            code: "DPI_CONTEXT_FAILED",
            message: "The physical coordinate context could not be established or restored.",
            uncertain: true,
        })?
    }

    fn dispatch_physical(&self, from: (i32, i32), gesture: Gesture) -> Result<(), Failure> {
        let stale = || {
            refused(
                "STALE_IMAGE",
                "The observed window or screen geometry changed. Capture again.",
            )
        };
        if Self::read(self.handle, self.pid).as_ref() != Some(self) {
            return Err(stale());
        }
        let hwnd = self.handle as HWND;
        if unsafe { GetForegroundWindow() } != hwnd {
            return Err(refused(
                "TARGET_NOT_FOCUSED",
                "Focus the observed window and capture it again.",
            ));
        }
        let pressed = |key| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
        if escape_down() {
            return Err(refused(
                "PHYSICAL_ESCAPE",
                "Escape stopped the desktop action.",
            ));
        }
        if [
            VK_LBUTTON,
            VK_RBUTTON,
            VK_MBUTTON,
            VK_XBUTTON1,
            VK_XBUTTON2,
            VK_CONTROL,
            VK_MENU,
            VK_SHIFT,
            VK_LWIN,
            VK_RWIN,
        ]
        .into_iter()
        .any(pressed)
        {
            return Err(refused(
                "INPUT_BUSY",
                "A mouse button or modifier is already held.",
            ));
        }
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetGUIThreadInfo(0, &mut gui) } == 0 || !gui.hwndCapture.is_null() {
            return Err(refused(
                "INPUT_BUSY",
                "Mouse capture is active or its owner is unknown.",
            ));
        }
        let movement = |(x, y)| {
            if !(0..i64::from(self.frame.width)).contains(&(i64::from(x) - i64::from(self.frame.x)))
                || !(0..i64::from(self.frame.height))
                    .contains(&(i64::from(y) - i64::from(self.frame.y)))
            {
                return Err(stale());
            }
            let hit = unsafe { WindowFromPhysicalPoint(POINT { x, y }) };
            if hit.is_null() || unsafe { GetAncestor(hit, GA_ROOT) } != hwnd {
                return Err(refused(
                    "TARGET_OCCLUDED",
                    "The observed window does not receive this physical point.",
                ));
            }
            let dx = absolute(x, self.desktop.x, self.desktop.width).ok_or_else(stale)?;
            let dy = absolute(y, self.desktop.y, self.desktop.height).ok_or_else(stale)?;
            Ok(event(
                dx,
                dy,
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            ))
        };
        let (down, up) = match gesture {
            Gesture::Click {
                button: Button::Right,
                ..
            } => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            Gesture::Click {
                button: Button::Middle,
                ..
            } => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        let mut inputs = vec![movement(from)?];
        match gesture {
            Gesture::Click { count, .. } => {
                if !(1..=3).contains(&count) {
                    return Err(refused(
                        "INVALID_ARGS",
                        "Click count must be between one and three.",
                    ));
                }
                for _ in 0..count {
                    inputs.extend([event(0, 0, down), event(0, 0, up)]);
                }
            }
            Gesture::Drag { to } => {
                inputs.push(event(0, 0, down));
                let dx = i64::from(to.0) - i64::from(from.0);
                let dy = i64::from(to.1) - i64::from(from.1);
                let steps = (dx.abs().max(dy.abs()) / 8).clamp(1, 128);
                for step in 1..=steps {
                    inputs.push(movement((
                        (i64::from(from.0) + dx * step / steps) as i32,
                        (i64::from(from.1) + dy * step / steps) as i32,
                    ))?);
                }
                inputs.push(event(0, 0, up));
            }
        }
        if Self::read(self.handle, self.pid).as_ref() != Some(self)
            || unsafe { GetForegroundWindow() } != hwnd
        {
            return Err(stale());
        }
        if escape_down() {
            return Err(refused(
                "PHYSICAL_ESCAPE",
                "Escape stopped the desktop action.",
            ));
        }
        // The slice stays alive for the synchronous call. User32 retains UIPI restrictions.
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        } as usize;
        if sent == 0 {
            return Err(refused(
                "INPUT_REFUSED",
                "Windows did not insert any pointer input.",
            ));
        }
        if sent != inputs.len() {
            if inputs[..sent]
                .iter()
                .rev()
                .map(|i| unsafe { i.Anonymous.mi.dwFlags })
                .find(|f| *f == down || *f == up)
                == Some(down)
            {
                let release = event(0, 0, up);
                unsafe { SendInput(1, &release, size_of::<INPUT>() as i32) };
            }
            return Err(Failure {
                code: "PARTIAL_INPUT",
                message: "Windows accepted only part of the gesture. Observe before retrying.",
                uncertain: true,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_equality_requires_the_same_owner_thread_and_geometry() {
        let stamp = Window {
            handle: 42,
            pid: 17,
            tid: 11,
            frame: Bounds {
                x: 4,
                y: 10,
                width: 240,
                height: 160,
            },
            dpi: 96,
            desktop: Bounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        };
        let current = stamp.clone();
        assert_eq!(stamp, current);
        let changed = Window {
            tid: 12,
            ..current.clone()
        };
        assert_ne!(stamp, changed);
        assert_ne!(
            stamp,
            Window {
                frame: Bounds {
                    x: 5,
                    ..current.frame
                },
                ..current.clone()
            }
        );
        assert_ne!(
            stamp,
            Window {
                dpi: 144,
                ..current
            }
        );
    }

    #[test]
    fn a_live_message_only_fixture_and_its_closed_handle_are_never_observable() {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::w;

        struct Fixture(HWND);
        impl Fixture {
            fn create() -> Self {
                // Message-only parent, never shown, no focus or user input.
                let handle = unsafe {
                    CreateWindowExW(
                        0,
                        w!("STATIC"),
                        w!("Reverie Window Lifecycle Test"),
                        0,
                        0,
                        0,
                        0,
                        0,
                        HWND_MESSAGE,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null(),
                    )
                };
                assert!(!handle.is_null(), "{}", std::io::Error::last_os_error());
                Self(handle)
            }

            fn assert_unobservable(&self, pid: u32) {
                let mut owner = 0;
                let tid = unsafe { GetWindowThreadProcessId(self.0, &mut owner) };
                assert_eq!(owner, pid);
                assert_eq!(tid, unsafe { GetCurrentThreadId() });
                assert_eq!(unsafe { IsWindowVisible(self.0) }, 0);
                let id = format!("w-{}", self.0 as usize);
                assert!(Window::observe(&id, pid).is_none());
            }
        }

        impl Drop for Fixture {
            fn drop(&mut self) {
                // The sole HWND is ours; it is destroyed on its owner test thread.
                unsafe { DestroyWindow(self.0) };
            }
        }

        let pid = std::process::id();
        let fixture = Fixture::create();
        fixture.assert_unobservable(pid);
        let closed = fixture.0;
        let id = format!("w-{}", closed as usize);
        drop(fixture);
        assert_eq!(unsafe { IsWindow(closed) }, 0);
        assert!(Window::observe(&id, pid).is_none());
        Fixture::create().assert_unobservable(pid);
    }

    #[test]
    fn window_identity_rejects_ambiguous_and_non_target_handles() {
        assert_eq!(window_handle("w-42"), Some(42));
        for id in ["w-0", "w-+42", "w--1", "w-65535", "42", "w-42 ", "w-"] {
            assert!(window_handle(id).is_none(), "{id}");
        }
    }

    #[test]
    fn physical_restores_the_callers_dpi_context_even_on_unwind() {
        use windows_sys::Win32::UI::HiDpi::{
            AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_UNAWARE,
            GetThreadDpiAwarenessContext,
        };

        // A dedicated, windowless thread keeps even a failing test isolated.
        std::thread::spawn(|| {
            let context_is = |context| unsafe {
                AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(), context) != 0
            };
            assert!(
                !unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) }.is_null()
            );
            assert_eq!(
                physical(|| Some(context_is(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2))),
                Some(true)
            );
            assert!(context_is(DPI_AWARENESS_CONTEXT_UNAWARE));
            assert_eq!(physical::<()>(|| None), None);
            assert!(context_is(DPI_AWARENESS_CONTEXT_UNAWARE));
            let unwound = std::panic::catch_unwind(|| {
                physical::<()>(|| std::panic::resume_unwind(Box::new(())))
            });
            assert!(unwound.is_err());
            assert!(context_is(DPI_AWARENESS_CONTEXT_UNAWARE));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn foreground_excludes_only_reverie_processes_and_requested_pids() {
        assert!(excluded_foreground("ReVeRiE-Cli", 123, &[]));
        assert!(excluded_foreground("reverie", 123, &[]));
        assert!(excluded_foreground("Fixture", 123, &[123, 456]));
        assert!(!excluded_foreground("Fixture", 123, &[456]));
        assert!(!excluded_foreground("My Reverie Notes", 123, &[]));
    }

    #[test]
    fn normalized_pixels_round_trip_across_virtual_displays() {
        for size in [1, 1920, 3840, 5760, 48000, 65536] {
            for pixel in 0..size {
                let normalized = absolute(pixel - 1920, -1920, size).unwrap();
                assert_eq!(
                    i64::from(normalized) * i64::from(size) / 65536,
                    i64::from(pixel)
                );
            }
            assert!(absolute(-1921, -1920, size).is_none());
            assert!(absolute(size - 1920, -1920, size).is_none());
        }
    }
}
