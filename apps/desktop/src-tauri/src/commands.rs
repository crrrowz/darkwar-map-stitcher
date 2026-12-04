//! Tauri commands: thin wrappers that build the core with adapters and call it.
//! Names and argument shapes are the contract in `apps/desktop/src/lib/ipc.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mapstitch_core::{
    AppConfig, Calibration, CaptureSettings, CaptureSummary, Capturer, CoreEvent,
    DEFAULT_SURVEY_OVERLAP, Error, EventSink, Frame, FrameSource, GridEstimate,
    MAX_LIVE_PREVIEW_WIDTH, RecordOptions, Rect, SavedPerspective, Size, StillOptions,
    StitchSummary, Stitcher, SurveyAxis, SurveyInvalidReason, SurveyPassOptions, SurveyRecord,
    SurveyStopReason, WindowInfo, ZoomLevel, decode_bmp, encode_bmp, encode_preview,
    encode_preview_max_width, fit_perspective_from_frames, record_frames, run_survey_pass,
    validate_survey_for_window, wait_for_still,
};
use mapstitch_win::{
    DiskTileStore, SafetyStopReason, SystemClock, ViewerConfig, ViewerLayer, WinFrameSource,
    WinPointer, WinSafetyMonitor, decode_manifest_json, focus_window_once, install_viewer,
    load_recording_frames, open_in_browser, resolve_recording_folder, validate_capture_id,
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
    let mut source = WinFrameSource::new(window_id.clone());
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
    let mut source = WinFrameSource::new(window_id);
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
    let source = WinFrameSource::new(input.window_id.clone());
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

    let source = WinFrameSource::new(window_id.clone());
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
            let mut frames = WinFrameSource::new(window_id);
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

#[derive(Default)]
struct SurveyManager {
    preview_stop: Option<Arc<AtomicBool>>,
    preview_join: Option<std::thread::JoinHandle<()>>,
    survey_stop: Option<Arc<AtomicBool>>,
    survey_join: Option<std::thread::JoinHandle<()>>,
}

/// Holds the active survey preview stream and survey pass worker.
#[derive(Default)]
pub struct SurveyState(Arc<Mutex<SurveyManager>>);

fn reap_finished_survey(mgr: &mut SurveyManager) {
    if mgr
        .survey_join
        .as_ref()
        .is_some_and(std::thread::JoinHandle::is_finished)
    {
        if let Some(join) = mgr.survey_join.take() {
            let _ = join.join();
        }
        mgr.survey_stop = None;
    }
    if mgr
        .preview_join
        .as_ref()
        .is_some_and(std::thread::JoinHandle::is_finished)
    {
        if let Some(join) = mgr.preview_join.take() {
            let _ = join.join();
        }
        mgr.preview_stop = None;
    }
}

fn stop_preview_and_wait(state: &Arc<Mutex<SurveyManager>>) -> mapstitch_core::Result<()> {
    let join = {
        let mut mgr = state
            .lock()
            .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
        reap_finished_survey(&mut mgr);
        if let Some(flag) = mgr.preview_stop.take() {
            flag.store(true, Ordering::SeqCst);
        }
        mgr.preview_join.take()
    };
    if let Some(handle) = join {
        let _ = handle.join();
    }
    Ok(())
}

fn survey_json_path(
    app: &AppHandle,
    level: ZoomLevel,
) -> mapstitch_core::Result<std::path::PathBuf> {
    Ok(paths::config_dir(app)?.join(format!("survey_{}.json", level_tag(level))))
}

fn survey_ref_filename(level: ZoomLevel) -> String {
    format!("survey_{}_ref.bmp", level_tag(level))
}

fn load_survey_record(
    app: &AppHandle,
    level: ZoomLevel,
) -> mapstitch_core::Result<Option<SurveyRecord>> {
    let path = survey_json_path(app, level)?;
    match std::fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw)
            .map(Some)
            .map_err(|e| Error::Port(format!("parse survey record failed: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Port(format!("read survey record failed: {e}"))),
    }
}

fn save_survey_record(app: &AppHandle, record: &SurveyRecord) -> mapstitch_core::Result<()> {
    let dir = paths::config_dir(app)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::Port(format!("create config directory failed: {e}")))?;
    let path = dir.join(format!("survey_{}.json", level_tag(record.level)));
    let json = serde_json::to_string_pretty(record)
        .map_err(|e| Error::Port(format!("serialize survey record failed: {e}")))?;
    std::fs::write(&path, json)
        .map_err(|e| Error::Port(format!("write survey record failed: {e}")))?;
    Ok(())
}

#[allow(dead_code)] // Run (P3B) uses it for the zoom check at the start corner.
fn load_reference_frame(app: &AppHandle, record: &SurveyRecord) -> Option<Frame> {
    let name = record.reference_frame_file.as_ref()?;
    let path = paths::config_dir(app).ok()?.join(name);
    let bytes = std::fs::read(path).ok()?;
    decode_bmp(&bytes).ok()
}

fn save_reference_frame(
    app: &AppHandle,
    level: ZoomLevel,
    frame: &Frame,
) -> mapstitch_core::Result<String> {
    let dir = paths::config_dir(app)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| Error::Port(format!("create config directory failed: {e}")))?;
    let name = survey_ref_filename(level);
    let path = dir.join(&name);
    let bmp = encode_bmp(frame);
    std::fs::write(&path, bmp)
        .map_err(|e| Error::Port(format!("write reference BMP failed: {e}")))?;
    Ok(name)
}

fn map_safety_reason(reason: SafetyStopReason) -> SurveyStopReason {
    match reason {
        SafetyStopReason::UserRequested => SurveyStopReason::Stopped,
        SafetyStopReason::Hotkey => SurveyStopReason::Hotkey,
        SafetyStopReason::FocusLost => SurveyStopReason::FocusLost,
        SafetyStopReason::CursorMoved => SurveyStopReason::CursorMoved,
        SafetyStopReason::WindowClosed => SurveyStopReason::WindowClosed,
        SafetyStopReason::Error => SurveyStopReason::Error,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyStatusDto {
    pub survey: SurveyRecord,
    pub valid: bool,
    pub invalid_reason: Option<SurveyInvalidReason>,
    pub grid: Option<GridEstimate>,
}

#[tauri::command]
pub fn get_survey(
    app: AppHandle,
    window_title: String,
    level: ZoomLevel,
    client_size: Option<Size>,
    crop: Option<Rect>,
) -> CmdResult<Option<SurveyStatusDto>> {
    let Some(survey) = load_survey_record(&app, level)? else {
        return Ok(None);
    };
    if survey.window_title != window_title {
        return Ok(None);
    }
    let eff_size = client_size.unwrap_or(survey.client_size);
    let eff_crop = crop.unwrap_or(survey.crop);
    let eval = validate_survey_for_window(&survey, eff_size, eff_crop, DEFAULT_SURVEY_OVERLAP)?;
    Ok(Some(SurveyStatusDto {
        survey,
        valid: eval.valid,
        invalid_reason: eval.invalid_reason,
        grid: eval.grid,
    }))
}

#[tauri::command]
pub fn start_survey_preview(
    app: AppHandle,
    state: State<'_, SurveyState>,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<()> {
    stop_preview_and_wait(&state.0)?;
    {
        let mut mgr = state
            .0
            .lock()
            .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
        reap_finished_survey(&mut mgr);
        if mgr.survey_stop.is_some() {
            return Err(Error::Invalid("survey pass is already running".into()).into());
        }
    }

    let source = WinFrameSource::new(window_id.clone());
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&window_id)?;
    let config = load_app_config(&app)?;
    let cal = config
        .calibration_for_test_frame(&window_title, level, client_size)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "no fitting {} calibration for window '{}'",
                level_tag(level),
                window_title
            ))
        })?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop_flag);
    let handle = std::thread::Builder::new()
        .name("survey-preview".into())
        .spawn(move || {
            let mut frames = WinFrameSource::new(window_id);
            let sink = TauriEventSink(app);
            while !thread_stop.load(Ordering::Acquire) {
                match frames.grab(cal.crop) {
                    Ok(frame) => {
                        if let Ok(preview) =
                            encode_preview_max_width(&frame, MAX_LIVE_PREVIEW_WIDTH)
                        {
                            sink.emit(CoreEvent::SurveyPreview {
                                data_url: preview.data_url,
                                width: preview.width,
                                height: preview.height,
                            });
                        }
                    }
                    Err(_) => break,
                }
                for _ in 0..4 {
                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        })
        .map_err(|e| Error::Port(format!("spawn preview thread failed: {e}")))?;

    let mut mgr = state
        .0
        .lock()
        .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
    mgr.preview_stop = Some(stop_flag);
    mgr.preview_join = Some(handle);
    Ok(())
}

#[tauri::command]
pub fn stop_survey_preview(state: State<'_, SurveyState>) -> CmdResult<()> {
    stop_preview_and_wait(&state.0)?;
    Ok(())
}

#[tauri::command]
pub fn start_survey(
    app: AppHandle,
    state: State<'_, SurveyState>,
    window_id: String,
    level: ZoomLevel,
    axis: SurveyAxis,
) -> CmdResult<()> {
    stop_preview_and_wait(&state.0)?;
    {
        let mut mgr = state
            .0
            .lock()
            .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
        reap_finished_survey(&mut mgr);
        if mgr.survey_stop.is_some() {
            return Err(Error::Invalid("survey pass is already running".into()).into());
        }
    }

    let source = WinFrameSource::new(window_id.clone());
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&window_id)?;
    let config = load_app_config(&app)?;
    let cal = config
        .calibration_for_test_frame(&window_title, level, client_size)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "no fitting {} calibration for window '{}'",
                level_tag(level),
                window_title
            ))
        })?;

    let existing = load_survey_record(&app, level)?
        .filter(|s| s.window_title == window_title && s.client_size == client_size);
    // FIX-SURVEY-2: a survey pass is itself the re-measure, so it is never blocked by the old
    // reference frame. That frame shows another spot of a tilted map, so comparing them gave false
    // "zoom changed" stops. The zoom check belongs to Run (P3B), at the same corner as the
    // reference. A width pass starts a new survey and replaces the reference frame.
    let ref_frame: Option<Frame> = None;

    // D21: the game camera is tilted. When a perspective was measured for this level, window size
    // and crop, the survey rectifies frames for exact steps; without one it still runs and stops
    // where the picture stops changing (the total is then marked as estimated).
    let perspective = config
        .find_perspective(level, Some(client_size))
        .filter(|p| p.crop_size == cal.crop.size)
        .map(|p| p.perspective);

    // Bring the game window to the foreground once before starting focus monitoring (D3 allowed).
    focus_window_once(&window_id)?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    let safety = WinSafetyMonitor::start(&window_id, Arc::clone(&stop_flag))?;

    let thread_stop = Arc::clone(&stop_flag);
    let state_arc = Arc::clone(&state.0);
    let handle = std::thread::Builder::new()
        .name("survey-runner".into())
        .spawn(move || {
            let mut frames = WinFrameSource::new(window_id.clone());
            let safety_hook: Arc<dyn mapstitch_win::DragSafetyHook> = safety.clone();
            let mut pointer = WinPointer::with_crop(window_id, cal.crop).with_safety(safety_hook);
            let clock = SystemClock::new();
            let sink = TauriEventSink(app.clone());
            let mut opts = SurveyPassOptions::new(cal.crop, axis);
            opts.perspective = perspective;
            let stop_check = || safety.check_reason().map(map_safety_reason);

            let res = run_survey_pass(
                &mut frames,
                &mut pointer,
                &clock,
                &sink,
                &stop_check,
                ref_frame.as_ref(),
                &opts,
            );
            drop(safety);

            match res {
                Ok(pass) => {
                    if pass.has_measurement
                        || (pass.reference_frame.is_some()
                            && pass.reason != SurveyStopReason::ZoomChanged)
                    {
                        let mut record = existing.unwrap_or(SurveyRecord {
                            window_title,
                            level,
                            client_size,
                            crop: cal.crop,
                            width_px: None,
                            height_px: None,
                            strokes: 0,
                            width_strokes: 0,
                            height_strokes: 0,
                            width_duration_ms: 0,
                            height_duration_ms: 0,
                            width_partial: false,
                            height_partial: false,
                            reference_frame_file: None,
                            date: mapstitch_win::local_timestamp_compact(),
                        });
                        record.crop = cal.crop;
                        record.date = mapstitch_win::local_timestamp_compact();

                        if let Some(rf) = pass.reference_frame.as_ref()
                            && (record.reference_frame_file.is_none() || axis == SurveyAxis::Width)
                            && let Ok(name) = save_reference_frame(&app, level, rf)
                        {
                            record.reference_frame_file = Some(name);
                        }

                        if pass.has_measurement {
                            match axis {
                                SurveyAxis::Width => {
                                    record.width_px = Some(pass.total_px);
                                    record.width_strokes = pass.strokes;
                                    record.width_duration_ms = pass.duration_ms;
                                    record.width_partial = pass.partial;
                                }
                                SurveyAxis::Height => {
                                    record.height_px = Some(pass.total_px);
                                    record.height_strokes = pass.strokes;
                                    record.height_duration_ms = pass.duration_ms;
                                    record.height_partial = pass.partial;
                                }
                            }
                            record.strokes =
                                record.width_strokes.saturating_add(record.height_strokes);
                        }

                        if let Err(e) = save_survey_record(&app, &record) {
                            eprintln!("failed to save survey record: {e}");
                        }
                    }
                }
                Err(e) => {
                    eprintln!("survey pass failed: {e}");
                    sink.emit(CoreEvent::SurveyFinished {
                        axis,
                        reason: SurveyStopReason::Error,
                        partial: true,
                        total_px: 0,
                        strokes: 0,
                        scale_status: None,
                    });
                }
            }

            if let Ok(mut mgr) = state_arc.lock() {
                mgr.survey_stop = None;
            }
        })
        .map_err(|e| Error::Port(format!("spawn survey thread failed: {e}")))?;

    let mut mgr = state
        .0
        .lock()
        .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
    mgr.survey_stop = Some(thread_stop);
    mgr.survey_join = Some(handle);
    Ok(())
}

#[tauri::command]
pub fn stop_survey(state: State<'_, SurveyState>) -> CmdResult<()> {
    let guard = state
        .0
        .lock()
        .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
    if let Some(flag) = guard.survey_stop.as_ref() {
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
