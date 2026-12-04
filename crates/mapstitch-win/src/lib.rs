//! Windows adapters for the `mapstitch-core` ports.
//!
//! Phase 0: stubs that return `Error::NotImplemented`, except [`SystemClock`].
//! Real capture (Windows Graphics Capture) lands in phase 2, real input (SendInput)
//! in phase 3. The process is per-monitor DPI aware through the Tauri app manifest
//! (`apps/desktop/src-tauri/windows-app-manifest.xml`), so capture pixels and
//! input coordinates match on scaled displays.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use mapstitch_core::{
    Clock, Drag, Error, Frame, FrameSource, Pointer, Rect, Result, TileId, TileStore, WindowInfo,
};
use windows::Win32::System::SystemInformation::GetLocalTime;

mod capture;
mod window_list;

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

/// Captures frames of one game window (HWND kept as text).
#[derive(Debug, Clone)]
pub struct WinFrameSource {
    pub window_id: String,
}

impl WinFrameSource {
    /// Queries the window's current client area size in physical pixels.
    pub fn client_size(&self) -> Result<mapstitch_core::Size> {
        capture::query_client_size(&self.window_id)
    }
}

impl FrameSource for WinFrameSource {
    fn grab(&mut self, region: Rect) -> Result<Frame> {
        capture::grab_window_region(&self.window_id, region)
    }
}

/// Drags the map with synthetic mouse input.
#[derive(Debug, Clone)]
pub struct WinPointer {
    pub window_id: String,
}

impl Pointer for WinPointer {
    fn drag(&mut self, _drag: &Drag) -> Result<()> {
        Err(Error::NotImplemented("mouse drag"))
    }
}

/// Writes one capture's tiles and pyramid under `root` (`output/<date>_<level>/`).
#[derive(Debug, Clone)]
pub struct DiskTileStore {
    pub root: PathBuf,
}

impl TileStore for DiskTileStore {
    fn write_tile(&mut self, _id: TileId, _frame: &Frame) -> Result<()> {
        Err(Error::NotImplemented("tile store"))
    }

    fn read_tile(&self, _id: TileId) -> Result<Frame> {
        Err(Error::NotImplemented("tile store"))
    }

    fn write_file(&mut self, _relative_path: &str, _bytes: &[u8]) -> Result<()> {
        Err(Error::NotImplemented("tile store"))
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
    fn stubs_report_not_implemented() {
        let mut pointer = WinPointer {
            window_id: "0".into(),
        };
        assert!(matches!(
            pointer.drag(&Drag {
                from: mapstitch_core::Point::new(0, 0),
                to: mapstitch_core::Point::new(10, 10),
                move_ms: 100,
                hold_ms: 50,
            }),
            Err(Error::NotImplemented(_))
        ));
    }
}
