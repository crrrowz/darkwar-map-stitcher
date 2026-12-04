//! Run safety: global F9 hotkey thread, foreground window check, and cursor deviation check.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use mapstitch_core::{Error, Point, Result};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F9,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetMessageW, IsIconic, IsWindow, MSG, PostThreadMessageW,
    SetForegroundWindow, WM_HOTKEY, WM_QUIT,
};

use crate::capture::validated_live_hwnd;
use crate::input::DragSafetyHook;

/// Maximum Euclidean distance (physical pixels) between the app's placed cursor and real cursor.
pub const MAX_CURSOR_DEVIATION_PX: i32 = 30;

const HOTKEY_ID: i32 = 1;

/// Why the safety monitor halted an active run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyStopReason {
    UserRequested,
    Hotkey,
    FocusLost,
    CursorMoved,
    WindowClosed,
    Error,
}

/// Pure cursor deviation check (`true` when `actual` is strictly more than `max_px` from `expected`).
pub fn cursor_deviated(expected: Option<Point>, actual: Point, max_px: i32) -> bool {
    let Some(exp) = expected else {
        return false;
    };
    let dx = (actual.x - exp.x) as i64;
    let dy = (actual.y - exp.y) as i64;
    let limit = max_px.max(0) as i64;
    dx * dx + dy * dy > limit * limit
}

/// Pure foreground check (`true` only when both handles are non-zero and equal).
pub fn is_foreground_valid(foreground_hwnd: isize, target_hwnd: isize) -> bool {
    target_hwnd != 0 && foreground_hwnd == target_hwnd
}

/// Pure safety evaluation priority order.
pub fn evaluate_safety(
    stop_requested: bool,
    hotkey_fired: bool,
    foreground_valid: bool,
    cursor_moved: bool,
) -> Option<SafetyStopReason> {
    if stop_requested {
        Some(SafetyStopReason::UserRequested)
    } else if hotkey_fired {
        Some(SafetyStopReason::Hotkey)
    } else if !foreground_valid {
        Some(SafetyStopReason::FocusLost)
    } else if cursor_moved {
        Some(SafetyStopReason::CursorMoved)
    } else {
        None
    }
}

/// Owns a background thread with a Win32 message loop for the global `F9` stop hotkey.
pub struct HotkeyListener {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl HotkeyListener {
    /// Spawns the hotkey thread and waits until `RegisterHotKey(F9)` succeeds or fails.
    pub fn spawn(hotkey_fired: Arc<AtomicBool>) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Result<u32>>(1);
        let join = std::thread::Builder::new()
            .name("mapstitch-hotkey".into())
            .spawn(move || {
                // SAFETY: Calling thread-scoped Win32 hotkey + message queue APIs.
                unsafe {
                    if let Err(e) = RegisterHotKey(None, HOTKEY_ID, MOD_NOREPEAT, VK_F9.0 as u32) {
                        let _ = tx.send(Err(Error::Port(format!(
                            "RegisterHotKey(F9) failed (is F9 already in use?): {e}"
                        ))));
                        return;
                    }
                    let tid = GetCurrentThreadId();
                    let _ = tx.send(Ok(tid));

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                            hotkey_fired.store(true, Ordering::SeqCst);
                        }
                    }

                    let _ = UnregisterHotKey(None, HOTKEY_ID);
                }
            })
            .map_err(|e| Error::Port(format!("spawn hotkey thread failed: {e}")))?;

        let thread_id = rx
            .recv()
            .map_err(|_| Error::Port("hotkey thread exited unexpectedly".into()))??;

        Ok(Self {
            thread_id,
            join: Some(join),
        })
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        // SAFETY: `self.thread_id` is a live message-loop thread waiting in `GetMessageW`.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Brings the game window to the foreground once at the start of a run (D3-allowed setup).
pub fn focus_window_once(window_id: &str) -> Result<()> {
    let hwnd = validated_live_hwnd(window_id)?;
    // SAFETY: `hwnd` is a validated live non-minimized window handle.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    for _ in 0..25 {
        // SAFETY: `GetForegroundWindow` has no preconditions.
        if unsafe { GetForegroundWindow() } == hwnd {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(Error::Port(
        "could not bring game window to front; focus it manually before starting".into(),
    ))
}

/// Live safety monitor shared between the survey loop and [`crate::WinPointer`].
pub struct WinSafetyMonitor {
    target_hwnd_raw: isize,
    user_stop: Arc<AtomicBool>,
    hotkey_fired: Arc<AtomicBool>,
    expected_cursor: Mutex<Option<Point>>,
    _hotkey_listener: HotkeyListener,
}

impl WinSafetyMonitor {
    /// Registers the global F9 hotkey and starts monitoring `window_id` and cursor position.
    pub fn start(window_id: &str, user_stop: Arc<AtomicBool>) -> Result<Arc<Self>> {
        let target_hwnd = validated_live_hwnd(window_id)?;
        let hotkey_fired = Arc::new(AtomicBool::new(false));
        let listener = HotkeyListener::spawn(Arc::clone(&hotkey_fired))?;
        Ok(Arc::new(Self {
            target_hwnd_raw: target_hwnd.0 as isize,
            user_stop,
            hotkey_fired,
            expected_cursor: Mutex::new(None),
            _hotkey_listener: listener,
        }))
    }

    fn target_hwnd(&self) -> HWND {
        HWND(self.target_hwnd_raw as *mut core::ffi::c_void)
    }

    /// Evaluates all safety conditions, returning `Some(reason)` when the run must stop.
    pub fn check_reason(&self) -> Option<SafetyStopReason> {
        let target_hwnd = self.target_hwnd();
        // SAFETY: `target_hwnd` is checked with Win32 window state queries.
        let (alive, not_minimized, fg) = unsafe {
            (
                IsWindow(Some(target_hwnd)).as_bool(),
                !IsIconic(target_hwnd).as_bool(),
                GetForegroundWindow(),
            )
        };
        if !alive || !not_minimized {
            return Some(SafetyStopReason::WindowClosed);
        }

        let fg_valid = is_foreground_valid(fg.0 as isize, self.target_hwnd_raw);

        let expected = match self.expected_cursor.lock() {
            Ok(g) => *g,
            Err(_) => return Some(SafetyStopReason::Error),
        };
        let cursor_moved = if expected.is_some() {
            let mut pt = POINT::default();
            // SAFETY: `GetCursorPos` writes to a valid `POINT` pointer.
            if unsafe { GetCursorPos(&mut pt) }.is_err() {
                return Some(SafetyStopReason::Error);
            }
            cursor_deviated(expected, Point::new(pt.x, pt.y), MAX_CURSOR_DEVIATION_PX)
        } else {
            false
        };

        evaluate_safety(
            self.user_stop.load(Ordering::Acquire),
            self.hotkey_fired.load(Ordering::Acquire),
            fg_valid,
            cursor_moved,
        )
    }
}

impl DragSafetyHook for WinSafetyMonitor {
    fn check_stop(&self) -> Result<()> {
        if let Some(reason) = self.check_reason() {
            return Err(Error::Port(format!("drag aborted: {reason:?}")));
        }
        Ok(())
    }

    fn set_expected_cursor(&self, screen_pos: Option<Point>) {
        if let Ok(mut guard) = self.expected_cursor.lock() {
            *guard = screen_pos;
        }
    }
}
