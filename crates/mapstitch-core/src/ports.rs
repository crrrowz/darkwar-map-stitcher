//! Ports: the only ways the core reaches the outside world. Adapters live in
//! `mapstitch-win` (capture, input, disk, clock) and in the Tauri shell (events).

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::frame::Frame;
use crate::geometry::{Point, Rect};
use crate::run::RunPhase;
use crate::scale::ScaleStatus;
use crate::survey::{SurveyAxis, SurveyPhase, SurveyStopReason};

/// Grabs the current picture of the game window.
pub trait FrameSource {
    /// A frame of `region`, in the game window's client pixels.
    fn grab(&mut self, region: Rect) -> Result<Frame>;
}

/// One slow map drag: press at `from`, move to `to` over `move_ms`, hold `hold_ms`, release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drag {
    pub from: Point,
    pub to: Point,
    pub move_ms: u32,
    pub hold_ms: u32,
}

/// Drives the mouse inside the game window (D3: dragging the map is the only input allowed).
pub trait Pointer {
    fn drag(&mut self, drag: &Drag) -> Result<()>;
}

/// Grid position of a captured tile in the snake path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TileId {
    pub row: u32,
    pub col: u32,
}

/// Where tiles, the pyramid and the manifest are written. Paths are relative to one
/// capture's output folder; the adapter decides where that folder lives.
pub trait TileStore {
    fn write_tile(&mut self, id: TileId, frame: &Frame) -> Result<()>;
    fn read_tile(&self, id: TileId) -> Result<Frame>;
    fn write_pyramid_tile(&mut self, level: u32, col: u32, row: u32, frame: &Frame) -> Result<()>;
    fn write_file(&mut self, relative_path: &str, bytes: &[u8]) -> Result<()>;
}

/// Time, injected so tests run instantly and deterministically.
pub trait Clock {
    /// Milliseconds since an arbitrary fixed start (monotonic).
    fn now_ms(&self) -> u64;
    fn sleep_ms(&self, ms: u64);
}

/// Why a frame-recording stream finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecordingStopReason {
    Stopped,
    CapReached,
    WindowClosed,
    Error,
}

/// Progress events for the UI. Names match the Tauri events in `src/lib/ipc.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum CoreEvent {
    CaptureProgress {
        rows_done: u32,
        tiles_done: u32,
    },
    CaptureFinished {
        capture_id: String,
        tiles: u32,
    },
    StitchProgress {
        done: u32,
        total: u32,
    },
    RecordingProgress {
        frames: u32,
        folder: String,
    },
    RecordingFinished {
        frames: u32,
        folder: String,
        reason: RecordingStopReason,
    },
    SurveyPreview {
        data_url: String,
        width: u32,
        height: u32,
    },
    SurveyProgress {
        axis: SurveyAxis,
        phase: SurveyPhase,
        strokes: u32,
        last_step_px: i32,
        total_px: u32,
        confident: bool,
    },
    SurveyFinished {
        axis: SurveyAxis,
        reason: SurveyStopReason,
        partial: bool,
        total_px: u32,
        strokes: u32,
        scale_status: Option<ScaleStatus>,
    },
    RunProgress {
        phase: RunPhase,
        row: u32,
        keyframes: u32,
        estimate: Option<u32>,
    },
    RunFinished {
        reason: SurveyStopReason,
        #[serde(default)]
        detail: Option<String>,
        complete: bool,
        rows: u32,
        keyframes: u32,
    },
    /// The shell finished stitching a run's output folder (or failed to: `error`).
    MapReady {
        capture_id: String,
        width: u32,
        height: u32,
        keyframes: u32,
        error: Option<String>,
    },
}

impl CoreEvent {
    /// The event name the shell emits to the UI.
    pub fn name(&self) -> &'static str {
        match self {
            CoreEvent::CaptureProgress { .. } => "capture-progress",
            CoreEvent::CaptureFinished { .. } => "capture-finished",
            CoreEvent::StitchProgress { .. } => "stitch-progress",
            CoreEvent::RecordingProgress { .. } => "recording-progress",
            CoreEvent::RecordingFinished { .. } => "recording-finished",
            CoreEvent::SurveyPreview { .. } => "survey-preview",
            CoreEvent::SurveyProgress { .. } => "survey-progress",
            CoreEvent::SurveyFinished { .. } => "survey-finished",
            CoreEvent::RunProgress { .. } => "run-progress",
            CoreEvent::RunFinished { .. } => "run-finished",
            CoreEvent::MapReady { .. } => "map-ready",
        }
    }
}

pub trait EventSink {
    fn emit(&self, event: CoreEvent);
}
