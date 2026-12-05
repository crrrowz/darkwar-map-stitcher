//! Full capture run (P3B, D22): one Run press moves to the top-left corner, sweeps the map row by
//! row (right, down, left, down, ...), keeps one keyframe per stroke, and stops a row or the whole
//! run where a stroke no longer changes the picture (the map edge). Keyframes are rectified with
//! the camera tilt (D21, fitted from the first row when none is saved), game banners are masked
//! out, links between neighbours are measured from the images (D10), and the manifest is valid
//! after every row (a stop keeps what was taken).
//!
//! Memory: only the current row's raw keyframes are held; earlier rows are read back from the
//! [`TileStore`] when the next row links to them.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::drag::{DEFAULT_DRAG_MARGIN_PX, inner_crop_bounds};
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::{Offset, Rect, Size};
use crate::manifest::{Link, Manifest, TileEntry};
use crate::matching::{DEFAULT_MIN_OVERLAP_FRACTION, measure_offset_with_min_overlap};
use crate::perspective::{Perspective, PointF, fit_perspective_from_frames};
use crate::ports::{Clock, CoreEvent, Drag, EventSink, FrameSource, Pointer, TileId, TileStore};
use crate::settings::ZoomLevel;
use crate::solver::solve_positions;
use crate::still::{StillOptions, frame_difference};
use crate::survey::{
    DEFAULT_EDGE_UNCHANGED_THRESHOLD, DEFAULT_PREVIEW_INTERVAL_MS, DEFAULT_SURVEY_HOLD_MS,
    DEFAULT_SURVEY_MOVE_MS, SurveyAxis, SurveyPassOptions, SurveyStopReason, build_axis_drag,
    classify_error, picture_unchanged, wait_for_settled_frame,
};

/// Score given to a link built from the stroke length when the images could not be matched.
/// It keeps every keyframe connected for the solver but loses to any measured link.
pub const GUESSED_LINK_SCORE: f32 = 0.02;
/// Stroke length of a run as a share of the crop. Below one half, so every spot of the map is
/// seen by at least two keyframes along a row (an overlay hiding it in one keyframe can be
/// replaced from the other).
pub const RUN_STROKE_FRACTION: f32 = 0.45;
/// Side of the blocks used to find stationary game overlays (banners) between keyframes.
const OVERLAY_BLOCK: u32 = 16;
/// Maximum drift (pixels) allowed between the live view and `last_keyframe` when continuing.
const RESUME_MATCH_TOLERANCE_PX: i32 = 16;

/// Persistent checkpoint state written to `run-state.json` after each row and on any stop so an
/// interrupted run can resume in the same folder cleanly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunState {
    pub version: u32,
    pub level: ZoomLevel,
    pub crop: Rect,
    pub rectified_size: Size,
    pub perspective: Option<Perspective>,
    pub perspective_fitted: bool,
    pub complete: bool,
    pub reason: SurveyStopReason,
    #[serde(default)]
    pub stop_detail: Option<String>,
    /// Zero-based index of the last / current row (`0, 1, ...`).
    pub current_row: u32,
    /// `true` when `current_row` sweeps right (even rows); `false` when it sweeps left (odd rows).
    pub forward: bool,
    /// Column index to assign to the next newly captured tile in `current_row`.
    pub next_col: u32,
    /// `true` when `current_row` already hit the side wall cleanly and stopped before/while stepping down.
    pub step_down_pending: bool,
    pub stroke_fraction: f32,
    pub step_right: Offset,
    pub step_left: Offset,
    pub step_down: Offset,
    /// Solved `(TileId, Offset)` of tiles in row `current_row - 1` (for vertical links on resume).
    pub prev_row_positions: Vec<(TileId, Offset)>,
    /// Solved `(TileId, Offset)` of tiles already captured in `current_row`.
    pub current_row_positions: Vec<(TileId, Offset)>,
    /// Measured consecutive links inside `current_row` (for row-median consistency on tail tiles).
    pub current_row_links: Vec<(Offset, f32, bool)>,
    /// Last saved tile (what the game window shows when stopped).
    pub last_keyframe: TileId,
    pub guessed_links: u32,
    pub duplicates: u32,
}

/// What the run is doing, for the progress line in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunPhase {
    /// Moving to the top-left corner (no keyframes yet).
    ToCorner,
    /// Sweeping a row and keeping keyframes.
    Capturing,
    /// Rectifying, masking and linking the keyframes of the row just finished.
    Saving,
}

/// Options for [`run_capture`].
#[derive(Debug, Clone, PartialEq)]
pub struct RunOptions {
    pub crop: Rect,
    pub level: ZoomLevel,
    /// Saved camera tilt for this level / window size / crop; fitted from row 0 when `None`.
    pub perspective: Option<Perspective>,
    pub stroke_fraction: f32,
    pub move_ms: u32,
    pub hold_ms: u32,
    pub still_opts: StillOptions,
    pub preview_interval_ms: u64,
    /// Strokes allowed in one row (and to reach the corner) before the run gives up.
    pub max_strokes_per_line: u32,
    pub max_rows: u32,
    /// Expected keyframe count from the survey, for "keyframe 12 / 30" (optional).
    pub estimate_keyframes: Option<u32>,
}

impl RunOptions {
    pub fn new(crop: Rect, level: ZoomLevel) -> Self {
        Self {
            crop,
            level,
            perspective: None,
            stroke_fraction: RUN_STROKE_FRACTION,
            move_ms: DEFAULT_SURVEY_MOVE_MS,
            hold_ms: DEFAULT_SURVEY_HOLD_MS,
            still_opts: StillOptions::default(),
            preview_interval_ms: DEFAULT_PREVIEW_INTERVAL_MS,
            max_strokes_per_line: 250,
            max_rows: 200,
            estimate_keyframes: None,
        }
    }

    fn pass_opts(&self, axis: SurveyAxis) -> SurveyPassOptions {
        let mut o = SurveyPassOptions::new(self.crop, axis);
        o.stroke_fraction = self.stroke_fraction;
        o.move_ms = self.move_ms;
        o.hold_ms = self.hold_ms;
        o.still_opts = self.still_opts;
        o.preview_interval_ms = self.preview_interval_ms;
        o
    }
}

/// Outcome of [`run_capture`]. `manifest` + `links` are ready for the stitcher.
#[derive(Debug, Clone, PartialEq)]
pub struct RunResult {
    pub manifest: Manifest,
    pub links: Vec<Link>,
    pub rows: u32,
    pub keyframes: u32,
    /// `EdgeReached` when the whole map was covered; otherwise why it stopped.
    pub reason: SurveyStopReason,
    pub complete: bool,
    /// The tilt used for the keyframes (saved or fitted), `None` when frames were kept raw.
    pub perspective: Option<Perspective>,
    pub perspective_fitted: bool,
    /// Links that had to be guessed from the stroke length (not measured).
    pub guessed_links: u32,
    /// Keyframes dropped because the stroke only nudged the map (at an edge).
    pub duplicates: u32,
    pub duration_ms: u64,
}

/// One stroke's outcome.
enum Stroke {
    Moved(Frame),
    Unchanged(Frame),
    Stop(SurveyStopReason),
}

struct Rig<'a> {
    frames: &'a mut dyn FrameSource,
    pointer: &'a mut dyn Pointer,
    clock: &'a dyn Clock,
    events: &'a dyn EventSink,
    stop_check: &'a dyn Fn() -> Option<SurveyStopReason>,
    settle_opts: SurveyPassOptions,
    last_preview_ms: Option<u64>,
}

impl Rig<'_> {
    fn stroke(&mut self, drag: &Drag, prev: &Frame) -> Result<Stroke> {
        if let Some(reason) = (self.stop_check)() {
            return Ok(Stroke::Stop(reason));
        }
        if let Err(e) = self.pointer.drag(drag) {
            return Ok(Stroke::Stop(classify_error(&e, self.stop_check)));
        }
        let settled = match wait_for_settled_frame(
            self.frames,
            self.settle_opts.crop,
            self.clock,
            self.events,
            self.stop_check,
            &self.settle_opts,
            &mut self.last_preview_ms,
        ) {
            Ok(f) => f,
            Err(reason) => return Ok(Stroke::Stop(reason)),
        };
        if picture_unchanged(prev, &settled)? {
            // If `frame_difference > 1.5` triggered on sparse L2 grass (where 90% plain grass
            // looks unchanged even after a real pan, possibly with a stationary banner), confirm
            // tightly around the expected drag move before declaring a wall edge.
            if frame_difference(prev, &settled)? > DEFAULT_EDGE_UNCHANGED_THRESHOLD {
                let raw_step = Offset::new(drag.from.x - drag.to.x, drag.from.y - drag.to.y);
                let sz = prev.size();
                let search = focused_link_search(sz);
                let min_move_x = (sz.width as i32 / DUPLICATE_FRACTION).max(8);
                let min_move_y = (sz.height as i32 / DUPLICATE_FRACTION).max(8);
                let m = measure_offset_with_min_overlap(
                    prev,
                    &settled,
                    raw_step,
                    search,
                    DEFAULT_MIN_OVERLAP_FRACTION,
                )?;
                if m.confident
                    && (m.offset.dx.abs() >= min_move_x || m.offset.dy.abs() >= min_move_y)
                {
                    return Ok(Stroke::Moved(settled));
                }
            }
            Ok(Stroke::Unchanged(settled))
        } else {
            Ok(Stroke::Moved(settled))
        }
    }
}

/// How far the view moves over the ground for `drag` (the ground point under the cursor follows
/// the cursor), in rectified pixels when a perspective is known.
fn ground_move(drag: &Drag, crop: Rect, perspective: Option<&Perspective>) -> Offset {
    let local = |x: i32, y: i32| {
        PointF::new(
            (x - crop.origin.x) as f64 + 0.5,
            (y - crop.origin.y) as f64 + 0.5,
        )
    };
    let a = local(drag.from.x, drag.from.y);
    let b = local(drag.to.x, drag.to.y);
    let (ga, gb) = match perspective {
        Some(p) => (p.to_ground(a), p.to_ground(b)),
        None => (a, b),
    };
    Offset::new((ga.x - gb.x).round() as i32, (ga.y - gb.y).round() as i32)
}

/// Grey level used by the overlay detector.
fn grey(px: &[u8]) -> i32 {
    (px[0] as i32 + 2 * px[1] as i32 + px[2] as i32) / 4
}

/// Mean grey difference of a block above which two aligned keyframes disagree there.
const OVERLAY_DISAGREE: f64 = 20.0;
/// The mask is skipped when it would cover more than this share of the blocks.
const OVERLAY_MAX_FRACTION: f64 = 0.30;
/// Alpha given to masked pixels: the composer uses them only where no opaque keyframe covers
/// the spot, so a mask never leaves a hole in the map.
pub const MASKED_ALPHA: u8 = 1;
/// A measured in-row move below `1 / DUPLICATE_FRACTION` of the frame on both axes means the
/// stroke only nudged the map at the edge; the newer keyframe replaces the older one.
const DUPLICATE_FRACTION: i32 = 8;

/// Per block of `frame` (row-major): `Some(true)` when it disagrees with `other` aligned by
/// `rel` (pixel `p` of `frame` shows the ground of pixel `p + rel` of `other`), `Some(false)`
/// when it agrees, `None` when `other` does not cover the block, a pixel is not opaque, or
/// the matching spot of `other` lies in an `ignore` block (a known screen overlay: a witness
/// that shows the overlay there cannot vote). `ignore` may be empty.
fn block_disagreement(
    frame: &Frame,
    other: &Frame,
    rel: Offset,
    ignore: &[bool],
) -> Vec<Option<bool>> {
    let size = frame.size();
    let osize = other.size();
    let b = OVERLAY_BLOCK as i32;
    let bw = size.width / OVERLAY_BLOCK;
    let bh = size.height / OVERLAY_BLOCK;
    let mut out = vec![None; (bw * bh) as usize];
    let bpp = Frame::BYTES_PER_PIXEL;
    for by in 0..bh {
        let y0 = by as i32 * b;
        let oy0 = y0 + rel.dy;
        if oy0 < 0 || oy0 + b > osize.height as i32 {
            continue;
        }
        for bx in 0..bw {
            let x0 = bx as i32 * b;
            let ox0 = x0 + rel.dx;
            if ox0 < 0 || ox0 + b > osize.width as i32 {
                continue;
            }
            if !ignore.is_empty() {
                let obw = (osize.width / OVERLAY_BLOCK) as i32;
                let obh = (osize.height / OVERLAY_BLOCK) as i32;
                let hit = (oy0 / b..=((oy0 + b - 1) / b).min(obh - 1)).any(|qy| {
                    (ox0 / b..=((ox0 + b - 1) / b).min(obw - 1))
                        .any(|qx| ignore.get((qy * obw + qx) as usize) == Some(&true))
                });
                if hit {
                    continue;
                }
            }
            let (mut n, mut diff) = (0i64, 0i64);
            let mut known = true;
            'block: for k in 0..b {
                let ra = frame.row((y0 + k) as u32).expect("y < height");
                let rb = other.row((oy0 + k) as u32).expect("y < height");
                for j in 0..b {
                    let ia = (x0 + j) as usize * bpp;
                    let ib = (ox0 + j) as usize * bpp;
                    if ra[ia + 3] != 255 || rb[ib + 3] != 255 {
                        known = false;
                        break 'block;
                    }
                    diff += (grey(&ra[ia..ia + 3]) - grey(&rb[ib..ib + 3])).abs() as i64;
                    n += 1;
                }
            }
            if known && n > 0 {
                out[(by * bw + bx) as usize] = Some(diff as f64 / n as f64 > OVERLAY_DISAGREE);
            }
        }
    }
    out
}

/// A keyframe whose overlay mask can still grow: rows below add their votes before it is
/// written for the last time.
struct Pending {
    id: TileId,
    /// Rectified keyframe without any mask.
    frame: Frame,
    /// Per block: neighbours that saw the same ground, and how many of them disagreed.
    known: Vec<u8>,
    disagree: Vec<u8>,
}

impl Pending {
    fn new(id: TileId, frame: Frame) -> Self {
        let size = frame.size();
        let blocks = ((size.width / OVERLAY_BLOCK) * (size.height / OVERLAY_BLOCK)) as usize;
        Self {
            id,
            frame,
            known: vec![0; blocks],
            disagree: vec![0; blocks],
        }
    }

    /// Adds the votes of `other`, aligned so pixel `p` of this keyframe is `p + rel` there.
    fn vote(&mut self, other: &Frame, rel: Offset, ignore: &[bool]) {
        for (i, d) in block_disagreement(&self.frame, other, rel, ignore)
            .into_iter()
            .enumerate()
        {
            if let Some(d) = d {
                self.known[i] = self.known[i].saturating_add(1);
                self.disagree[i] = self.disagree[i].saturating_add(d as u8);
            }
        }
    }

    fn masked(&self, screen: &[bool]) -> Result<Frame> {
        mask_overlays(&self.frame, &self.known, &self.disagree, screen)
    }
}

/// Every block whose 8-neighbourhood holds a set block.
fn grow_blocks(flags: &[bool], bw: u32, bh: u32) -> Vec<bool> {
    let mut grown = flags.to_vec();
    for by in 0..bh as i32 {
        for bx in 0..bw as i32 {
            if !flags[(by as u32 * bw + bx as u32) as usize] {
                continue;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (bx + dx, by + dy);
                    if nx >= 0 && ny >= 0 && nx < bw as i32 && ny < bh as i32 {
                        grown[(ny as u32 * bw + nx as u32) as usize] = true;
                    }
                }
            }
        }
    }
    grown
}

/// Overlays fixed on the screen (banners, buttons) show at the same screen block in most
/// keyframes; moving things (units, smoke) do not. Counts, per screen block, how often a
/// keyframe's block disagreed with all its row neighbours.
#[derive(Default)]
struct ScreenOverlay {
    flagged: Vec<u32>,
    known: Vec<u32>,
}

impl ScreenOverlay {
    fn add(&mut self, known: &[u8], disagree: &[u8]) {
        if self.known.len() != known.len() {
            self.flagged = vec![0; known.len()];
            self.known = vec![0; known.len()];
        }
        for i in 0..known.len() {
            if known[i] > 0 {
                self.known[i] += 1;
                self.flagged[i] += (disagree[i] == known[i]) as u32;
            }
        }
    }

    /// Screen blocks flagged in more than half of at least three keyframes, grown by one.
    fn mask(&self, size: Size) -> Vec<bool> {
        let (bw, bh) = (size.width / OVERLAY_BLOCK, size.height / OVERLAY_BLOCK);
        if self.known.len() != (bw * bh) as usize {
            return Vec::new();
        }
        let core: Vec<bool> = (0..self.known.len())
            .map(|i| self.known[i] >= 3 && self.flagged[i] * 2 > self.known[i])
            .collect();
        grow_blocks(&core, bw, bh)
    }
}

/// Masks game overlays (banners, fixed icons) in `frame`: a block is an overlay when every
/// neighbour that sees the same ground (after aligning by its measured offset) disagrees with
/// it. Map texture (stripes, borders) agrees after alignment, so it is never masked. Masked
/// blocks, grown by one block, get [`MASKED_ALPHA`] and keep their colour as a last resort.
fn mask_overlays(frame: &Frame, known: &[u8], disagree: &[u8], screen: &[bool]) -> Result<Frame> {
    let size = frame.size();
    let bw = size.width / OVERLAY_BLOCK;
    let bh = size.height / OVERLAY_BLOCK;
    let blocks = (bw * bh) as usize;
    if blocks == 0 {
        return Ok(frame.clone());
    }
    let flags: Vec<bool> = (0..blocks)
        .map(|i| known[i] > 0 && disagree[i] == known[i])
        .collect();
    let mut grown = grow_blocks(&flags, bw, bh);
    for (g, s) in grown.iter_mut().zip(screen) {
        *g |= *s;
    }
    let count = grown.iter().filter(|f| **f).count();
    if count == 0 || count as f64 > blocks as f64 * OVERLAY_MAX_FRACTION {
        return Ok(frame.clone());
    }
    let w = size.width as usize;
    let stride = w * Frame::BYTES_PER_PIXEL;
    let mut px = Vec::with_capacity(stride * size.height as usize);
    for y in 0..size.height {
        px.extend_from_slice(&frame.row(y).expect("y < height")[..stride]);
    }
    for by in 0..bh {
        for bx in 0..bw {
            if !grown[(by * bw + bx) as usize] {
                continue;
            }
            for y in by * OVERLAY_BLOCK..(by + 1) * OVERLAY_BLOCK {
                for x in bx * OVERLAY_BLOCK..(bx + 1) * OVERLAY_BLOCK {
                    let a = y as usize * stride + x as usize * Frame::BYTES_PER_PIXEL + 3;
                    if px[a] == 255 {
                        px[a] = MASKED_ALPHA;
                    }
                }
            }
        }
    }
    Frame::new(size, stride, px)
}

/// Mutable state of a run: what has been saved so far.
struct Saved {
    manifest: Manifest,
    links: Vec<Link>,
    /// (id, position) of the row above `prev_row` (saved into `RunState::prev_row_positions`).
    prior_row: Vec<(TileId, Offset)>,
    /// (id, position) of the keyframes of the last saved row (`current_row`).
    prev_row: Vec<(TileId, Offset)>,
    last_row_links: Vec<(Offset, f32, bool)>,
    rows: u32,
    guessed: u32,
    /// Keyframes dropped as near-duplicates (edge nudges).
    duplicates: u32,
    /// The last saved row, unmasked, waiting for the votes of the row below.
    pending: Vec<Pending>,
    screen: ScreenOverlay,
    perspective: Option<Perspective>,
    perspective_fitted: bool,
    frame_size: Option<Size>,
}

/// Checkpoint callback persisted after each saved row and when the run stops or finishes.
pub type RunCheckpointCallback<'a> = dyn FnMut(&Manifest, &[Link], &RunState) -> Result<()> + 'a;

#[derive(Clone, Copy)]
struct StepMoves {
    right: Offset,
    left: Offset,
    down: Offset,
}

impl Saved {
    fn to_run_state(
        &self,
        opts: &RunOptions,
        steps: StepMoves,
        complete: bool,
        reason: SurveyStopReason,
        step_down_pending: bool,
    ) -> Option<RunState> {
        let last_keyframe = self.manifest.tiles.last()?.id;
        let current_row = last_keyframe.row;
        let next_col = self
            .prev_row
            .iter()
            .filter(|(id, _)| id.row == current_row)
            .map(|(id, _)| id.col + 1)
            .max()
            .unwrap_or(last_keyframe.col + 1);
        Some(RunState {
            version: 1,
            level: opts.level,
            crop: opts.crop,
            rectified_size: self.frame_size.unwrap_or(self.manifest.crop_size),
            perspective: self.perspective,
            perspective_fitted: self.perspective_fitted,
            complete,
            reason,
            stop_detail: None,
            current_row,
            forward: current_row.is_multiple_of(2),
            next_col,
            step_down_pending,
            stroke_fraction: opts.stroke_fraction,
            step_right: steps.right,
            step_left: steps.left,
            step_down: steps.down,
            prev_row_positions: self.prior_row.clone(),
            current_row_positions: self.prev_row.clone(),
            current_row_links: self.last_row_links.clone(),
            last_keyframe,
            guessed_links: self.guessed,
            duplicates: self.duplicates,
        })
    }
}

struct RowInput<'a> {
    raw: Vec<Frame>,
    /// Expected step between consecutive keyframes of the row (ground px).
    step: Offset,
    /// Expected offset from the first keyframe of the previous row's last keyframe.
    down: Offset,
    crop: Rect,
    store: &'a mut dyn TileStore,
    events: &'a dyn EventSink,
}

/// Focused search window around an expected link offset. Keeping it tighter than a full
/// frame stops repetitive low-texture terrain (L2 grass + small dots) from locking onto a far
/// wrong replica peak.
fn focused_link_search(size: Size) -> Size {
    Size::new((size.width / 3).max(96), (size.height / 4).max(96))
}

/// Wide in-row fallback search (captures edge bounces where the map stops early between `0` and
/// `step`, while bounding cross-axis drift so perpendicular false peaks are avoided).
fn in_row_wide_search(size: Size, step: Offset) -> Size {
    let w = ((step.dx.unsigned_abs() * 2) + size.width / 4)
        .max(size.width / 2)
        .min(size.width * 3 / 2);
    let h = (size.height / 3).max(96);
    Size::new(w, h)
}

/// Vertical fallback search between consecutive rows.
fn vertical_wide_search(size: Size, down: Offset) -> Size {
    let w = size.width.max(128);
    let h = ((down.dy.unsigned_abs() * 2) + size.height / 3)
        .max(size.height / 2)
        .min(size.height * 3 / 2);
    Size::new(w, h)
}

fn is_plausible_in_row(off: Offset, step: Offset, size: Size, dup: (i32, i32)) -> bool {
    let max_cross = (size.height as i32 / 6).max(32);
    if (off.dy - step.dy).abs() > max_cross {
        return false;
    }
    // Reject opposite-sign large jumps or overshoots > 1.45x expected step.
    if step.dx > 0 && off.dx < -dup.0 {
        return false;
    }
    if step.dx < 0 && off.dx > dup.0 {
        return false;
    }
    let limit = ((step.dx.abs() * 3) / 2).max(step.dx.abs() + dup.0);
    off.dx.abs() <= limit
}

fn median_i32(vals: &mut [i32]) -> i32 {
    vals.sort_unstable();
    vals[vals.len() / 2]
}

fn median_offset(offsets: &[Offset]) -> Option<Offset> {
    if offsets.is_empty() {
        return None;
    }
    let mut xs: Vec<i32> = offsets.iter().map(|o| o.dx).collect();
    let mut ys: Vec<i32> = offsets.iter().map(|o| o.dy).collect();
    Some(Offset::new(median_i32(&mut xs), median_i32(&mut ys)))
}

fn measure_in_row_link(
    a: &Frame,
    b: &Frame,
    step: Offset,
    size: Size,
    dup: (i32, i32),
) -> Result<(Offset, f32, bool)> {
    let focused = focused_link_search(size);
    let m1 = measure_offset_with_min_overlap(a, b, step, focused, DEFAULT_MIN_OVERLAP_FRACTION)?;
    if m1.confident && (m1.score >= 0.85 || is_plausible_in_row(m1.offset, step, size, dup)) {
        return Ok((m1.offset, m1.score, true));
    }
    // Widen on X to catch edge nudges / bounces between 0 and step.
    let wide = in_row_wide_search(size, step);
    let m2 = measure_offset_with_min_overlap(a, b, step, wide, DEFAULT_MIN_OVERLAP_FRACTION)?;
    if m2.confident && (m2.score >= 0.85 || is_plausible_in_row(m2.offset, step, size, dup)) {
        return Ok((m2.offset, m2.score, true));
    }
    Ok((step, GUESSED_LINK_SCORE, false))
}

fn measure_vertical_link(
    a: &Frame,
    b: &Frame,
    expected: Offset,
    down: Offset,
) -> Result<(Offset, f32, bool)> {
    let size = a.size();
    let focused = focused_link_search(size);
    let m1 =
        measure_offset_with_min_overlap(a, b, expected, focused, DEFAULT_MIN_OVERLAP_FRACTION)?;
    let max_dx = (size.width as i32 / 3).max(48);
    let max_dy = (size.height as i32 / 3).max(48);
    if m1.confident
        && (m1.score >= 0.85
            || ((m1.offset.dx - expected.dx).abs() <= max_dx
                && (m1.offset.dy - expected.dy).abs() <= max_dy))
    {
        return Ok((m1.offset, m1.score, true));
    }
    let wide = vertical_wide_search(size, down);
    let m2 = measure_offset_with_min_overlap(a, b, expected, wide, DEFAULT_MIN_OVERLAP_FRACTION)?;
    if m2.confident
        && (m2.score >= 0.85
            || ((m2.offset.dx - expected.dx).abs() <= (size.width as i32 / 2).max(64)
                && (m2.offset.dy - expected.dy).abs() <= (size.height as i32 / 2).max(64)))
    {
        return Ok((m2.offset, m2.score, true));
    }
    Ok((expected, GUESSED_LINK_SCORE, false))
}

fn push_link(links: &mut Vec<Link>, a: TileId, b: TileId, (offset, score): (Offset, f32)) {
    links.push(Link {
        a,
        b,
        offset,
        score,
        confident: true,
    });
}

/// Rectifies, de-duplicates, links, masks and stores one finished row, then updates the
/// manifest.
fn save_row(saved: &mut Saved, input: RowInput<'_>) -> Result<()> {
    let RowInput {
        raw,
        step,
        down,
        crop,
        store,
        events,
    } = input;
    if raw.is_empty() {
        return Ok(());
    }
    let row = saved.rows;

    if saved.perspective.is_none()
        && raw.len() >= 2
        && let Ok(fit) = fit_perspective_from_frames(&raw)
        && fit.rms_after_px <= 2.0
        && fit.perspective.validate_for_size(crop.size).is_ok()
    {
        saved.perspective = Some(fit.perspective);
        saved.perspective_fitted = true;
        // If row 0 could not fit tilt, rectify row 0's pending tiles, links, and positions now
        // before row 1 writes so all stored tiles and links share exact rectified geometry.
        if !saved.pending.is_empty() {
            for p in &mut saved.pending {
                p.frame = fit.perspective.rectify(&p.frame)?;
                store.write_tile(p.id, &p.frame)?;
            }
            if let Some(first_up) = saved.pending.first() {
                let rsize = first_up.frame.size();
                let rstep = ground_move(
                    &Drag {
                        from: crate::geometry::Point::new(crop.origin.x + 100, crop.origin.y + 100),
                        to: crate::geometry::Point::new(
                            crop.origin.x + 100 - step.dx,
                            crop.origin.y + 100 - step.dy,
                        ),
                        move_ms: 0,
                        hold_ms: 0,
                    },
                    crop,
                    Some(&fit.perspective),
                );
                let rdup = (
                    rsize.width as i32 / DUPLICATE_FRACTION,
                    rsize.height as i32 / DUPLICATE_FRACTION,
                );
                let mut pos = Offset::ZERO;
                if let Some(first) = saved.prev_row.first_mut() {
                    first.1 = pos;
                }
                for k in 0..saved.pending.len().saturating_sub(1) {
                    let (a_id, b_id) = (saved.pending[k].id, saved.pending[k + 1].id);
                    let (off, score, ok) = measure_in_row_link(
                        &saved.pending[k].frame,
                        &saved.pending[k + 1].frame,
                        rstep,
                        rsize,
                        rdup,
                    )?;
                    pos = pos + off;
                    if let Some(slot) = saved.prev_row.get_mut(k + 1) {
                        slot.1 = pos;
                    }
                    if let Some(link) = saved.links.iter_mut().find(|l| l.a == a_id && l.b == b_id)
                    {
                        link.offset = off;
                        link.score = if ok { score } else { GUESSED_LINK_SCORE };
                    }
                }
                saved.frame_size = Some(rsize);
                saved.manifest.crop_size = rsize;
            }
        }
    }

    let rect: Vec<Frame> = match &saved.perspective {
        Some(p) => raw.iter().map(|f| p.rectify(f)).collect::<Result<_>>()?,
        None => raw,
    };
    let size = rect[0].size();
    if let Some(expected) = saved.frame_size
        && expected != size
    {
        return Err(Error::Invalid(format!(
            "keyframe size changed from {expected:?} to {size:?}"
        )));
    }
    saved.frame_size = Some(size);
    saved.manifest.crop_size = size;

    // 1. Links along the row (measured from the images); near-duplicates are dropped.
    let dup = (
        size.width as i32 / DUPLICATE_FRACTION,
        size.height as i32 / DUPLICATE_FRACTION,
    );
    let mut kept: Vec<Frame> = Vec::with_capacity(rect.len());
    // `(offset, score, confident_measured)` between consecutive kept keyframes.
    let mut row_links: Vec<(Offset, f32, bool)> = Vec::new();
    for frame in rect {
        let Some(last) = kept.last() else {
            kept.push(frame);
            continue;
        };
        let (off, score, ok) = measure_in_row_link(last, &frame, step, size, dup)?;
        if ok && off.dx.abs() < dup.0 && off.dy.abs() < dup.1 {
            // Keep the newer picture (it reaches further, e.g. a partial stroke at the edge)
            // in place of the older one, so no strip of map is lost.
            saved.duplicates += 1;
            let last = kept.len() - 1;
            kept[last] = frame;
            if let Some(link) = row_links.last_mut() {
                link.0 = link.0 + off;
                link.1 = link.1.min(score);
            }
            continue;
        }
        row_links.push((off, score, ok));
        kept.push(frame);
    }

    // 1b. Row consistency check: full interior strokes share nearly the same offset. Retry any
    //     guessed or outlier links tightly around the row median, and replace persistent interior
    //     outliers with the row median so a single bad link cannot distort the row.
    if row_links.len() >= 2 {
        let interior_end = if row_links.len() >= 3 {
            row_links.len() - 1
        } else {
            row_links.len()
        };
        let med_samples: Vec<Offset> = row_links[..interior_end]
            .iter()
            .filter(|(_, _, ok)| *ok)
            .map(|(o, _, _)| *o)
            .collect();
        if let Some(row_med) = median_offset(&med_samples) {
            let tol_x = (size.width as i32 / 14).max(24);
            let tol_y = (size.height as i32 / 14).max(24);
            let tight = Size::new((size.width / 4).max(64), (size.height / 5).max(64));
            for i in 0..row_links.len() {
                let is_last = i + 1 == row_links.len() && row_links.len() >= 3;
                let (cur_off, _, cur_ok) = row_links[i];
                let outlier = !cur_ok
                    || (!is_last
                        && ((cur_off.dx - row_med.dx).abs() > tol_x
                            || (cur_off.dy - row_med.dy).abs() > tol_y));
                if !outlier {
                    continue;
                }
                let retry_needed =
                    !cur_ok || (row_med.dx - step.dx).abs() > 8 || (row_med.dy - step.dy).abs() > 8;
                let mut replaced = false;
                if retry_needed
                    && ((row_med.dx - step.dx).abs() > 8 || (row_med.dy - step.dy).abs() > 8)
                {
                    let retry = measure_offset_with_min_overlap(
                        &kept[i],
                        &kept[i + 1],
                        row_med,
                        tight,
                        DEFAULT_MIN_OVERLAP_FRACTION,
                    )?;
                    let retry_near_med = (retry.offset.dx - row_med.dx).abs() <= tol_x
                        && (retry.offset.dy - row_med.dy).abs() <= tol_y;
                    if retry.confident && (retry_near_med || is_last) {
                        row_links[i] = (retry.offset, retry.score, true);
                        replaced = true;
                    }
                }
                if !replaced {
                    row_links[i] = (row_med, GUESSED_LINK_SCORE, false);
                }
            }
        }
    }

    let mut rel: Vec<Offset> = Vec::with_capacity(kept.len());
    rel.push(Offset::ZERO);
    for (i, &(off, _score, ok)) in row_links.iter().enumerate() {
        if !ok {
            saved.guessed += 1;
        }
        rel.push(rel[i] + off);
    }

    let ids: Vec<TileId> = (0..kept.len() as u32)
        .map(|col| TileId { row, col })
        .collect();
    for (i, &(off, score, _)) in row_links.iter().enumerate() {
        push_link(&mut saved.links, ids[i], ids[i + 1], (off, score));
    }

    // 2. Place the row under the previous one and link every keyframe to the nearest keyframe
    //    of the row above, enforcing row-to-row shift consensus across columns.
    let initial_base = match saved.prev_row.last() {
        Some(&(_, last_pos)) => last_pos + down,
        None => Offset::ZERO,
    };
    let mut above = std::mem::take(&mut saved.pending);
    let mut disk_above: HashMap<TileId, Frame> = HashMap::new();
    struct VertCand {
        up_id: TileId,
        up_pos: Offset,
        offset: Offset,
        score: f32,
        ok: bool,
    }
    let mut v_cands: Vec<Option<VertCand>> = Vec::with_capacity(kept.len());
    let mut base_est = initial_base;
    for (i, frame) in kept.iter().enumerate() {
        let pos = base_est + rel[i];
        let Some(&(up_id, up_pos)) = saved
            .prev_row
            .iter()
            .min_by_key(|(_, p)| (p.dx - pos.dx).abs())
        else {
            v_cands.push(None);
            continue;
        };
        let (off, score, ok) = if let Some(p) = above.iter().find(|p| p.id == up_id) {
            measure_vertical_link(&p.frame, frame, pos - up_pos, down)?
        } else {
            let up = match disk_above.entry(up_id) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(store.read_tile(up_id)?),
            };
            measure_vertical_link(up, frame, pos - up_pos, down)?
        };
        if i == 0 && ok {
            base_est = up_pos + off;
        }
        v_cands.push(Some(VertCand {
            up_id,
            up_pos,
            offset: off,
            score,
            ok,
        }));
    }

    // Consensus base from all confident vertical links; retry/replace outliers & guesses.
    let implied_bases: Vec<Offset> = v_cands
        .iter()
        .enumerate()
        .filter_map(|(i, vc)| {
            vc.as_ref()
                .filter(|c| c.ok)
                .map(|c| c.up_pos + c.offset - rel[i])
        })
        .collect();
    let base = median_offset(&implied_bases).unwrap_or(initial_base);
    let mut ups: Vec<Option<(TileId, Offset, bool)>> = vec![None; kept.len()];
    let v_tol = 28i32;
    let v_tight = Size::new((size.width / 4).max(64), (size.height / 4).max(64));
    for (i, frame) in kept.iter().enumerate() {
        let pos = base + rel[i];
        let Some(&(up_id, up_pos)) = saved
            .prev_row
            .iter()
            .min_by_key(|(_, p)| (p.dx - pos.dx).abs())
        else {
            continue;
        };
        let expected_v = pos - up_pos;
        let cand_matches = v_cands[i]
            .as_ref()
            .filter(|c| c.ok && c.up_id == up_id)
            .filter(|c| {
                (c.offset.dx - expected_v.dx).abs() <= v_tol
                    && (c.offset.dy - expected_v.dy).abs() <= v_tol
            });
        let (off, score, ok) = if let Some(c) = cand_matches {
            (c.offset, c.score, true)
        } else {
            let m = if let Some(p) = above.iter().find(|p| p.id == up_id) {
                measure_offset_with_min_overlap(
                    &p.frame,
                    frame,
                    expected_v,
                    v_tight,
                    DEFAULT_MIN_OVERLAP_FRACTION,
                )?
            } else {
                let up = match disk_above.entry(up_id) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(store.read_tile(up_id)?)
                    }
                };
                measure_offset_with_min_overlap(
                    up,
                    frame,
                    expected_v,
                    v_tight,
                    DEFAULT_MIN_OVERLAP_FRACTION,
                )?
            };
            if m.confident
                && (m.offset.dx - expected_v.dx).abs() <= v_tol
                && (m.offset.dy - expected_v.dy).abs() <= v_tol
            {
                (m.offset, m.score, true)
            } else {
                saved.guessed += 1;
                (expected_v, GUESSED_LINK_SCORE, false)
            }
        };
        ups[i] = Some((up_id, off, ok));
        push_link(&mut saved.links, up_id, ids[i], (off, score));
    }
    let positions: Vec<Offset> = rel.iter().map(|r| base + *r).collect();

    // 3. Vote on overlays ONLY along actually measured links (never guessed links, which would
    //    falsely mark real terrain as alpha = 1 squares).
    for (i, frame) in kept.iter().enumerate() {
        let mut p = Pending::new(ids[i], frame.clone());
        if i > 0 && row_links[i - 1].2 {
            p.vote(&kept[i - 1], rel[i] - rel[i - 1], &[]);
        }
        if i + 1 < kept.len() && row_links[i].2 {
            p.vote(&kept[i + 1], rel[i] - rel[i + 1], &[]);
        }
        saved.screen.add(&p.known, &p.disagree);
    }
    let screen = saved.screen.mask(size);
    let mut row_pending: Vec<Pending> = Vec::with_capacity(kept.len());
    for (i, frame) in kept.iter().enumerate() {
        let mut p = Pending::new(ids[i], frame.clone());
        if i > 0 && row_links[i - 1].2 {
            p.vote(&kept[i - 1], rel[i] - rel[i - 1], &screen);
        }
        if i + 1 < kept.len() && row_links[i].2 {
            p.vote(&kept[i + 1], rel[i] - rel[i + 1], &screen);
        }
        if let Some((up_id, off, true)) = ups[i] {
            if let Some(up) = above.iter().find(|u| u.id == up_id) {
                p.vote(&up.frame, off, &screen);
            } else if let Some(up) = disk_above.get(&up_id) {
                p.vote(up, off, &screen);
            }
        }
        row_pending.push(p);
    }

    // 4. The row above gets the votes of this row (along measured vertical neighbours only).
    for up in &mut above {
        let up_pos = saved
            .prev_row
            .iter()
            .find(|&&(id, _)| id == up.id)
            .map(|&(_, p)| p)
            .unwrap_or(Offset::ZERO);
        for (i, frame) in kept.iter().enumerate() {
            if let Some((up_id, off, true)) = ups[i] {
                let rel_up = if up_id == up.id {
                    -off
                } else {
                    up_pos - positions[i]
                };
                up.vote(frame, rel_up, &screen);
            }
        }
        store.write_tile(up.id, &up.masked(&screen)?)?;
    }

    // 5. Store this row with the votes so far (valid if the run stops here).
    let mut this_row: Vec<(TileId, Offset)> = Vec::with_capacity(kept.len());
    for (i, p) in row_pending.iter().enumerate() {
        let id = p.id;
        store.write_tile(id, &p.masked(&screen)?)?;
        saved.manifest.tiles.push(TileEntry {
            id,
            file: format!("tiles/r{:03}_c{:03}.bmp", id.row, id.col),
        });
        this_row.push((id, positions[i]));
    }

    saved.pending = row_pending;
    saved.prior_row = std::mem::take(&mut saved.prev_row);
    saved.prev_row = this_row;
    saved.last_row_links = row_links;
    saved.rows += 1;
    events.emit(CoreEvent::CaptureProgress {
        rows_done: saved.rows,
        tiles_done: saved.manifest.tiles.len() as u32,
    });
    Ok(())
}

struct ResumeTailInput<'a> {
    row: u32,
    anchor_rect: Frame,
    raw_tail: Vec<Frame>,
    step: Offset,
    down: Offset,
    store: &'a mut dyn TileStore,
    events: &'a dyn EventSink,
}

/// Appends newly captured keyframes to a partial existing row during `continue_capture`.
/// Never overwrites existing tile BMPs on disk (`anchor` and `prior_row` stay intact).
fn append_resumed_row_tail(saved: &mut Saved, input: ResumeTailInput<'_>) -> Result<()> {
    let ResumeTailInput {
        row,
        anchor_rect,
        raw_tail,
        step,
        down,
        store,
        events,
    } = input;
    if raw_tail.is_empty() || saved.prev_row.is_empty() {
        return Ok(());
    }
    let rect_tail: Vec<Frame> = match &saved.perspective {
        Some(p) => raw_tail
            .iter()
            .map(|f| p.rectify(f))
            .collect::<Result<_>>()?,
        None => raw_tail,
    };
    let size = anchor_rect.size();
    let dup = (
        size.width as i32 / DUPLICATE_FRACTION,
        size.height as i32 / DUPLICATE_FRACTION,
    );

    let (anchor_id, anchor_pos) = *saved
        .prev_row
        .last()
        .ok_or_else(|| Error::Invalid("resumed row has no anchor tile".into()))?;
    let base_col = saved
        .prev_row
        .iter()
        .map(|(id, _)| id.col + 1)
        .max()
        .unwrap_or(0);

    // Measure `anchor -> tail[0]` and `tail[k] -> tail[k+1]`.
    let mut tail_kept: Vec<Frame> = Vec::with_capacity(rect_tail.len());
    let mut tail_links: Vec<(Offset, f32, bool)> = Vec::new();
    for frame in rect_tail {
        if frame.size() != size {
            return Err(Error::Invalid(format!(
                "keyframe size changed from {size:?} to {:?}",
                frame.size()
            )));
        }
        let prev_frame = tail_kept.last().unwrap_or(&anchor_rect);
        let (off, score, ok) = measure_in_row_link(prev_frame, &frame, step, size, dup)?;
        if ok && off.dx.abs() < dup.0 && off.dy.abs() < dup.1 {
            saved.duplicates += 1;
            if let Some(last_slot) = tail_kept.last_mut() {
                *last_slot = frame;
                if let Some(link) = tail_links.last_mut() {
                    link.0 = link.0 + off;
                    link.1 = link.1.min(score);
                }
            }
            // If `tail[0]` was a zero-nudge against `anchor` (already on disk), drop without overwriting `anchor`.
            continue;
        }
        tail_links.push((off, score, ok));
        tail_kept.push(frame);
    }

    if tail_kept.is_empty() {
        return Ok(());
    }

    // Enforce consistency using the existing part of the row + new links.
    let prior_med_samples: Vec<Offset> = saved
        .last_row_links
        .iter()
        .chain(tail_links.iter())
        .filter(|(_, _, ok)| *ok)
        .map(|(o, _, _)| *o)
        .collect();
    if let Some(row_med) = median_offset(&prior_med_samples) {
        let tol_x = (size.width as i32 / 14).max(24);
        let tol_y = (size.height as i32 / 14).max(24);
        let tight = Size::new((size.width / 4).max(64), (size.height / 5).max(64));
        for i in 0..tail_links.len() {
            let is_last =
                i + 1 == tail_links.len() && (saved.last_row_links.len() + tail_links.len()) >= 3;
            let (cur_off, _, cur_ok) = tail_links[i];
            let outlier = !cur_ok
                || (!is_last
                    && ((cur_off.dx - row_med.dx).abs() > tol_x
                        || (cur_off.dy - row_med.dy).abs() > tol_y));
            if !outlier {
                continue;
            }
            let prev_f = if i == 0 {
                &anchor_rect
            } else {
                &tail_kept[i - 1]
            };
            let mut replaced = false;
            if (row_med.dx - step.dx).abs() > 8 || (row_med.dy - step.dy).abs() > 8 || !cur_ok {
                let retry = measure_offset_with_min_overlap(
                    prev_f,
                    &tail_kept[i],
                    row_med,
                    tight,
                    DEFAULT_MIN_OVERLAP_FRACTION,
                )?;
                let near = (retry.offset.dx - row_med.dx).abs() <= tol_x
                    && (retry.offset.dy - row_med.dy).abs() <= tol_y;
                if retry.confident && (near || is_last) {
                    tail_links[i] = (retry.offset, retry.score, true);
                    replaced = true;
                }
            }
            if !replaced {
                tail_links[i] = (row_med, GUESSED_LINK_SCORE, false);
            }
        }
    }

    let ids: Vec<TileId> = (0..tail_kept.len() as u32)
        .map(|i| TileId {
            row,
            col: base_col + i,
        })
        .collect();
    let mut positions = Vec::with_capacity(tail_kept.len());
    let mut pos_cur = anchor_pos;
    for (i, &(off, score, ok)) in tail_links.iter().enumerate() {
        if !ok {
            saved.guessed += 1;
        }
        pos_cur = pos_cur + off;
        positions.push(pos_cur);
        let prev_id = if i == 0 { anchor_id } else { ids[i - 1] };
        push_link(&mut saved.links, prev_id, ids[i], (off, score));
        saved.last_row_links.push((off, score, ok));
    }

    // Link new tail tiles to `saved.prior_row` (the row above `row`, read from disk read-only).
    let mut ups: Vec<Option<(TileId, Frame, Offset, bool)>> = vec![None; tail_kept.len()];
    if !saved.prior_row.is_empty() {
        let mut cache: HashMap<TileId, Frame> = HashMap::new();
        for (i, frame) in tail_kept.iter().enumerate() {
            let pos = positions[i];
            let Some(&(up_id, up_pos)) = saved
                .prior_row
                .iter()
                .min_by_key(|(_, p)| (p.dx - pos.dx).abs())
            else {
                continue;
            };
            let up_frame = match cache.get(&up_id) {
                Some(f) => f.clone(),
                None => {
                    let f = store.read_tile(up_id)?;
                    cache.insert(up_id, f.clone());
                    f
                }
            };
            let (off, score, ok) = measure_vertical_link(&up_frame, frame, pos - up_pos, down)?;
            if !ok {
                saved.guessed += 1;
            }
            push_link(&mut saved.links, up_id, ids[i], (off, score));
            ups[i] = Some((up_id, up_frame, off, ok));
        }
    }

    // Vote banners cleanly for newly captured tiles only (without touching existing tiles).
    let screen = saved.screen.mask(size);
    let mut new_pending = Vec::with_capacity(tail_kept.len());
    for (i, frame) in tail_kept.iter().enumerate() {
        let mut p = Pending::new(ids[i], frame.clone());
        let prev_f = if i == 0 {
            &anchor_rect
        } else {
            &tail_kept[i - 1]
        };
        if tail_links[i].2 {
            let rel_prev = if i == 0 {
                positions[0] - anchor_pos
            } else {
                positions[i] - positions[i - 1]
            };
            p.vote(prev_f, rel_prev, &screen);
        }
        if i + 1 < tail_kept.len() && tail_links[i + 1].2 {
            p.vote(&tail_kept[i + 1], positions[i] - positions[i + 1], &screen);
        }
        if let Some((_, up_f, off, true)) = &ups[i] {
            p.vote(up_f, *off, &screen);
        }
        new_pending.push(p);
    }

    for (i, p) in new_pending.iter().enumerate() {
        let id = p.id;
        store.write_tile(id, &p.masked(&screen)?)?;
        saved.manifest.tiles.push(TileEntry {
            id,
            file: format!("tiles/r{:03}_c{:03}.bmp", id.row, id.col),
        });
        saved.prev_row.push((id, positions[i]));
    }
    saved.pending.extend(new_pending);
    events.emit(CoreEvent::CaptureProgress {
        rows_done: saved.rows,
        tiles_done: saved.manifest.tiles.len() as u32,
    });
    Ok(())
}

/// Derives a resumable [`RunState`] purely from `manifest` + `links` when `run-state.json` is
/// missing (one-time recovery for stopped runs such as `20261205-131100_L2`).
pub fn rebuild_run_state_from_manifest(
    manifest: &Manifest,
    links: &[Link],
    crop: Rect,
    perspective: Option<Perspective>,
    stroke_fraction: f32,
) -> Result<RunState> {
    if manifest.tiles.is_empty() {
        return Err(Error::Invalid(
            "manifest has no tiles to resume from".into(),
        ));
    }
    let tile_ids: Vec<TileId> = manifest.tiles.iter().map(|t| t.id).collect();
    let solved = solve_positions(&tile_ids, links)?;
    let last_keyframe = manifest
        .tiles
        .last()
        .ok_or_else(|| Error::Invalid("empty manifest".into()))?
        .id;
    let current_row = manifest
        .tiles
        .iter()
        .map(|t| t.id.row)
        .max()
        .unwrap_or(last_keyframe.row);

    let pos_of = |id: TileId| -> Result<Offset> {
        let p = solved
            .positions
            .get(&id)
            .ok_or_else(|| Error::Invalid(format!("unsolved tile position for {id:?}")))?;
        Ok(Offset::new(p.x, p.y))
    };

    let mut cur_tiles: Vec<TileId> = manifest
        .tiles
        .iter()
        .map(|t| t.id)
        .filter(|id| id.row == current_row)
        .collect();
    cur_tiles.sort_by_key(|t| t.col);
    let current_row_positions: Vec<(TileId, Offset)> = cur_tiles
        .iter()
        .map(|&id| Ok((id, pos_of(id)?)))
        .collect::<Result<_>>()?;

    let mut prev_tiles: Vec<TileId> = if current_row > 0 {
        manifest
            .tiles
            .iter()
            .map(|t| t.id)
            .filter(|id| id.row == current_row - 1)
            .collect()
    } else {
        Vec::new()
    };
    prev_tiles.sort_by_key(|t| t.col);
    let prev_row_positions: Vec<(TileId, Offset)> = prev_tiles
        .iter()
        .map(|&id| Ok((id, pos_of(id)?)))
        .collect::<Result<_>>()?;

    let mut current_row_links = Vec::new();
    for pair in cur_tiles.windows(2) {
        if let Some(l) = links.iter().find(|l| l.a == pair[0] && l.b == pair[1]) {
            current_row_links.push((l.offset, l.score, l.score > GUESSED_LINK_SCORE));
        }
    }

    let next_col = cur_tiles.last().map_or(0, |t| t.col + 1);
    let safe = inner_crop_bounds(crop, DEFAULT_DRAG_MARGIN_PX)?;
    let mut opts = RunOptions::new(crop, manifest.level);
    opts.stroke_fraction = stroke_fraction;
    let h = opts.pass_opts(SurveyAxis::Width);
    let v = opts.pass_opts(SurveyAxis::Height);
    let step_right = ground_move(&build_axis_drag(&h, safe, true), crop, perspective.as_ref());
    let step_left = ground_move(
        &build_axis_drag(&h, safe, false),
        crop,
        perspective.as_ref(),
    );
    let step_down = ground_move(&build_axis_drag(&v, safe, true), crop, perspective.as_ref());

    let guessed_links = links
        .iter()
        .filter(|l| l.score <= GUESSED_LINK_SCORE)
        .count() as u32;

    Ok(RunState {
        version: 1,
        level: manifest.level,
        crop,
        rectified_size: manifest.crop_size,
        perspective,
        perspective_fitted: false,
        complete: false,
        reason: SurveyStopReason::CursorMoved,
        stop_detail: None,
        current_row,
        forward: current_row.is_multiple_of(2),
        next_col,
        step_down_pending: false,
        stroke_fraction,
        step_right,
        step_left,
        step_down,
        prev_row_positions,
        current_row_positions,
        current_row_links,
        last_keyframe,
        guessed_links,
        duplicates: 0,
    })
}

/// Runs one full capture: corner, rows, edges. `checkpoint` is called after every saved row
/// and on any stop with `(manifest, links, run_state)` so the shell persists `manifest.json` +
/// `run-state.json`.
#[allow(clippy::too_many_arguments)]
pub fn run_capture(
    frames: &mut dyn FrameSource,
    pointer: &mut dyn Pointer,
    store: &mut dyn TileStore,
    clock: &dyn Clock,
    events: &dyn EventSink,
    stop_check: &dyn Fn() -> Option<SurveyStopReason>,
    checkpoint: &mut RunCheckpointCallback<'_>,
    opts: &RunOptions,
) -> Result<RunResult> {
    if opts.crop.size.width < 64 || opts.crop.size.height < 64 {
        return Err(Error::Invalid("run crop must be at least 64x64".into()));
    }
    if !opts.stroke_fraction.is_finite() || !(0.10..=0.70).contains(&opts.stroke_fraction) {
        return Err(Error::Invalid(format!(
            "run stroke_fraction {} must be in 0.10..=0.70",
            opts.stroke_fraction
        )));
    }
    if let Some(p) = &opts.perspective {
        p.validate_for_size(opts.crop.size)?;
    }
    let safe = inner_crop_bounds(opts.crop, DEFAULT_DRAG_MARGIN_PX)?;
    let start_ms = clock.now_ms();

    let h = opts.pass_opts(SurveyAxis::Width);
    let v = opts.pass_opts(SurveyAxis::Height);
    let right = build_axis_drag(&h, safe, true);
    let left = build_axis_drag(&h, safe, false);
    let down = build_axis_drag(&v, safe, true);
    let up = build_axis_drag(&v, safe, false);

    let mut rig = Rig {
        frames,
        pointer,
        clock,
        events,
        stop_check,
        settle_opts: h.clone(),
        last_preview_ms: None,
    };
    let mut saved = Saved {
        manifest: Manifest {
            level: opts.level,
            crop_size: opts.crop.size,
            tiles: Vec::new(),
        },
        links: Vec::new(),
        prior_row: Vec::new(),
        prev_row: Vec::new(),
        last_row_links: Vec::new(),
        rows: 0,
        guessed: 0,
        duplicates: 0,
        pending: Vec::new(),
        screen: ScreenOverlay::default(),
        perspective: opts.perspective,
        perspective_fitted: false,
        frame_size: None,
    };

    let progress = |phase: RunPhase, row: u32, keyframes: u32| CoreEvent::RunProgress {
        phase,
        row,
        keyframes,
        estimate: opts.estimate_keyframes,
    };
    let steps = StepMoves {
        right: ground_move(&right, opts.crop, opts.perspective.as_ref()),
        left: ground_move(&left, opts.crop, opts.perspective.as_ref()),
        down: ground_move(&down, opts.crop, opts.perspective.as_ref()),
    };

    if let Some(reason) = stop_check() {
        return finish_run(
            saved, opts, steps, reason, false, false, start_ms, clock, events, checkpoint,
        );
    }
    let mut current = match rig.frames.grab(opts.crop) {
        Ok(f) => f,
        Err(e) => {
            return finish_run(
                saved,
                opts,
                steps,
                classify_error(&e, stop_check),
                false,
                false,
                start_ms,
                clock,
                events,
                checkpoint,
            );
        }
    };

    // 1. Move to the top-left corner: left until the picture stops changing, then up.
    events.emit(progress(RunPhase::ToCorner, 0, 0));
    for drag in [&left, &up] {
        let mut strokes = 0;
        loop {
            match rig.stroke(drag, &current)? {
                Stroke::Moved(f) => current = f,
                Stroke::Unchanged(f) => {
                    current = f;
                    break;
                }
                Stroke::Stop(reason) => {
                    return finish_run(
                        saved, opts, steps, reason, false, false, start_ms, clock, events,
                        checkpoint,
                    );
                }
            }
            strokes += 1;
            if strokes >= opts.max_strokes_per_line {
                return finish_run(
                    saved,
                    opts,
                    steps,
                    SurveyStopReason::EdgeReachedOrUnsure,
                    false,
                    false,
                    start_ms,
                    clock,
                    events,
                    checkpoint,
                );
            }
        }
    }

    sweep_rows_loop(
        &mut rig, &mut saved, current, store, clock, events, checkpoint, opts, &right, &left,
        &down, start_ms,
    )
}

/// Verifies that `current_raw` (once rectified with `perspective`) still matches
/// `last_saved` within [`RESUME_MATCH_TOLERANCE_PX`], returning the rectified frame
/// on success or `Error::Invalid("the game view moved; start a new Run")`.
pub fn verify_resume_view(
    last_saved: &Frame,
    current_raw: &Frame,
    perspective: Option<&Perspective>,
) -> Result<Frame> {
    let current_rect = match perspective {
        Some(p) => p.rectify(current_raw)?,
        None => current_raw.clone(),
    };
    if current_rect.size() != last_saved.size() {
        return Err(Error::Invalid(
            "the game view moved; start a new Run".into(),
        ));
    }
    let search = Size::new(
        (current_rect.size().width / 2).max(96),
        (current_rect.size().height / 2).max(96),
    );
    let match_res = measure_offset_with_min_overlap(
        last_saved,
        &current_rect,
        Offset::ZERO,
        search,
        DEFAULT_MIN_OVERLAP_FRACTION,
    )?;
    let near_match = (match_res.confident
        && match_res.offset.dx.abs() <= RESUME_MATCH_TOLERANCE_PX
        && match_res.offset.dy.abs() <= RESUME_MATCH_TOLERANCE_PX)
        || frame_difference(last_saved, &current_rect)? <= 3.0;
    if !near_match {
        return Err(Error::Invalid(
            "the game view moved; start a new Run".into(),
        ));
    }
    Ok(current_rect)
}

/// Continues an interrupted capture in the SAME folder, verifying first that the live view still
/// matches [`RunState::last_keyframe`] within a few pixels. Never writes or alters anything if
/// the game view moved.
#[allow(clippy::too_many_arguments)]
pub fn continue_capture(
    frames: &mut dyn FrameSource,
    pointer: &mut dyn Pointer,
    store: &mut dyn TileStore,
    clock: &dyn Clock,
    events: &dyn EventSink,
    stop_check: &dyn Fn() -> Option<SurveyStopReason>,
    checkpoint: &mut RunCheckpointCallback<'_>,
    manifest: &Manifest,
    links: &[Link],
    state: &RunState,
    opts: &RunOptions,
) -> Result<RunResult> {
    if state.complete {
        return Err(Error::Invalid("run is already complete".into()));
    }
    let crop = state.crop;
    let perspective = state.perspective.or(opts.perspective);
    let safe = inner_crop_bounds(crop, DEFAULT_DRAG_MARGIN_PX)?;
    let start_ms = clock.now_ms();

    let h = opts.pass_opts(SurveyAxis::Width);
    let v = opts.pass_opts(SurveyAxis::Height);
    let right = build_axis_drag(&h, safe, true);
    let left = build_axis_drag(&h, safe, false);
    let down = build_axis_drag(&v, safe, true);

    let last_saved = store.read_tile(state.last_keyframe)?;
    let current_raw = frames.grab(crop)?;
    let current_rect = verify_resume_view(&last_saved, &current_raw, perspective.as_ref())?;

    let mut saved = Saved {
        manifest: manifest.clone(),
        links: links.to_vec(),
        prior_row: state.prev_row_positions.clone(),
        prev_row: state.current_row_positions.clone(),
        last_row_links: state.current_row_links.clone(),
        rows: state.current_row + 1,
        guessed: state.guessed_links,
        duplicates: state.duplicates,
        pending: Vec::new(),
        screen: ScreenOverlay::default(),
        perspective,
        perspective_fitted: state.perspective_fitted,
        frame_size: Some(last_saved.size()),
    };

    let mut rig = Rig {
        frames,
        pointer,
        clock,
        events,
        stop_check,
        settle_opts: h.clone(),
        last_preview_ms: None,
    };

    let steps = StepMoves {
        right: state.step_right,
        left: state.step_left,
        down: state.step_down,
    };
    let mut current = current_raw;

    if !state.step_down_pending {
        let row = state.current_row;
        let (drag, step) = if state.forward {
            (&right, steps.right)
        } else {
            (&left, steps.left)
        };
        let mut raw_tail = Vec::new();
        let mut stop: Option<SurveyStopReason> = None;
        let mut strokes = 0;
        let base_tiles = saved.manifest.tiles.len() as u32;
        events.emit(CoreEvent::RunProgress {
            phase: RunPhase::Capturing,
            row,
            keyframes: base_tiles,
            estimate: opts.estimate_keyframes,
        });
        loop {
            match rig.stroke(drag, &current)? {
                Stroke::Moved(f) => {
                    current = f.clone();
                    raw_tail.push(f);
                    events.emit(CoreEvent::RunProgress {
                        phase: RunPhase::Capturing,
                        row,
                        keyframes: base_tiles + raw_tail.len() as u32,
                        estimate: opts.estimate_keyframes,
                    });
                }
                Stroke::Unchanged(f) => {
                    current = f;
                    break;
                }
                Stroke::Stop(reason) => {
                    stop = Some(reason);
                    break;
                }
            }
            strokes += 1;
            if strokes >= opts.max_strokes_per_line {
                stop = Some(SurveyStopReason::EdgeReachedOrUnsure);
                break;
            }
        }

        if !raw_tail.is_empty() {
            events.emit(CoreEvent::RunProgress {
                phase: RunPhase::Saving,
                row,
                keyframes: base_tiles + raw_tail.len() as u32,
                estimate: opts.estimate_keyframes,
            });
            append_resumed_row_tail(
                &mut saved,
                ResumeTailInput {
                    row,
                    anchor_rect: current_rect,
                    raw_tail,
                    step,
                    down: steps.down,
                    store,
                    events,
                },
            )?;
            if let Some(st) = saved.to_run_state(
                opts,
                steps,
                false,
                stop.unwrap_or(SurveyStopReason::EdgeReached),
                false,
            ) {
                checkpoint(&saved.manifest, &saved.links, &st)?;
            }
        }

        if let Some(reason) = stop {
            return finish_run(
                saved, opts, steps, reason, false, false, start_ms, clock, events, checkpoint,
            );
        }
    }

    // Step down into the next new row (`saved.rows`), checking for bottom edge.
    match rig.stroke(&down, &current)? {
        Stroke::Moved(f) => current = f,
        Stroke::Unchanged(_) => {
            return finish_run(
                saved,
                opts,
                steps,
                SurveyStopReason::EdgeReached,
                true,
                false,
                start_ms,
                clock,
                events,
                checkpoint,
            );
        }
        Stroke::Stop(reason) => {
            return finish_run(
                saved, opts, steps, reason, false, true, start_ms, clock, events, checkpoint,
            );
        }
    }

    sweep_rows_loop(
        &mut rig, &mut saved, current, store, clock, events, checkpoint, opts, &right, &left,
        &down, start_ms,
    )
}

#[allow(clippy::too_many_arguments)]
fn sweep_rows_loop(
    rig: &mut Rig<'_>,
    saved: &mut Saved,
    mut current: Frame,
    store: &mut dyn TileStore,
    clock: &dyn Clock,
    events: &dyn EventSink,
    checkpoint: &mut RunCheckpointCallback<'_>,
    opts: &RunOptions,
    right: &Drag,
    left: &Drag,
    down: &Drag,
    start_ms: u64,
) -> Result<RunResult> {
    let mut steps = StepMoves {
        right: ground_move(right, opts.crop, saved.perspective.as_ref()),
        left: ground_move(left, opts.crop, saved.perspective.as_ref()),
        down: ground_move(down, opts.crop, saved.perspective.as_ref()),
    };
    let progress = |phase: RunPhase, row: u32, keyframes: u32| CoreEvent::RunProgress {
        phase,
        row,
        keyframes,
        estimate: opts.estimate_keyframes,
    };

    loop {
        let row = saved.rows;
        let forward = row.is_multiple_of(2);
        let (drag, step) = if forward {
            (right, steps.right)
        } else {
            (left, steps.left)
        };
        let mut raw = vec![current.clone()];
        events.emit(progress(
            RunPhase::Capturing,
            row,
            saved.manifest.tiles.len() as u32 + 1,
        ));
        let mut stop: Option<SurveyStopReason> = None;
        let mut strokes = 0;
        loop {
            match rig.stroke(drag, &current)? {
                Stroke::Moved(f) => {
                    current = f.clone();
                    raw.push(f);
                    events.emit(progress(
                        RunPhase::Capturing,
                        row,
                        saved.manifest.tiles.len() as u32 + raw.len() as u32,
                    ));
                }
                Stroke::Unchanged(f) => {
                    current = f;
                    break;
                }
                Stroke::Stop(reason) => {
                    stop = Some(reason);
                    break;
                }
            }
            strokes += 1;
            if strokes >= opts.max_strokes_per_line {
                stop = Some(SurveyStopReason::EdgeReachedOrUnsure);
                break;
            }
        }

        events.emit(progress(
            RunPhase::Saving,
            row,
            saved.manifest.tiles.len() as u32 + raw.len() as u32,
        ));
        let had_tilt = saved.perspective.is_some();
        save_row(
            saved,
            RowInput {
                raw,
                step,
                down: steps.down,
                crop: opts.crop,
                store,
                events,
            },
        )?;
        if !had_tilt && saved.perspective.is_some() {
            steps = StepMoves {
                right: ground_move(right, opts.crop, saved.perspective.as_ref()),
                left: ground_move(left, opts.crop, saved.perspective.as_ref()),
                down: ground_move(down, opts.crop, saved.perspective.as_ref()),
            };
        }
        if let Some(st) = saved.to_run_state(
            opts,
            steps,
            false,
            stop.unwrap_or(SurveyStopReason::EdgeReached),
            false,
        ) {
            checkpoint(&saved.manifest, &saved.links, &st)?;
        }

        if let Some(reason) = stop {
            let owned = std::mem::replace(
                saved,
                Saved {
                    manifest: Manifest {
                        level: opts.level,
                        crop_size: opts.crop.size,
                        tiles: Vec::new(),
                    },
                    links: Vec::new(),
                    prior_row: Vec::new(),
                    prev_row: Vec::new(),
                    last_row_links: Vec::new(),
                    rows: 0,
                    guessed: 0,
                    duplicates: 0,
                    pending: Vec::new(),
                    screen: ScreenOverlay::default(),
                    perspective: None,
                    perspective_fitted: false,
                    frame_size: None,
                },
            );
            return finish_run(
                owned, opts, steps, reason, false, false, start_ms, clock, events, checkpoint,
            );
        }
        if saved.rows >= opts.max_rows {
            let owned = std::mem::replace(
                saved,
                Saved {
                    manifest: Manifest {
                        level: opts.level,
                        crop_size: opts.crop.size,
                        tiles: Vec::new(),
                    },
                    links: Vec::new(),
                    prior_row: Vec::new(),
                    prev_row: Vec::new(),
                    last_row_links: Vec::new(),
                    rows: 0,
                    guessed: 0,
                    duplicates: 0,
                    pending: Vec::new(),
                    screen: ScreenOverlay::default(),
                    perspective: None,
                    perspective_fitted: false,
                    frame_size: None,
                },
            );
            return finish_run(
                owned,
                opts,
                steps,
                SurveyStopReason::EdgeReachedOrUnsure,
                false,
                true,
                start_ms,
                clock,
                events,
                checkpoint,
            );
        }

        // One stroke down; an unchanged picture means the bottom edge: done.
        match rig.stroke(down, &current)? {
            Stroke::Moved(f) => current = f,
            Stroke::Unchanged(_) => {
                let owned = std::mem::replace(
                    saved,
                    Saved {
                        manifest: Manifest {
                            level: opts.level,
                            crop_size: opts.crop.size,
                            tiles: Vec::new(),
                        },
                        links: Vec::new(),
                        prior_row: Vec::new(),
                        prev_row: Vec::new(),
                        last_row_links: Vec::new(),
                        rows: 0,
                        guessed: 0,
                        duplicates: 0,
                        pending: Vec::new(),
                        screen: ScreenOverlay::default(),
                        perspective: None,
                        perspective_fitted: false,
                        frame_size: None,
                    },
                );
                return finish_run(
                    owned,
                    opts,
                    steps,
                    SurveyStopReason::EdgeReached,
                    true,
                    false,
                    start_ms,
                    clock,
                    events,
                    checkpoint,
                );
            }
            Stroke::Stop(reason) => {
                let owned = std::mem::replace(
                    saved,
                    Saved {
                        manifest: Manifest {
                            level: opts.level,
                            crop_size: opts.crop.size,
                            tiles: Vec::new(),
                        },
                        links: Vec::new(),
                        prior_row: Vec::new(),
                        prev_row: Vec::new(),
                        last_row_links: Vec::new(),
                        rows: 0,
                        guessed: 0,
                        duplicates: 0,
                        pending: Vec::new(),
                        screen: ScreenOverlay::default(),
                        perspective: None,
                        perspective_fitted: false,
                        frame_size: None,
                    },
                );
                return finish_run(
                    owned, opts, steps, reason, false, true, start_ms, clock, events, checkpoint,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_run(
    saved: Saved,
    opts: &RunOptions,
    steps: StepMoves,
    reason: SurveyStopReason,
    complete: bool,
    step_down_pending: bool,
    start_ms: u64,
    clock: &dyn Clock,
    events: &dyn EventSink,
    checkpoint: &mut RunCheckpointCallback<'_>,
) -> Result<RunResult> {
    if let Some(st) = saved.to_run_state(opts, steps, complete, reason, step_down_pending) {
        checkpoint(&saved.manifest, &saved.links, &st)?;
    }
    let keyframes = saved.manifest.tiles.len() as u32;
    events.emit(CoreEvent::RunFinished {
        reason,
        detail: None,
        complete,
        rows: saved.rows,
        keyframes,
    });
    Ok(RunResult {
        keyframes,
        rows: saved.rows,
        reason,
        complete,
        perspective: saved.perspective,
        perspective_fitted: saved.perspective_fitted,
        guessed_links: saved.guessed,
        duplicates: saved.duplicates,
        duration_ms: clock.now_ms().saturating_sub(start_ms),
        manifest: saved.manifest,
        links: saved.links,
    })
}
