//! Pure core of Map Stitcher.
//!
//! Talks to the outside world only through the ports in [`ports`]. Adapters live in
//! `mapstitch-win`; the Tauri shell builds [`Capturer`] / [`Stitcher`] with them.
#![forbid(unsafe_code)]

pub mod base64;
pub mod bmp;
pub mod calibration;
pub mod capture;
pub mod error;
pub mod frame;
pub mod geometry;
pub mod matching;
pub mod ports;
pub mod preview;
pub mod settings;
pub mod still;
pub mod stitch;
pub mod window;

pub use base64::encode_base64;
pub use bmp::encode_bmp;
pub use calibration::{AppConfig, Calibration, DEFAULT_GAME_PROCESS, SavedCalibration};
pub use capture::{CaptureSummary, Capturer, Ports};
pub use error::{Error, Result};
pub use frame::{Frame, GrayImage};
pub use geometry::{Offset, Point, Rect, Size};
pub use matching::{OffsetMatch, measure_offset};
pub use ports::{Clock, CoreEvent, Drag, EventSink, FrameSource, Pointer, TileId, TileStore};
pub use preview::{PreviewImage, encode_preview};
pub use settings::{CaptureSettings, ZoomLevel};
pub use still::{StillFrame, StillOptions, frame_difference, wait_for_still};
pub use stitch::{StitchSummary, Stitcher};
pub use window::WindowInfo;
