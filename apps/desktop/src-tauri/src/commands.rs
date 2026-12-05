//! Tauri commands: thin wrappers that build the core with adapters and call it.
//! Names and argument shapes are the contract in `apps/desktop/src/lib/ipc.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mapstitch_core::{
    AppConfig, Calibration, CoreEvent, DEFAULT_SURVEY_OVERLAP, Error, EventSink, Frame,
    FrameSource, GridEstimate, Link, MAX_LIVE_PREVIEW_WIDTH, Manifest, RUN_STROKE_FRACTION,
    RecordOptions, Rect, RunOptions, RunResult, RunState, SavedPerspective, Size, StillOptions,
    StitchSummary, Stitcher, SurveyAxis, SurveyInvalidReason, SurveyPassOptions, SurveyRecord,
    SurveyStopReason, TileStore, WindowInfo, ZoomLevel, continue_capture as core_continue_capture,
    decode_bmp, encode_bmp, encode_preview, encode_preview_max_width, estimate_grid,
    fit_perspective_from_frames, rebuild_run_state_from_manifest, record_frames, run_capture,
    run_survey_pass, validate_survey_for_window, verify_resume_view, wait_for_still,
};
use mapstitch_win::{
    CaptureManifest, DiskTileStore, SafetyStopReason, SystemClock, ViewerConfig, ViewerLayer,
    WinFrameSource, WinPointer, WinSafetyMonitor, decode_manifest_json, encode_manifest_json,
    focus_window_once, install_viewer, load_recording_frames, open_in_browser,
    resolve_recording_folder, validate_capture_id,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumableRunInfo {
    capture_id: String,
    level: ZoomLevel,
    keyframes: u32,
    rows: u32,
    current_row: u32,
    next_col: u32,
    forward: bool,
    reason: SurveyStopReason,
    stop_detail: Option<String>,
    rebuilt_from_manifest: bool,
}

/// Forwards run events to the UI while enriching `RunFinished` with the safety monitor's
/// diagnostic detail (e.g., cursor expected/actual coordinates on false-move investigation).
struct RunEventSink {
    app: AppHandle,
    safety: Arc<WinSafetyMonitor>,
}

impl EventSink for RunEventSink {
    fn emit(&self, mut event: CoreEvent) {
        if let CoreEvent::RunFinished {
            reason,
            ref mut detail,
            complete,
            rows,
            keyframes,
        } = event
        {
            if detail.is_none() {
                *detail = self.safety.last_stop_detail();
            }
            eprintln!(
                "[run] finished reason={reason:?} complete={complete} rows={rows} keyframes={keyframes} detail={}",
                detail.as_deref().unwrap_or("-")
            );
        }
        TauriEventSink(self.app.clone()).emit(event);
    }
}

fn is_capture_folder_for_level(name: &str, level: ZoomLevel) -> bool {
    let suffix = format!("_{}", level_tag(level));
    name.ends_with(&suffix) && name.len() > suffix.len() && name.as_bytes()[0].is_ascii_digit()
}

fn manifest_looks_partial(manifest: &Manifest) -> bool {
    let Some(max_row) = manifest.tiles.iter().map(|t| t.id.row).max() else {
        return false;
    };
    if max_row == 0 {
        return false;
    }
    let last_count = manifest
        .tiles
        .iter()
        .filter(|t| t.id.row == max_row)
        .count();
    let prev_count = manifest
        .tiles
        .iter()
        .filter(|t| t.id.row == max_row - 1)
        .count();
    prev_count >= 2 && last_count < prev_count
}

fn find_calibration_for_resume(
    config: &AppConfig,
    window_title: &str,
    level: ZoomLevel,
    client_size: Size,
) -> Option<Calibration> {
    if let Some(cal) = config.calibration_for_test_frame(window_title, level, client_size) {
        return Some(cal);
    }
    config
        .calibrations
        .iter()
        .rfind(|entry| entry.calibration.level == level && entry.calibration.fits(client_size))
        .map(|entry| entry.calibration)
}

fn latest_capture_for_level(
    output_dir: &std::path::Path,
    level: ZoomLevel,
) -> Option<(String, std::path::PathBuf)> {
    let entries = std::fs::read_dir(output_dir).ok()?;
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_capture_folder_for_level(&name, level) || !path.join("manifest.json").is_file() {
                return None;
            }
            Some((name, path))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

fn load_manifest_doc(capture_dir: &std::path::Path) -> mapstitch_core::Result<CaptureManifest> {
    let raw = std::fs::read_to_string(capture_dir.join("manifest.json"))
        .map_err(|e| Error::Port(format!("read manifest.json failed: {e}")))?;
    decode_manifest_json(&raw)
}

fn load_resumable_state(
    capture_dir: &std::path::Path,
    config: &AppConfig,
    window_title: &str,
    client_size: Size,
    level: ZoomLevel,
) -> mapstitch_core::Result<Option<(CaptureManifest, RunState, bool)>> {
    let doc = load_manifest_doc(capture_dir)?;
    if doc.manifest.tiles.is_empty() || doc.manifest.level != level {
        return Ok(None);
    }
    let state_path = capture_dir.join("run-state.json");
    if state_path.is_file() {
        let raw = std::fs::read_to_string(&state_path)
            .map_err(|e| Error::Port(format!("read run-state.json failed: {e}")))?;
        let state: RunState = serde_json::from_str(&raw)
            .map_err(|e| Error::Invalid(format!("parse run-state.json failed: {e}")))?;
        if state.complete || state.level != level {
            return Ok(None);
        }
        return Ok(Some((doc, state, false)));
    }
    if !manifest_looks_partial(&doc.manifest) {
        return Ok(None);
    }
    let Some(cal) = find_calibration_for_resume(config, window_title, level, client_size) else {
        return Ok(None);
    };
    let perspective = config
        .find_perspective(level, Some(client_size))
        .filter(|p| p.crop_size == cal.crop.size)
        .map(|p| p.perspective);
    let state = rebuild_run_state_from_manifest(
        &doc.manifest,
        &doc.links,
        cal.crop,
        perspective,
        RUN_STROKE_FRACTION,
    )?;
    Ok(Some((doc, state, true)))
}

struct RunCheckpointWriter {
    capture_dir: std::path::PathBuf,
    store: DiskTileStore,
    backup_manifest_first: bool,
    manifest_date: String,
    safety: Arc<WinSafetyMonitor>,
}

impl RunCheckpointWriter {
    fn write(
        &mut self,
        manifest: &Manifest,
        links: &[Link],
        state: &RunState,
    ) -> mapstitch_core::Result<()> {
        if self.backup_manifest_first {
            let backup = self.capture_dir.join("manifest.before-continue.json");
            let manifest_path = self.capture_dir.join("manifest.json");
            if !backup.exists() && manifest_path.is_file() {
                std::fs::copy(&manifest_path, &backup)
                    .map_err(|e| Error::Port(format!("backup manifest.json failed: {e}")))?;
            }
        }
        let doc = CaptureManifest {
            date: Some(self.manifest_date.clone()),
            manifest: manifest.clone(),
            links: links.to_vec(),
        };
        self.store
            .write_file("manifest.json", encode_manifest_json(&doc).as_bytes())?;
        let mut state_doc = state.clone();
        if state_doc.stop_detail.is_none() {
            state_doc.stop_detail = self.safety.last_stop_detail();
        }
        let state_json = serde_json::to_string_pretty(&state_doc)
            .map_err(|e| Error::Port(format!("serialize run-state.json failed: {e}")))?;
        self.store
            .write_file("run-state.json", state_json.as_bytes())
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_capture_and_stitch(
    app: &AppHandle,
    config: &mut AppConfig,
    level: ZoomLevel,
    client_size: Size,
    crop_size: Size,
    date: &str,
    capture_id: &str,
    capture_dir: std::path::PathBuf,
    sink: &RunEventSink,
    res: mapstitch_core::Result<RunResult>,
) {
    match res {
        Ok(run) => {
            if run.perspective_fitted
                && let Some(p) = run.perspective
            {
                let saved = SavedPerspective {
                    level,
                    client_size,
                    crop_size,
                    perspective: p,
                    measured_at: date.to_string(),
                    recording_folder: format!("run {capture_id}"),
                    rms_after_px: 0.0,
                    max_after_px: 0.0,
                };
                if config.upsert_perspective(saved).is_ok()
                    && let Err(e) = save_app_config(app, config)
                {
                    eprintln!("failed to save fitted perspective: {e}");
                }
            }
            if run.keyframes > 0 {
                let event = match stitch_folder(capture_dir, capture_id, sink) {
                    Ok(summary) => CoreEvent::MapReady {
                        capture_id: capture_id.to_string(),
                        width: summary.width,
                        height: summary.height,
                        keyframes: run.keyframes,
                        error: None,
                    },
                    Err(e) => CoreEvent::MapReady {
                        capture_id: capture_id.to_string(),
                        width: 0,
                        height: 0,
                        keyframes: run.keyframes,
                        error: Some(e.to_string()),
                    },
                };
                sink.emit(event);
            }
        }
        Err(e) => {
            eprintln!("capture run failed: {e}");
            sink.emit(CoreEvent::RunFinished {
                reason: SurveyStopReason::Error,
                detail: Some(e.to_string()),
                complete: false,
                rows: 0,
                keyframes: 0,
            });
        }
    }
}

#[tauri::command]
pub fn start_capture(
    app: AppHandle,
    state: State<'_, SurveyState>,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<String> {
    stop_preview_and_wait(&state.0)?;
    {
        let mut mgr = state
            .0
            .lock()
            .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
        reap_finished_survey(&mut mgr);
        if mgr.survey_stop.is_some() {
            return Err(Error::Invalid("a survey or run is already running".into()).into());
        }
    }

    let source = WinFrameSource::new(window_id.clone());
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&window_id)?;
    let mut config = load_app_config(&app)?;
    let cal = config
        .calibration_for_test_frame(&window_title, level, client_size)
        .ok_or_else(|| {
            Error::Invalid(format!(
                "no fitting {} calibration for window '{}'",
                level_tag(level),
                window_title
            ))
        })?;
    let perspective = config
        .find_perspective(level, Some(client_size))
        .filter(|p| p.crop_size == cal.crop.size)
        .map(|p| p.perspective);
    // Progress "keyframe 12 / 30" from the survey when one fits (optional, D22).
    let estimate = load_survey_record(&app, level)?
        .filter(|s| s.window_title == window_title && s.client_size == client_size)
        .and_then(|s| {
            estimate_grid(
                s.width_px?,
                s.height_px?,
                cal.crop,
                DEFAULT_SURVEY_OVERLAP,
                s.avg_stroke_ms(),
            )
            .ok()
        })
        .map(|g| g.keyframes);

    let date = mapstitch_win::local_timestamp_compact();
    let capture_id = format!("{date}_{}", level_tag(level));
    validate_capture_id(&capture_id)?;
    let capture_dir = paths::output_dir().join(&capture_id);
    std::fs::create_dir_all(&capture_dir)
        .map_err(|e| Error::Port(format!("create output folder failed: {e}")))?;

    focus_window_once(&window_id)?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let safety = WinSafetyMonitor::start(&window_id, Arc::clone(&stop_flag))?;

    let thread_stop = Arc::clone(&stop_flag);
    let state_arc = Arc::clone(&state.0);
    let id_for_thread = capture_id.clone();
    let handle = std::thread::Builder::new()
        .name("capture-runner".into())
        .spawn(move || {
            let capture_id = id_for_thread;
            let mut frames = WinFrameSource::new(window_id.clone());
            let safety_hook: Arc<dyn mapstitch_win::DragSafetyHook> = safety.clone();
            let mut pointer = WinPointer::with_crop(window_id, cal.crop).with_safety(safety_hook);
            let clock = SystemClock::new();
            let sink = RunEventSink {
                app: app.clone(),
                safety: safety.clone(),
            };
            let mut store = DiskTileStore::new(capture_dir.clone());
            let mut opts = RunOptions::new(cal.crop, level);
            opts.perspective = perspective;
            opts.estimate_keyframes = estimate;
            let stop_check = || safety.check_reason().map(map_safety_reason);

            let mut cp = RunCheckpointWriter {
                capture_dir: capture_dir.clone(),
                store: DiskTileStore::new(capture_dir.clone()),
                backup_manifest_first: false,
                manifest_date: date.clone(),
                safety: safety.clone(),
            };
            let mut checkpoint = |m: &Manifest, l: &[Link], st: &RunState| cp.write(m, l, st);

            let res = run_capture(
                &mut frames,
                &mut pointer,
                &mut store,
                &clock,
                &sink,
                &stop_check,
                &mut checkpoint,
                &opts,
            );
            finish_capture_and_stitch(
                &app,
                &mut config,
                level,
                client_size,
                cal.crop.size,
                &date,
                &capture_id,
                capture_dir,
                &sink,
                res,
            );
            drop(safety);

            if let Ok(mut mgr) = state_arc.lock() {
                mgr.survey_stop = None;
            }
        })
        .map_err(|e| Error::Port(format!("spawn capture thread failed: {e}")))?;

    let mut mgr = state
        .0
        .lock()
        .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
    mgr.survey_stop = Some(thread_stop);
    mgr.survey_join = Some(handle);
    Ok(capture_id)
}

#[tauri::command]
pub async fn get_resumable_run(
    app: AppHandle,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<Option<ResumableRunInfo>> {
    tauri::async_runtime::spawn_blocking(move || get_resumable_run_sync(app, window_id, level))
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("get_resumable_run task failed: {e}"),
        })?
}

fn get_resumable_run_sync(
    app: AppHandle,
    window_id: String,
    level: ZoomLevel,
) -> CmdResult<Option<ResumableRunInfo>> {
    let Some((capture_id, capture_dir)) = latest_capture_for_level(&paths::output_dir(), level)
    else {
        return Ok(None);
    };
    let source = WinFrameSource::new(window_id.clone());
    let client_size = source.client_size()?;
    let window_title = mapstitch_win::window_title(&window_id)?;
    let config = load_app_config(&app)?;
    let Some((doc, run_state, rebuilt)) =
        load_resumable_state(&capture_dir, &config, &window_title, client_size, level)?
    else {
        return Ok(None);
    };
    Ok(Some(ResumableRunInfo {
        capture_id,
        level: run_state.level,
        keyframes: doc.manifest.tiles.len() as u32,
        rows: run_state.current_row + 1,
        current_row: run_state.current_row,
        next_col: run_state.next_col,
        forward: run_state.forward,
        reason: run_state.reason,
        stop_detail: run_state.stop_detail,
        rebuilt_from_manifest: rebuilt,
    }))
}

#[tauri::command]
pub async fn continue_capture(
    app: AppHandle,
    state: State<'_, SurveyState>,
    window_id: String,
    level: ZoomLevel,
    capture_id: String,
) -> CmdResult<String> {
    validate_capture_id(&capture_id)?;
    let capture_dir = paths::output_dir().join(&capture_id);
    if !capture_dir.is_dir() {
        return Err(Error::Invalid(format!(
            "capture folder not found: {}",
            capture_dir.display()
        ))
        .into());
    }

    stop_preview_and_wait(&state.0)?;
    {
        let mut mgr = state
            .0
            .lock()
            .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
        reap_finished_survey(&mut mgr);
        if mgr.survey_stop.is_some() {
            return Err(Error::Invalid("a survey or run is already running".into()).into());
        }
    }

    let app_probe = app.clone();
    let wid_probe = window_id.clone();
    let dir_probe = capture_dir.clone();
    let (client_size, window_title, mut config, doc, run_state) =
        tauri::async_runtime::spawn_blocking(move || -> CmdResult<_> {
            let mut source = WinFrameSource::new(wid_probe.clone());
            let client_size = source.client_size()?;
            let window_title = mapstitch_win::window_title(&wid_probe)?;
            let config = load_app_config(&app_probe)?;
            let (doc, run_state, _) =
                load_resumable_state(&dir_probe, &config, &window_title, client_size, level)?
                    .ok_or_else(|| Error::Invalid("no incomplete run found to continue".into()))?;

            // Grab & verify live game view matches `last_keyframe` BEFORE writing or moving anything.
            let tile_store = DiskTileStore::new(dir_probe);
            let last_saved = tile_store.read_tile(run_state.last_keyframe)?;
            let current_raw = source.grab(run_state.crop)?;
            verify_resume_view(&last_saved, &current_raw, run_state.perspective.as_ref())?;
            Ok((client_size, window_title, config, doc, run_state))
        })
        .await
        .map_err(|e| CommandError {
            code: "port",
            message: format!("continue preflight failed: {e}"),
        })??;

    let estimate = load_survey_record(&app, level)?
        .filter(|s| s.window_title == window_title && s.client_size == client_size)
        .and_then(|s| {
            estimate_grid(
                s.width_px?,
                s.height_px?,
                run_state.crop,
                DEFAULT_SURVEY_OVERLAP,
                s.avg_stroke_ms(),
            )
            .ok()
        })
        .map(|g| g.keyframes);

    focus_window_once(&window_id)?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let safety = WinSafetyMonitor::start(&window_id, Arc::clone(&stop_flag))?;

    let thread_stop = Arc::clone(&stop_flag);
    let state_arc = Arc::clone(&state.0);
    let id_for_thread = capture_id.clone();
    let manifest_date = doc.date.clone().unwrap_or_else(|| capture_id.clone());
    let handle = std::thread::Builder::new()
        .name("capture-runner".into())
        .spawn(move || {
            let capture_id = id_for_thread;
            let mut frames = WinFrameSource::new(window_id.clone());
            let safety_hook: Arc<dyn mapstitch_win::DragSafetyHook> = safety.clone();
            let mut pointer =
                WinPointer::with_crop(window_id, run_state.crop).with_safety(safety_hook);
            let clock = SystemClock::new();
            let sink = RunEventSink {
                app: app.clone(),
                safety: safety.clone(),
            };
            let mut store = DiskTileStore::new(capture_dir.clone());
            let mut opts = RunOptions::new(run_state.crop, level);
            opts.perspective = run_state.perspective;
            opts.stroke_fraction = run_state.stroke_fraction;
            opts.estimate_keyframes = estimate;
            let stop_check = || safety.check_reason().map(map_safety_reason);

            let mut cp = RunCheckpointWriter {
                capture_dir: capture_dir.clone(),
                store: DiskTileStore::new(capture_dir.clone()),
                backup_manifest_first: true,
                manifest_date: manifest_date.clone(),
                safety: safety.clone(),
            };
            let mut checkpoint = |m: &Manifest, l: &[Link], st: &RunState| cp.write(m, l, st);

            let res = core_continue_capture(
                &mut frames,
                &mut pointer,
                &mut store,
                &clock,
                &sink,
                &stop_check,
                &mut checkpoint,
                &doc.manifest,
                &doc.links,
                &run_state,
                &opts,
            );
            finish_capture_and_stitch(
                &app,
                &mut config,
                level,
                client_size,
                run_state.crop.size,
                &manifest_date,
                &capture_id,
                capture_dir,
                &sink,
                res,
            );
            drop(safety);

            if let Ok(mut mgr) = state_arc.lock() {
                mgr.survey_stop = None;
            }
        })
        .map_err(|e| Error::Port(format!("spawn continue capture thread failed: {e}")))?;

    let mut mgr = state
        .0
        .lock()
        .map_err(|_| Error::Port("survey state lock poisoned".into()))?;
    mgr.survey_stop = Some(thread_stop);
    mgr.survey_join = Some(handle);
    Ok(capture_id)
}

#[tauri::command]
pub fn stop_capture(state: State<'_, SurveyState>) -> CmdResult<()> {
    stop_survey(state)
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

    let sink = TauriEventSink(app);
    Ok(stitch_folder(capture_dir, &capture_id, &sink)?)
}

/// Stitches one capture folder (manifest.json + tiles) into the pyramid and installs the viewer.
fn stitch_folder(
    capture_dir: std::path::PathBuf,
    capture_id: &str,
    sink: &dyn EventSink,
) -> mapstitch_core::Result<StitchSummary> {
    let mut store = DiskTileStore::new(capture_dir);
    let raw = store.read_file("manifest.json")?;
    let text = String::from_utf8(raw)
        .map_err(|e| Error::Invalid(format!("manifest.json is not UTF-8: {e}")))?;
    let doc = decode_manifest_json(&text)?;

    let report = Stitcher::new().stitch_detailed(&doc.manifest, &doc.links, &mut store, sink)?;

    let date = doc.date.unwrap_or_else(|| capture_id.to_string());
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

#[cfg(test)]
mod tests {
    use super::*;
    use mapstitch_core::{TileEntry, TileId};

    fn make_grid(rows: &[(u32, u32)]) -> Manifest {
        let mut tiles = Vec::new();
        for &(row, cols) in rows {
            for col in 0..cols {
                tiles.push(TileEntry {
                    id: TileId { row, col },
                    file: format!("tiles/r{row:03}_c{col:03}.bmp"),
                });
            }
        }
        Manifest {
            level: ZoomLevel::L2,
            crop_size: Size::new(664, 868),
            tiles,
        }
    }

    #[test]
    fn manifest_looks_partial_detects_short_last_row_like_789_tile_l2_run() {
        let mut counts = vec![(0, 53); 14];
        for (i, pair) in counts.iter_mut().enumerate() {
            pair.0 = i as u32;
        }
        counts.push((14, 47));
        let partial = make_grid(&counts);
        assert!(manifest_looks_partial(&partial));

        let complete = make_grid(&[(0, 7), (1, 7), (2, 7)]);
        assert!(!manifest_looks_partial(&complete));
    }

    #[test]
    fn capture_folder_filter_matches_timestamped_level_folders_only() {
        assert!(is_capture_folder_for_level(
            "20261205-131100_L2",
            ZoomLevel::L2
        ));
        assert!(!is_capture_folder_for_level(
            "20261205-131100_L2",
            ZoomLevel::L1
        ));
        assert!(!is_capture_folder_for_level("debug", ZoomLevel::L2));
        assert!(!is_capture_folder_for_level(
            "synthetic-l2-test_L2",
            ZoomLevel::L2
        ));
    }
}
