use std::mem::size_of;
use std::path::Path;

use mapstitch_core::{Error, Result, Size, WindowInfo};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClientRect, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// Plain metadata evaluated by the pure keep/drop filter before constructing a [`WindowInfo`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowCandidate {
    pub visible: bool,
    pub minimized: bool,
    pub cloaked: bool,
    pub tool_window: bool,
    pub pid: u32,
    pub own_pid: u32,
    pub title: String,
    pub client_size: Size,
}

/// Pure filter rule for top-level windows eligible for the window picker.
pub(crate) fn should_keep_window(w: &WindowCandidate) -> bool {
    w.visible
        && !w.minimized
        && !w.cloaked
        && !w.tool_window
        && w.pid != w.own_pid
        && !w.title.trim().is_empty()
        && !w.client_size.is_empty()
}

/// Picks the largest window whose executable file name matches `process_name` (case-insensitive).
pub(crate) fn pick_game_window(windows: &[WindowInfo], process_name: &str) -> Option<WindowInfo> {
    let trimmed = process_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let target = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed);
    windows
        .iter()
        .filter(|w| w.process_name.eq_ignore_ascii_case(target))
        .max_by_key(|w| w.client_size.area())
        .cloned()
}

pub(crate) fn format_hwnd(hwnd: HWND) -> String {
    format!("0x{:08X}", hwnd.0 as usize)
}

pub(crate) fn parse_hwnd(id: &str) -> Result<HWND> {
    let trimmed = id.trim();
    let raw = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16)
    } else {
        trimmed.parse::<usize>()
    }
    .map_err(|_| Error::Invalid(format!("invalid window id: {id}")))?;

    if raw == 0 {
        return Err(Error::Invalid("window id must not be zero".into()));
    }
    Ok(HWND(raw as *mut core::ffi::c_void))
}

struct EnumState {
    own_pid: u32,
    windows: Vec<WindowInfo>,
}

pub(crate) fn enumerate_windows() -> Result<Vec<WindowInfo>> {
    // SAFETY: GetCurrentProcessId has no preconditions.
    let own_pid = unsafe { GetCurrentProcessId() };
    let mut state = EnumState {
        own_pid,
        windows: Vec::new(),
    };
    let ptr = &mut state as *mut EnumState as isize;

    // SAFETY: `enum_proc` receives a valid pointer to `state` for the duration of `EnumWindows`.
    unsafe { EnumWindows(Some(enum_proc), LPARAM(ptr)) }
        .map_err(|e| Error::Port(format!("EnumWindows failed: {e}")))?;

    Ok(state.windows)
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the `&mut EnumState` pointer passed by `enumerate_windows`.
    let state = unsafe { &mut *(lparam.0 as *mut EnumState) };

    // SAFETY: Win32 window queries on `hwnd` provided by `EnumWindows`.
    unsafe {
        let visible = IsWindowVisible(hwnd).as_bool();
        let minimized = IsIconic(hwnd).as_bool();
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let tool_window = (ex_style & WS_EX_TOOLWINDOW.0) != 0;

        let mut cloaked: u32 = 0;
        let dwm_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            size_of::<u32>() as u32,
        )
        .is_ok();
        let cloaked = dwm_ok && cloaked != 0;

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));

        // Quick skip before allocating title/process strings.
        if !visible || minimized || tool_window || cloaked || pid == state.own_pid {
            return TRUE;
        }

        let title = read_window_title(hwnd);
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return TRUE;
        }
        let client_size = Size::new(rect.right.max(0) as u32, rect.bottom.max(0) as u32);

        let candidate = WindowCandidate {
            visible,
            minimized,
            cloaked,
            tool_window,
            pid,
            own_pid: state.own_pid,
            title,
            client_size,
        };
        if !should_keep_window(&candidate) {
            return TRUE;
        }

        let process_name = read_process_exe_name(pid).unwrap_or_else(|| "unknown.exe".into());
        state.windows.push(WindowInfo {
            id: format_hwnd(hwnd),
            title: candidate.title,
            process_name,
            client_size: candidate.client_size,
        });
    }

    TRUE
}

pub(crate) unsafe fn read_window_title(hwnd: HWND) -> String {
    // SAFETY: Caller guarantees `hwnd` is a valid top-level window handle.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

unsafe fn read_process_exe_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: Opening a process with limited query info and closing the handle afterwards.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_name()
            .and_then(|s| s.to_str())
            .map(ToOwned::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn normal_candidate() -> WindowCandidate {
        WindowCandidate {
            visible: true,
            minimized: false,
            cloaked: false,
            tool_window: false,
            pid: 2000,
            own_pid: 1000,
            title: "Dark War Survival".into(),
            client_size: Size::new(1280, 720),
        }
    }

    #[test]
    fn keeps_normal_window() {
        assert!(should_keep_window(&normal_candidate()));
    }

    #[test]
    fn drops_empty_or_whitespace_title() {
        let mut w = normal_candidate();
        w.title = String::new();
        assert!(!should_keep_window(&w));
        w.title = "   \t  ".into();
        assert!(!should_keep_window(&w));
    }

    #[test]
    fn drops_cloaked_window() {
        let mut w = normal_candidate();
        w.cloaked = true;
        assert!(!should_keep_window(&w));
    }

    #[test]
    fn drops_minimized_window() {
        let mut w = normal_candidate();
        w.minimized = true;
        assert!(!should_keep_window(&w));
    }

    #[test]
    fn drops_tool_window() {
        let mut w = normal_candidate();
        w.tool_window = true;
        assert!(!should_keep_window(&w));
    }

    #[test]
    fn drops_own_process_window() {
        let mut w = normal_candidate();
        w.pid = w.own_pid;
        assert!(!should_keep_window(&w));
    }

    #[test]
    fn drops_invisible_or_empty_client_window() {
        let mut w = normal_candidate();
        w.visible = false;
        assert!(!should_keep_window(&w));

        let mut w = normal_candidate();
        w.client_size = Size::new(0, 720);
        assert!(!should_keep_window(&w));
    }

    #[test]
    fn hwnd_round_trip_and_rejects_bad_ids() {
        let hwnd = HWND(0x000A_0B12usize as *mut core::ffi::c_void);
        let text = format_hwnd(hwnd);
        assert_eq!(text, "0x000A0B12");
        assert_eq!(parse_hwnd(&text).expect("parse hex").0, hwnd.0);
        assert_eq!(parse_hwnd("658194").expect("parse dec").0, hwnd.0);
        assert!(matches!(parse_hwnd("0"), Err(Error::Invalid(_))));
        assert!(matches!(parse_hwnd("not-a-hwnd"), Err(Error::Invalid(_))));
    }

    #[test]
    fn pick_game_window_matches_case_insensitively_and_picks_largest() {
        let windows = vec![
            WindowInfo {
                id: "0x1".into(),
                title: "Chrome".into(),
                process_name: "chrome.exe".into(),
                client_size: Size::new(1920, 1080),
            },
            WindowInfo {
                id: "0x2".into(),
                title: "DarkWar Mini".into(),
                process_name: "darkwar.exe".into(),
                client_size: Size::new(300, 200),
            },
            WindowInfo {
                id: "0x3".into(),
                title: "DarkWar".into(),
                process_name: "DarkWar.exe".into(),
                client_size: Size::new(900, 979),
            },
        ];

        let picked = pick_game_window(&windows, "DARKWAR.EXE").expect("should pick game");
        assert_eq!(picked.id, "0x3");
        assert_eq!(pick_game_window(&windows, "missing.exe"), None);
        assert_eq!(pick_game_window(&windows, "   "), None);
    }
}
