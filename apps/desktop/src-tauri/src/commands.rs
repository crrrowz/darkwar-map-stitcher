//! Tauri commands: thin wrappers that build the core with adapters and call it.
//! Names and argument shapes are the contract in `apps/desktop/src/lib/ipc.ts`.

use mapstitch_core::{
    CaptureSettings, CaptureSummary, Capturer, Error, FrameSource, Rect, StitchSummary, Stitcher,
    WindowInfo, ZoomLevel, encode_bmp,
};
use mapstitch_win::{
    DiskTileStore, ViewerConfig, ViewerLayer, WinFrameSource, decode_manifest_json, install_viewer,
    open_in_browser, validate_capture_id,
};
use serde::{Deserialize, Serialize};

use crate::events::TauriEventSink;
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
pub async fn stitch(app: tauri::AppHandle, capture_id: String) -> CmdResult<StitchSummary> {
    tauri::async_runtime::spawn_blocking(move || stitch_sync(app, capture_id))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("stitch task failed: {e}"),
        })?
}

fn stitch_sync(app: tauri::AppHandle, capture_id: String) -> CmdResult<StitchSummary> {
    validate_capture_id(&capture_id)?;
    let capture_dir = paths::output_dir().join(&capture_id);
    if !capture_dir.is_dir() {
        return Err(Error::Invalid(format!(
            "capture folder not found: {}",
            capture_dir.display()
        ))
        .into());
    }

    let mut store = DiskTileStore::new(capture_dir);
    let raw = store.read_file("manifest.json")?;
    let text = String::from_utf8(raw)
        .map_err(|e| Error::Invalid(format!("manifest.json is not UTF-8: {e}")))?;
    let doc = decode_manifest_json(&text)?;

    let sink = TauriEventSink(app);
    let report = Stitcher::new().stitch_detailed(&doc.manifest, &doc.links, &mut store, &sink)?;

    let date = doc.date.unwrap_or(capture_id);
    install_viewer(
        &mut store,
        &ViewerConfig {
            date,
            tile_count: doc.manifest.tiles.len() as u32,
            layers: vec![ViewerLayer {
                level: doc.manifest.level,
                tiles_url: "map_files/".into(),
                format: "jpg".into(),
                tile_size: 256,
                overlap: 0,
                width: report.summary.width,
                height: report.summary.height,
            }],
        },
    )?;

    Ok(report.summary)
}

#[tauri::command]
pub async fn open_output(capture_id: String) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || open_output_sync(capture_id))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("open output task failed: {e}"),
        })?
}

fn open_output_sync(capture_id: String) -> CmdResult<()> {
    validate_capture_id(&capture_id)?;
    let index_path = paths::output_dir().join(&capture_id).join("index.html");
    open_in_browser(&index_path)?;
    Ok(())
}
