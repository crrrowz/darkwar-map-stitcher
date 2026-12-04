//! Shell integration helpers (opening generated output in the default browser).

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use mapstitch_core::{Error, Result};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

/// Validates a single-segment capture id so it cannot escape `output/`.
pub fn validate_capture_id(capture_id: &str) -> Result<()> {
    if capture_id.is_empty()
        || capture_id == "."
        || capture_id == ".."
        || capture_id.contains('/')
        || capture_id.contains('\\')
        || capture_id.contains(':')
        || capture_id.contains("..")
    {
        return Err(Error::Invalid(format!("invalid captureId: {capture_id:?}")));
    }
    Ok(())
}

/// Opens a local file (such as `index.html`) in the user's default browser via `ShellExecuteW`.
pub fn open_in_browser(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(Error::Invalid(format!(
            "output file not found: {}",
            path.display()
        )));
    }
    let wide = to_wide_null(path.as_os_str());
    // SAFETY: `wide` is null-terminated UTF-16 and outlives `ShellExecuteW`.
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = res.0 as isize;
    if code <= 32 {
        return Err(Error::Port(format!(
            "ShellExecuteW failed to open {} (code {code})",
            path.display()
        )));
    }
    Ok(())
}

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_capture_id() {
        assert!(validate_capture_id("20261204-134236_L1").is_ok());
        for bad in ["", ".", "..", "../x", r"a\b", "C:foo", "a..b"] {
            assert!(
                matches!(validate_capture_id(bad), Err(Error::Invalid(_))),
                "{bad:?} should be rejected"
            );
        }
    }
}
