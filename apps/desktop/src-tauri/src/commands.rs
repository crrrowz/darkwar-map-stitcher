//! Tauri commands: thin wrappers that build the core with adapters and call it.
//! Names and argument shapes are the contract in `apps/desktop/src/lib/ipc.ts`.

use mapstitch_core::{
    CaptureSettings, CaptureSummary, Capturer, Error, FrameSource, Rect, Size, WindowInfo,
    ZoomLevel, encode_bmp, encode_preview,
};
use mapstitch_win::WinFrameSource;
use serde::{Deserialize, Serialize};

use crate::paths;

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestFrameResult {
    path: String,
    width: u32,
    height: u32,
}

#[tauri::command]
pub async fn save_test_frame(window_id: String) -> CmdResult<TestFrameResult> {
    tauri::async_runtime::spawn_blocking(move || save_test_frame_sync(window_id))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("capture task failed: {e}"),
        })?
}

fn save_test_frame_sync(window_id: String) -> CmdResult<TestFrameResult> {
    let mut source = WinFrameSource { window_id };
    let client_size = source.client_size()?;
    let region = Rect::new(0, 0, client_size.width, client_size.height);
    let frame = source.grab(region)?;
    let bmp_bytes = encode_bmp(&frame);

    let debug_dir = paths::output_dir().join("debug");
    std::fs::create_dir_all(&debug_dir)
        .map_err(|e| Error::Port(format!("create output directory failed: {e}")))?;

    let file_path = debug_dir.join(format!("{}.bmp", mapstitch_win::local_timestamp_compact()));
    std::fs::write(&file_path, bmp_bytes)
        .map_err(|e| Error::Port(format!("write BMP file failed: {e}")))?;

    Ok(TestFrameResult {
        path: file_path.display().to_string(),
        width: frame.size().width,
        height: frame.size().height,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewResult {
    data_url: String,
    width: u32,
    height: u32,
    scale: u32,
    client_size: Size,
}

#[tauri::command]
pub async fn capture_preview(window_id: String) -> CmdResult<PreviewResult> {
    tauri::async_runtime::spawn_blocking(move || capture_preview_sync(window_id))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("preview task failed: {e}"),
        })?
}

fn capture_preview_sync(window_id: String) -> CmdResult<PreviewResult> {
    let mut source = WinFrameSource { window_id };
    let client_size = source.client_size()?;
    let region = Rect::new(0, 0, client_size.width, client_size.height);
    let frame = source.grab(region)?;
    let preview = encode_preview(&frame)?;
    Ok(PreviewResult {
        data_url: preview.data_url,
        width: preview.width,
        height: preview.height,
        scale: preview.scale,
        client_size: preview.client_size,
    })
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
