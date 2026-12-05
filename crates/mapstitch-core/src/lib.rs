//! Pure core of Map Stitcher.
//!
//! Talks to the outside world only through the ports in [`ports`]. Adapters live in
//! `mapstitch-win`; the Tauri shell builds [`Capturer`] / [`Stitcher`] with them.
#![forbid(unsafe_code)]

pub mod base64;
pub mod bmp;
pub mod calibration;
pub mod capture;
pub mod drag;
pub mod error;
pub mod frame;
pub mod geometry;
pub mod manifest;
pub mod matching;
pub mod perspective;
pub mod ports;
pub mod preview;
pub mod pyramid;
pub mod recorder;
pub mod run;
pub mod scale;
pub mod settings;
pub mod solver;
pub mod still;
pub mod stitch;
pub mod survey;
pub mod survey_plan;
pub mod tracker;
pub mod window;

pub use base64::encode_base64;
pub use bmp::{decode_bmp, encode_bmp};
pub use calibration::{
    AppConfig, Calibration, DEFAULT_GAME_PROCESS, SavedCalibration, SavedPerspective,
};
pub use capture::{CaptureSummary, Capturer, Ports};
pub use drag::{
    DEFAULT_DRAG_MARGIN_PX, DEFAULT_DRAG_STEP_MS, DragStep, clamp_drag_inside_crop,
    clamp_point_to_rect, generate_drag_steps, inner_crop_bounds, validate_drag_crop,
};
pub use error::{Error, Result};
pub use frame::{Frame, GrayImage};
pub use geometry::{Offset, Point, Rect, Size};
pub use manifest::{Link, Manifest, TileEntry};
pub use matching::{
    DEFAULT_MIN_OVERLAP_FRACTION, OffsetMatch, measure_offset, measure_offset_with_min_overlap,
};
pub use perspective::{Perspective, PerspectiveFit, PointF, fit_perspective_from_frames};
pub use ports::{
    Clock, CoreEvent, Drag, EventSink, FrameSource, Pointer, RecordingStopReason, TileId, TileStore,
};
pub use preview::{MAX_LIVE_PREVIEW_WIDTH, PreviewImage, encode_preview, encode_preview_max_width};
pub use pyramid::{
    MAX_CACHED_SOURCE_TILES, PYRAMID_TILE_SIZE, PyramidReport, dzi_level_count, write_pyramid,
};
pub use recorder::{
    DEFAULT_RECORDING_INTERVAL_MS, DEFAULT_RECORDING_MAX_FRAMES, DEFAULT_STOP_POLL_MS,
    RecordOptions, RecordSummary, record_frames,
};
pub use run::{
    GUESSED_LINK_SCORE, MASKED_ALPHA, RUN_STROKE_FRACTION, RunOptions, RunPhase, RunResult,
    RunState, continue_capture, rebuild_run_state_from_manifest, run_capture, verify_resume_view,
};
pub use scale::{ScaleCheck, ScaleStatus, check_scale};
pub use settings::{CaptureSettings, ZoomLevel};
pub use solver::{LinkResidual, SolveResult, solve_positions};
pub use still::{StillFrame, StillOptions, frame_difference, wait_for_still};
pub use stitch::{StitchReport, StitchSummary, Stitcher};
pub use survey::{
    DEFAULT_EDGE_TOLERANCE_PX, DEFAULT_PREVIEW_INTERVAL_MS, DEFAULT_SURVEY_HOLD_MS,
    DEFAULT_SURVEY_MAX_STROKES, DEFAULT_SURVEY_MOVE_MS, DEFAULT_SURVEY_STROKE_FRACTION, SurveyAxis,
    SurveyPassOptions, SurveyPassResult, SurveyPhase, SurveyStopReason, run_survey_pass,
};
pub use survey_plan::{
    DEFAULT_ESTIMATE_STROKE_MS, DEFAULT_SURVEY_OVERLAP, GridEstimate, SurveyEvaluation,
    SurveyInvalidReason, SurveyRecord, calibration_invalidates_survey, estimate_grid,
    validate_survey_for_window,
};
pub use tracker::{DEFAULT_TRACKER_STILL_THRESHOLD, TrackStep, Tracker, TrackerOptions};
pub use window::WindowInfo;
