//! Pure core of Map Stitcher.
//!
//! Talks to the outside world only through the ports in [`ports`]. Adapters live in
//! `mapstitch-win`; the Tauri shell builds [`Capturer`] / [`Stitcher`] with them.
#![forbid(unsafe_code)]

pub mod bmp;
pub mod capture;
pub mod error;
pub mod frame;
pub mod geometry;
pub mod manifest;
pub mod matching;
pub mod ports;
pub mod pyramid;
pub mod settings;
pub mod solver;
pub mod stitch;
pub mod window;

pub use bmp::encode_bmp;
pub use capture::{CaptureSummary, Capturer, Ports};
pub use error::{Error, Result};
pub use frame::{Frame, GrayImage};
pub use geometry::{Offset, Point, Rect, Size};
pub use manifest::{Link, Manifest, TileEntry};
pub use matching::{OffsetMatch, measure_offset};
pub use ports::{Clock, CoreEvent, Drag, EventSink, FrameSource, Pointer, TileId, TileStore};
pub use pyramid::{
    MAX_CACHED_SOURCE_TILES, PYRAMID_TILE_SIZE, PyramidReport, dzi_level_count, write_pyramid,
};
pub use settings::{CaptureSettings, ZoomLevel};
pub use solver::{LinkResidual, SolveResult, solve_positions};
pub use stitch::{StitchReport, StitchSummary, Stitcher};
pub use window::WindowInfo;
