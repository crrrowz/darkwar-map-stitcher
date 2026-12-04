//! Tauri commands: thin wrappers that build the core with adapters and call it.
//! Names and argument shapes are the contract in `apps/desktop/src/lib/ipc.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mapstitch_core::{
    AppConfig, Calibration, CaptureSettings, CaptureSummary, Capturer, Error, FrameSource,
    RecordOptions, Rect, SavedPerspective, Size, StillOptions, StitchSummary, Stitcher, WindowInfo,
    ZoomLevel, encode_bmp, encode_preview, fit_perspective_from_frames, record_frames,
    wait_for_still,
};
use mapstitch_win::{
    DiskTileStore, SystemClock, ViewerConfig, ViewerLayer, WinFrameSource, decode_manifest_json,
    install_viewer, load_recording_frames, open_in_browser, resolve_recording_folder,
    validate_capture_id,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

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

#[tauri::command]
pub fn find_game(process_name: String) -> CmdResult<Option<WindowInfo>> {
    Ok(mapstitch_win::find_game(&process_name)?)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    game_process_name: String,
    test_frame_level: Option<ZoomLevel>,
}

#[tauri::command]
pub fn get_settings(app: AppHandle, window_title: Option<String>) -> CmdResult<AppSettings> {
    let config = load_app_config(&app)?;
    let level = config.effective_test_frame_level(window_title.as_deref());
    Ok(AppSettings {
        game_process_name: config.game_process_name,
        test_frame_level: Some(level),
    })
}

#[tauri::command]
pub fn save_settings(app: AppHandle, settings: AppSettings) -> CmdResult<AppSettings> {
    let trimmed = settings.game_process_name.trim().to_string();
    if trimmed.is_empty() {
        return Err(Error::Invalid("game process name must not be empty".into()).into());
    }
    let mut config = load_app_config(&app)?;
    config.game_process_name = trimmed.clone();
    if let Some(level) = settings.test_frame_level {
        config.test_frame_level = Some(level);
    }
    save_app_config(&app, &config)?;
    let effective = config.effective_test_frame_level(None);
    Ok(AppSettings {
        game_process_name: trimmed,
        test_frame_level: Some(effective),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestFrameResult {
    path: String,
    width: u32,
    height: u32,
    waited_ms: Option<u64>,
}

#[tauri::command]
pub async fn save_test_frame(
    app: AppHandle,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<TestFrameResult> {
    tauri::async_runtime::spawn_blocking(move || save_test_frame_sync(&app, window_id, level))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("capture task failed: {e}"),
        })?
}

fn save_test_frame_sync(
    app: &AppHandle,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<TestFrameResult> {
    let mut source = WinFrameSource {
        window_id: window_id.clone(),
    };
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&window_id)?;
    let mut config = load_app_config(app)?;
    if config.test_frame_level != Some(level) {
        config.test_frame_level = Some(level);
        save_app_config(app, &config)?;
    }
    let fitting = config.calibration_for_test_frame(&window_title, level, client_size);

    let (frame, waited_ms) = if let Some(cal) = fitting {
        let clock = SystemClock::new();
        let still = wait_for_still(&mut source, cal.crop, &clock, StillOptions::default())?;
        (still.frame, Some(still.waited_ms))
    } else {
        let region = Rect::new(0, 0, client_size.width, client_size.height);
        (source.grab(region)?, None)
    };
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
        waited_ms,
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

fn config_path(app: &AppHandle) -> mapstitch_core::Result<std::path::PathBuf> {
    Ok(paths::config_dir(app)?.join("calibration.json"))
}

fn load_app_config(app: &AppHandle) -> mapstitch_core::Result<AppConfig> {
    let path = config_path(app)?;
    match std::fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw)
            .map_err(|e| Error::Port(format!("parse calibration config failed: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(AppConfig::default()),
        Err(e) => Err(Error::Port(format!("read calibration config failed: {e}"))),
    }
}

fn save_app_config(app: &AppHandle, config: &AppConfig) -> mapstitch_core::Result<()> {
    let dir = paths::config_dir(app)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::Port(format!("create config directory failed: {e}")))?;
    let path = dir.join("calibration.json");
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| Error::Port(format!("serialize calibration config failed: {e}")))?;
    std::fs::write(&path, json)
        .map_err(|e| Error::Port(format!("write calibration config failed: {e}")))?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationInput {
    window_id: String,
    level: ZoomLevel,
    crop: Rect,
}

#[tauri::command]
pub fn save_calibration(app: AppHandle, input: CalibrationInput) -> CmdResult<()> {
    let source = WinFrameSource {
        window_id: input.window_id.clone(),
    };
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&input.window_id)?;
    let calibration = Calibration {
        client_size,
        level: input.level,
        crop: input.crop,
    };
    let mut config = load_app_config(&app)?;
    config.upsert_calibration(window_title, calibration)?;
    save_app_config(&app, &config)?;
    Ok(())
}

#[tauri::command]
pub fn load_calibration(
    app: AppHandle,
    window_title: String,
    level: ZoomLevel,
) -> CmdResult<Option<Calibration>> {
    let config = load_app_config(&app)?;
    Ok(config.find_calibration(&window_title, level))
}

#[tauri::command]
pub async fn fit_perspective(
    app: AppHandle,
    folder: String,
    level: ZoomLevel,
) -> CmdResult<SavedPerspective> {
    tauri::async_runtime::spawn_blocking(move || fit_perspective_sync(&app, folder, level))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("fit perspective task failed: {e}"),
        })?
}

fn fit_perspective_sync(
    app: &AppHandle,
    folder: String,
    level: ZoomLevel,
) -> CmdResult<SavedPerspective> {
    let recordings_root = paths::recordings_dir();
    let folder_path = resolve_recording_folder(&recordings_root, &folder)?;
    let frames = load_recording_frames(&folder_path)?;
    let crop_size = frames[0].size();
    let fit = fit_perspective_from_frames(&frames)?;

    let mut config = load_app_config(app)?;
    let client_size = config
        .calibrations
        .iter()
        .rev()
        .find(|c| c.calibration.level == level && c.calibration.crop.size == crop_size)
        .map(|c| c.calibration.client_size)
        .unwrap_or(crop_size);

    let recording_folder = folder_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .unwrap_or(folder);

    let saved = SavedPerspective {
        level,
        client_size,
        crop_size,
        perspective: fit.perspective,
        measured_at: mapstitch_win::local_timestamp_compact(),
        recording_folder,
        rms_after_px: fit.rms_after_px,
        max_after_px: fit.max_after_px,
    };
    config.upsert_perspective(saved.clone())?;
    save_app_config(app, &config)?;
    Ok(saved)
}

#[tauri::command]
pub fn load_perspective(
    app: AppHandle,
    level: ZoomLevel,
    client_size: Option<Size>,
) -> CmdResult<Option<SavedPerspective>> {
    let config = load_app_config(&app)?;
    Ok(config.find_perspective(level, client_size).cloned())
}

/// Holds the active background frame-recorder session, if one is running.
#[derive(Default)]
pub struct RecorderState(Arc<Mutex<Option<Arc<AtomicBool>>>>);

struct ActiveRecordingGuard {
    slot: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl Drop for ActiveRecordingGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.slot.lock() {
            *guard = None;
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRecordingResult {
    folder: String,
}

fn level_tag(level: ZoomLevel) -> &'static str {
    match level {
        ZoomLevel::L1 => "L1",
        ZoomLevel::L2 => "L2",
    }
}

#[tauri::command]
pub fn start_recording(
    app: AppHandle,
    state: State<'_, RecorderState>,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<StartRecordingResult> {
    {
        let guard = state
            .0
            .lock()
            .map_err(|_| Error::Port("recorder state lock poisoned".into()))?;
        if guard.is_some() {
            return Err(Error::Invalid("recording is already running".into()).into());
        }
    }

    let source = WinFrameSource {
        window_id: window_id.clone(),
    };
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&window_id)?;
    let mut config = load_app_config(&app)?;
    if config.test_frame_level != Some(level) {
        config.test_frame_level = Some(level);
        save_app_config(&app, &config)?;
    }

    let cal = config
        .calibration_for_test_frame(&window_title, level, client_size)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "no fitting {} calibration for window '{}'",
                level_tag(level),
                window_title
            ))
        })?;

    let folder_name = format!(
        "{}_{}",
        mapstitch_win::local_timestamp_compact(),
        level_tag(level)
    );
    let folder_path = paths::recordings_dir().join(&folder_name);
    std::fs::create_dir_all(&folder_path)
        .map_err(|e| Error::Port(format!("create recording directory failed: {e}")))?;
    let folder_display = folder_path.display().to_string();

    let stop_flag = Arc::new(AtomicBool::new(false));
    {
        let mut guard = state
            .0
            .lock()
            .map_err(|_| Error::Port("recorder state lock poisoned".into()))?;
        if guard.is_some() {
            return Err(Error::Invalid("recording is already running".into()).into());
        }
        *guard = Some(Arc::clone(&stop_flag));
    }

    let slot = Arc::clone(&state.0);
    let thread_folder = folder_display.clone();
    std::thread::Builder::new()
        .name("frame-recorder".into())
        .spawn(move || {
            let _guard = ActiveRecordingGuard { slot };
            let mut frames = WinFrameSource { window_id };
            let mut store = DiskTileStore::new(folder_path);
            let clock = SystemClock::new();
            let sink = TauriEventSink(app);
            let opts = RecordOptions::new(cal.crop, thread_folder);
            if let Err(e) = record_frames(&mut frames, &mut store, &clock, &sink, &stop_flag, &opts)
            {
                eprintln!("recording loop failed: {e}");
            }
        })
        .map_err(|e| {
            if let Ok(mut guard) = state.0.lock() {
                *guard = None;
            }
            Error::Port(format!("spawn recorder thread failed: {e}"))
        })?;

    Ok(StartRecordingResult {
        folder: folder_display,
    })
}

#[tauri::command]
pub fn stop_recording(state: State<'_, RecorderState>) -> CmdResult<()> {
    let guard = state
        .0
        .lock()
        .map_err(|_| Error::Port("recorder state lock poisoned".into()))?;
    if let Some(flag) = guard.as_ref() {
        flag.store(true, Ordering::SeqCst);
    }
    Ok(())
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
