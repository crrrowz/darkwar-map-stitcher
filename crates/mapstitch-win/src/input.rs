//! Windows synthetic mouse dragging via `SendInput` (D3: dragging inside the crop only).

use std::mem::size_of;
use std::sync::Arc;
use std::time::Duration;

use mapstitch_core::{
    DEFAULT_DRAG_MARGIN_PX, DEFAULT_DRAG_STEP_MS, Drag, Error, Point, Rect, Result,
    clamp_drag_inside_crop, generate_drag_steps,
};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

use crate::capture::{hwnd_client_size, validate_capture_region, validated_live_hwnd};
use crate::safety::{MAX_CURSOR_DEVIATION_PX, cursor_deviated};

/// Optional safety hook called before/during/after drag steps and updated with cursor targets.
pub trait DragSafetyHook: Send + Sync {
    /// Checks whether the drag must abort immediately (hotkey, focus loss, cursor moved, etc.).
    fn check_stop(&self) -> Result<()>;
    /// Records the screen coordinate where the app just placed (or is about to place) the cursor.
    fn set_expected_cursor(&self, screen_pos: Option<Point>);
}

/// Converts a physical virtual-screen coordinate into `[0, 65535]` absolute `SendInput` space.
pub(crate) fn screen_to_virtual_absolute(screen: Point, virtual_screen: Rect) -> (i32, i32) {
    let w = (virtual_screen.size.width as i64 - 1).max(1);
    let h = (virtual_screen.size.height as i64 - 1).max(1);
    let nx = ((screen.x - virtual_screen.origin.x) as i64 * 65_535 / w).clamp(0, 65_535);
    let ny = ((screen.y - virtual_screen.origin.y) as i64 * 65_535 / h).clamp(0, 65_535);
    (nx as i32, ny as i32)
}

fn virtual_screen_rect() -> Result<Rect> {
    // SAFETY: `GetSystemMetrics` has no preconditions.
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let h = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    if w <= 0 || h <= 0 {
        return Err(Error::Port("virtual screen size is empty".into()));
    }
    Ok(Rect::new(x, y, w as u32, h as u32))
}

fn client_to_screen_point(hwnd: HWND, p: Point) -> Result<Point> {
    let mut pt = POINT { x: p.x, y: p.y };
    // SAFETY: `hwnd` is a validated live window handle.
    if !unsafe { ClientToScreen(hwnd, &mut pt) }.as_bool() {
        return Err(Error::Port("ClientToScreen failed".into()));
    }
    Ok(Point::new(pt.x, pt.y))
}

fn send_mouse_input(
    flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
    abs: (i32, i32),
) -> Result<()> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: abs.0,
                dy: abs.1,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    // SAFETY: `input` is a valid initialized `INPUT` struct of size `size_of::<INPUT>()`.
    let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(Error::Port("SendInput did not inject mouse event".into()));
    }
    Ok(())
}

/// Ensures `MOUSEEVENTF_LEFTUP` is ALWAYS sent when dropped while the button is pressed.
struct MouseReleaseGuard {
    pressed: bool,
    last_abs: (i32, i32),
}

impl MouseReleaseGuard {
    fn new(last_abs: (i32, i32)) -> Self {
        Self {
            pressed: false,
            last_abs,
        }
    }

    fn press(&mut self) -> Result<()> {
        send_mouse_input(
            MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            self.last_abs,
        )?;
        self.pressed = true;
        Ok(())
    }

    fn release(&mut self) -> Result<()> {
        if self.pressed {
            self.pressed = false;
            send_mouse_input(
                MOUSEEVENTF_LEFTUP | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                self.last_abs,
            )?;
        }
        Ok(())
    }
}

impl Drop for MouseReleaseGuard {
    fn drop(&mut self) {
        if self.pressed {
            self.pressed = false;
            let _ = send_mouse_input(
                MOUSEEVENTF_LEFTUP | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                self.last_abs,
            );
        }
    }
}

pub(crate) fn perform_drag(
    window_id: &str,
    crop: Option<Rect>,
    safety: Option<&Arc<dyn DragSafetyHook>>,
    drag: &Drag,
) -> Result<()> {
    let hwnd = validated_live_hwnd(window_id)?;
    let client_size = hwnd_client_size(hwnd)?;
    let clamped = match crop {
        Some(c) => {
            validate_capture_region(client_size, c)?;
            clamp_drag_inside_crop(drag, c, DEFAULT_DRAG_MARGIN_PX)?
        }
        None => {
            let full = Rect::new(0, 0, client_size.width, client_size.height);
            clamp_drag_inside_crop(drag, full, DEFAULT_DRAG_MARGIN_PX)?
        }
    };

    if let Some(s) = safety {
        s.check_stop()?;
    }

    let steps = generate_drag_steps(&clamped, DEFAULT_DRAG_STEP_MS)?;
    let vscreen = virtual_screen_rect()?;

    let from_screen = client_to_screen_point(hwnd, clamped.from)?;
    let from_abs = screen_to_virtual_absolute(from_screen, vscreen);

    // Clear expected cursor before repositioning to `from` and throughout our own drag steps
    // so asynchronous SendInput delivery or game cursor warping never false-triggers CursorMoved.
    if let Some(s) = safety {
        s.set_expected_cursor(None);
    }
    send_mouse_input(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        from_abs,
    )?;
    wait_for_cursor_arrival(from_screen, 50, safety)?;

    let mut guard = MouseReleaseGuard::new(from_abs);
    guard.press()?;

    let mut final_screen = from_screen;
    for step in steps {
        if step.wait_ms > 0 {
            sleep_checking_stop(step.wait_ms, safety)?;
        }
        if let Some(s) = safety {
            s.check_stop()?;
        }
        let step_screen = client_to_screen_point(hwnd, step.point)?;
        let step_abs = screen_to_virtual_absolute(step_screen, vscreen);
        guard.last_abs = step_abs;
        final_screen = step_screen;
        send_mouse_input(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            step_abs,
        )?;
    }

    if clamped.hold_ms > 0 {
        sleep_checking_stop(clamped.hold_ms, safety)?;
    }

    guard.release()?;
    // Wait briefly for OS queue delivery of the final SendInput step before arming cursor check
    // against where our drag actually left the cursor.
    let settled_end = wait_for_cursor_arrival(final_screen, 60, safety)?;
    if let Some(s) = safety {
        s.set_expected_cursor(Some(settled_end));
    }
    Ok(())
}

/// Polls briefly until `GetCursorPos` reaches within tolerance of `target`, checking non-cursor
/// stop signals (`expected_cursor` stays `None`). Returns the actual cursor pos if arrived, else `target`.
fn wait_for_cursor_arrival(
    target: Point,
    max_wait_ms: u32,
    safety: Option<&Arc<dyn DragSafetyHook>>,
) -> Result<Point> {
    let mut waited = 0u32;
    loop {
        if let Some(s) = safety {
            s.check_stop()?;
        }
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            let actual = Point::new(pt.x, pt.y);
            if !cursor_deviated(Some(target), actual, MAX_CURSOR_DEVIATION_PX) {
                return Ok(actual);
            }
        }
        if waited >= max_wait_ms {
            return Ok(target);
        }
        let slice = (max_wait_ms - waited).min(5);
        std::thread::sleep(Duration::from_millis(slice as u64));
        waited += slice;
    }
}

fn sleep_checking_stop(total_ms: u32, safety: Option<&Arc<dyn DragSafetyHook>>) -> Result<()> {
    let mut remaining = total_ms;
    while remaining > 0 {
        if let Some(s) = safety {
            s.check_stop()?;
        }
        let slice = remaining.min(15);
        std::thread::sleep(Duration::from_millis(slice as u64));
        remaining -= slice;
    }
    if let Some(s) = safety {
        s.check_stop()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_primary_and_negative_virtual_screen_coords_to_absolute() {
        let primary = Rect::new(0, 0, 1920, 1080);
        assert_eq!(
            screen_to_virtual_absolute(Point::new(0, 0), primary),
            (0, 0)
        );
        assert_eq!(
            screen_to_virtual_absolute(Point::new(1919, 1079), primary),
            (65_535, 65_535)
        );

        let multi = Rect::new(-1920, 0, 3840, 1080);
        assert_eq!(
            screen_to_virtual_absolute(Point::new(-1920, 0), multi),
            (0, 0)
        );
        assert_eq!(
            screen_to_virtual_absolute(Point::new(1919, 1079), multi),
            (65_535, 65_535)
        );
        let mid = screen_to_virtual_absolute(Point::new(0, 540), multi);
        assert!((mid.0 - 32_776).abs() <= 2);
        assert!((mid.1 - 32_798).abs() <= 2);
    }
}
