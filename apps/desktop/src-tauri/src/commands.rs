//! Tauri commands: thin wrappers that build the core with adapters and call it.
//! Names and argument shapes are the contract in `apps/desktop/src/lib/ipc.ts`.

use mapstitch_core::{
    CaptureSettings, CaptureSummary, Capturer, Error, Rect, WindowInfo, ZoomLevel,
};
use serde::{Deserialize, Serialize};

/// Error DTO for the UI: a stable `code` it translates, plus an English message for logs.
#[derive(Debug, Serialize)]
pub struct CommandError {
    code: &'static str,
    message: String,
}

impl From<Error> for CommandError {
    fn from(e: Error) -> Self {
        Self {
            code: e.code(),
            message: e.to_string(),
        }
    }
}

type CmdResult<T> = Result<T, CommandError>;

#[tauri::command]
pub fn list_windows() -> CmdResult<Vec<WindowInfo>> {
    Ok(mapstitch_win::list_windows()?)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(dead_code, reason = "calibration is built in phase 2")]
pub struct CalibrationInput {
    window_id: String,
    level: ZoomLevel,
    crop: Rect,
}

#[tauri::command]
pub fn save_calibration(input: CalibrationInput) -> CmdResult<()> {
    let _ = input;
    Err(Error::NotImplemented("calibration").into())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartCaptureInput {
    #[expect(dead_code, reason = "adapters are built in phases 2–3")]
    window_id: String,
    settings: CaptureSettings,
}

#[tauri::command]
pub fn start_capture(input: StartCaptureInput) -> CmdResult<CaptureSummary> {
    let _capturer = Capturer::new(input.settings)?;
    Err(Error::NotImplemented("capture").into())
}

#[tauri::command]
pub fn stop_capture() -> CmdResult<()> {
    Err(Error::NotImplemented("stop capture").into())
}

#[tauri::command]
pub fn stitch(capture_id: String) -> CmdResult<()> {
    let _ = capture_id;
    Err(Error::NotImplemented("stitch").into())
}

#[tauri::command]
pub fn open_output(capture_id: String) -> CmdResult<()> {
    let _ = capture_id;
    Err(Error::NotImplemented("open output").into())
}
