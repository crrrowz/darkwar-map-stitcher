//! Windows adapters for the `mapstitch-core` ports.
//!
//! Phase 0: stubs that return `Error::NotImplemented`, except [`SystemClock`].
//! Real capture (Windows Graphics Capture) lands in phase 2, real input (SendInput)
//! in phase 3. The process is per-monitor DPI aware through the Tauri app manifest
//! (`apps/desktop/src-tauri/windows-app-manifest.xml`), so capture pixels and
//! input coordinates match on scaled displays.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mapstitch_core::{Clock, Drag, Frame, FrameSource, Pointer, Rect, Result, WindowInfo};
use windows::Win32::System::SystemInformation::GetLocalTime;

mod capture;
mod disk_store;
mod input;
mod manifest_json;
mod recording;
mod safety;
mod shell;
mod viewer;
mod window_list;

pub use disk_store::DiskTileStore;
pub use input::DragSafetyHook;
pub use manifest_json::{CaptureManifest, decode_manifest_json, encode_manifest_json};
pub use recording::{load_recording_frames, resolve_recording_folder};
pub use safety::{
    CURSOR_PERSIST_MS, CursorMoveGuard, HotkeyListener, MAX_CURSOR_DEVIATION_PX, SafetyStopReason,
    WinSafetyMonitor, cursor_deviated, evaluate_safety, focus_window_once, is_foreground_valid,
};
pub use shell::{open_in_browser, validate_capture_id};
pub use viewer::{ViewerConfig, ViewerLayer, install_viewer};

/// Formats the current local wall-clock time as `YYYYMMDD-HHMMSS`.
pub fn local_timestamp_compact() -> String {
    // SAFETY: `GetLocalTime` writes to a valid `SYSTEMTIME` pointer.
    let st = unsafe { GetLocalTime() };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

/// Lists top-level windows the user can pick as the game window.
pub fn list_windows() -> Result<Vec<WindowInfo>> {
    window_list::enumerate_windows()
}

/// Finds the largest visible window belonging to `process_name` (case-insensitive exe name).
pub fn find_game(process_name: &str) -> Result<Option<WindowInfo>> {
    let windows = list_windows()?;
    Ok(window_list::pick_game_window(&windows, process_name))
}

/// Returns the current title of a live non-minimized window.
pub fn window_title(window_id: &str) -> Result<String> {
    let hwnd = capture::validated_live_hwnd(window_id)?;
    // SAFETY: `validated_live_hwnd` verified `hwnd` is a live window handle.
    Ok(unsafe { window_list::read_window_title(hwnd) })
}

/// Captures frames of one game window (HWND kept as text), reusing one WGC session across grabs.
pub struct WinFrameSource {
    pub window_id: String,
    wgc: Option<capture::WgcSession>,
}

impl std::fmt::Debug for WinFrameSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WinFrameSource")
            .field("window_id", &self.window_id)
            .field("session_open", &self.wgc.is_some())
            .finish()
    }
}

impl WinFrameSource {
    pub fn new(window_id: impl Into<String>) -> Self {
        Self {
            window_id: window_id.into(),
            wgc: None,
        }
    }

    /// Queries the window's current client area size in physical pixels.
    pub fn client_size(&self) -> Result<mapstitch_core::Size> {
        capture::query_client_size(&self.window_id)
    }
}

impl FrameSource for WinFrameSource {
    fn grab(&mut self, region: Rect) -> Result<Frame> {
        capture::grab_window_region_with_session(&self.window_id, region, &mut self.wgc)
    }
}

/// Drags the map with synthetic mouse input (`SendInput`), clamped inside `crop` minus margin.
#[derive(Clone)]
pub struct WinPointer {
    pub window_id: String,
    pub crop: Option<Rect>,
    pub safety: Option<Arc<dyn DragSafetyHook>>,
}

impl std::fmt::Debug for WinPointer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WinPointer")
            .field("window_id", &self.window_id)
            .field("crop", &self.crop)
            .field("has_safety", &self.safety.is_some())
            .finish()
    }
}

impl WinPointer {
    pub fn new(window_id: impl Into<String>) -> Self {
        Self {
            window_id: window_id.into(),
            crop: None,
            safety: None,
        }
    }

    pub fn with_crop(window_id: impl Into<String>, crop: Rect) -> Self {
        Self {
            window_id: window_id.into(),
            crop: Some(crop),
            safety: None,
        }
    }

    pub fn with_safety(mut self, safety: Arc<dyn DragSafetyHook>) -> Self {
        self.safety = Some(safety);
        self
    }
}

impl Pointer for WinPointer {
    fn drag(&mut self, drag: &Drag) -> Result<()> {
        input::perform_drag(&self.window_id, self.crop, self.safety.as_ref(), drag)
    }
}

/// Monotonic real clock.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn sleep_ms(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_clock_moves_forward() {
        let clock = SystemClock::new();
        let a = clock.now_ms();
        clock.sleep_ms(5);
        assert!(clock.now_ms() >= a + 5);
    }

    #[test]
    fn rejects_invalid_window_id_without_sending_input() {
        let mut pointer = WinPointer::new("0");
        assert!(matches!(
            pointer.drag(&Drag {
                from: mapstitch_core::Point::new(0, 0),
                to: mapstitch_core::Point::new(10, 10),
                move_ms: 100,
                hold_ms: 50,
            }),
            Err(mapstitch_core::Error::Invalid(_))
        ));
    }
}
