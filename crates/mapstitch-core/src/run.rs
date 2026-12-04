//! Full capture run (P3B, D22): one Run press moves to the top-left corner, sweeps the map row by
//! row (right, down, left, down, ...), keeps one keyframe per stroke, and stops a row or the whole
//! run where a stroke no longer changes the picture (the map edge). Keyframes are rectified with
//! the camera tilt (D21, fitted from the first row when none is saved), game banners are masked
//! out, links between neighbours are measured from the images (D10), and the manifest is valid
//! after every row (a stop keeps what was taken).
//!
//! Memory: only the current row's raw keyframes are held; earlier rows are read back from the
//! [`TileStore`] when the next row links to them.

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
use crate::still::StillOptions;
use crate::survey::{
    DEFAULT_PREVIEW_INTERVAL_MS, DEFAULT_SURVEY_HOLD_MS, DEFAULT_SURVEY_MOVE_MS,
    DEFAULT_SURVEY_STROKE_FRACTION, SurveyAxis, SurveyPassOptions, SurveyStopReason,
    build_axis_drag, classify_error, picture_unchanged, wait_for_settled_frame,
};

/// Score given to a link built from the stroke length when the images could not be matched.
/// It keeps every keyframe connected for the solver but loses to any measured link.
pub const GUESSED_LINK_SCORE: f32 = 0.02;
/// Side of the blocks used to find stationary game overlays (banners) between keyframes.
const OVERLAY_BLOCK: u32 = 16;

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
            stroke_fraction: DEFAULT_SURVEY_STROKE_FRACTION,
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

/// Marks blocks that stay identical at the same place in `frame` and `other` although the map
/// moved between them (game banners, fixed icons). Returns one flag per block, row-major.
fn stationary_blocks(frame: &Frame, other: &Frame) -> Vec<bool> {
    let size = frame.size();
    let bw = size.width / OVERLAY_BLOCK;
    let bh = size.height / OVERLAY_BLOCK;
    let mut out = vec![false; (bw * bh) as usize];
    if other.size() != size {
        return out;
    }
    for by in 0..bh {
        for bx in 0..bw {
            let (mut n, mut sum, mut sum2, mut diff) = (0i64, 0i64, 0i64, 0i64);
            let mut transparent = false;
            for y in by * OVERLAY_BLOCK..(by + 1) * OVERLAY_BLOCK {
                let ra = frame.row(y).expect("y < height");
                let rb = other.row(y).expect("y < height");
                for x in bx * OVERLAY_BLOCK..(bx + 1) * OVERLAY_BLOCK {
                    let i = x as usize * Frame::BYTES_PER_PIXEL;
                    if ra[i + 3] == 0 || rb[i + 3] == 0 {
                        transparent = true;
                        break;
                    }
                    let ga = grey(&ra[i..i + 3]) as i64;
                    let gb = grey(&rb[i..i + 3]) as i64;
                    n += 1;
                    sum += ga;
                    sum2 += ga * ga;
                    diff += (ga - gb).abs();
                }
                if transparent {
                    break;
                }
            }
            if transparent || n == 0 {
                continue;
            }
            let mean = sum as f64 / n as f64;
            let var = sum2 as f64 / n as f64 - mean * mean;
            let mad = diff as f64 / n as f64;
            // Textured (not flat water/grass) and unchanged at the same spot: an overlay.
            out[(by * bw + bx) as usize] = var > 36.0 && mad < 3.0;
        }
    }
    out
}

/// Makes the stationary-overlay blocks (grown by one block) of `frame` transparent so the
/// composer takes those pixels from a neighbour keyframe. Skips the mask when it would cover
/// more than a third of the frame (then the "map" itself did not move enough to judge).
fn mask_overlays(frame: &Frame, neighbours: &[&Frame]) -> Result<Frame> {
    let size = frame.size();
    let bw = size.width / OVERLAY_BLOCK;
    let bh = size.height / OVERLAY_BLOCK;
    if bw == 0 || bh == 0 || neighbours.is_empty() {
        return Ok(frame.clone());
    }
    let mut flags = vec![false; (bw * bh) as usize];
    for other in neighbours {
        for (f, s) in flags.iter_mut().zip(stationary_blocks(frame, other)) {
            *f |= s;
        }
    }
    let count = flags.iter().filter(|f| **f).count();
    if count == 0 || count * 3 > flags.len() {
        return Ok(frame.clone());
    }
    let mut grown = flags.clone();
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
                    px[y as usize * stride + x as usize * Frame::BYTES_PER_PIXEL + 3] = 0;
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
    /// (id, position) of the keyframes of the last saved row.
    prev_row: Vec<(TileId, Offset)>,
    rows: u32,
    guessed: u32,
    perspective: Option<Perspective>,
    perspective_fitted: bool,
    frame_size: Option<Size>,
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

fn link_or_guess(
    a: (TileId, &Frame),
    b: (TileId, &Frame),
    expected: Offset,
    links: &mut Vec<Link>,
    guessed: &mut u32,
) -> Result<Offset> {
    let size = a.1.size();
    let search = Size::new(size.width, size.height);
    let m =
        measure_offset_with_min_overlap(a.1, b.1, expected, search, DEFAULT_MIN_OVERLAP_FRACTION)?;
    if m.confident {
        links.push(Link {
            a: a.0,
            b: b.0,
            offset: m.offset,
            score: m.score,
            confident: true,
        });
        Ok(m.offset)
    } else {
        *guessed += 1;
        links.push(Link {
            a: a.0,
            b: b.0,
            offset: expected,
            score: GUESSED_LINK_SCORE,
            confident: true,
        });
        Ok(expected)
    }
}

/// Rectifies, masks, links and stores one finished row, then updates the manifest.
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

    if row == 0
        && saved.perspective.is_none()
        && raw.len() >= 3
        && let Ok(fit) = fit_perspective_from_frames(&raw)
        && fit.rms_after_px <= 2.0
        && fit.perspective.validate_for_size(crop.size).is_ok()
    {
        saved.perspective = Some(fit.perspective);
        saved.perspective_fitted = true;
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

    let mut positions: Vec<Offset> = Vec::with_capacity(rect.len());
    let mut this_row: Vec<(TileId, Offset)> = Vec::with_capacity(rect.len());
    for (i, frame) in rect.iter().enumerate() {
        let id = TileId { row, col: i as u32 };
        let mut neighbours: Vec<&Frame> = Vec::new();
        if i > 0 {
            neighbours.push(&rect[i - 1]);
        }
        if i + 1 < rect.len() {
            neighbours.push(&rect[i + 1]);
        }
        let masked = mask_overlays(frame, &neighbours)?;

        // Position along the row, from the previous keyframe of this row.
        let mut pos = if i == 0 {
            match saved.prev_row.last() {
                Some(&(_, last_pos)) => last_pos + down,
                None => Offset::ZERO,
            }
        } else {
            let prev_id = TileId {
                row,
                col: i as u32 - 1,
            };
            positions[i - 1]
                + link_or_guess(
                    (prev_id, &rect[i - 1]),
                    (id, frame),
                    step,
                    &mut saved.links,
                    &mut saved.guessed,
                )?
        };

        // Link to the nearest keyframe of the row above (measured from the images).
        if let Some(&(up_id, up_pos)) = saved
            .prev_row
            .iter()
            .min_by_key(|(_, p)| (p.dx - pos.dx).abs())
        {
            let up_frame = store.read_tile(up_id)?;
            let expected = pos - up_pos;
            let measured = link_or_guess(
                (up_id, &up_frame),
                (id, frame),
                expected,
                &mut saved.links,
                &mut saved.guessed,
            )?;
            if i == 0 {
                pos = up_pos + measured;
            }
        }

        store.write_tile(id, &masked)?;
        saved.manifest.tiles.push(TileEntry {
            id,
            file: format!("tiles/r{:03}_c{:03}.bmp", id.row, id.col),
        });
        positions.push(pos);
        this_row.push((id, pos));
    }

    saved.prev_row = this_row;
    saved.rows += 1;
    events.emit(CoreEvent::CaptureProgress {
        rows_done: saved.rows,
        tiles_done: saved.manifest.tiles.len() as u32,
    });
    Ok(())
}

/// Runs one full capture: corner, rows, edges. `checkpoint` is called after every saved row
/// with the manifest and links so far (the shell writes `manifest.json`).
#[allow(clippy::too_many_arguments)]
pub fn run_capture(
    frames: &mut dyn FrameSource,
    pointer: &mut dyn Pointer,
    store: &mut dyn TileStore,
    clock: &dyn Clock,
    events: &dyn EventSink,
    stop_check: &dyn Fn() -> Option<SurveyStopReason>,
    checkpoint: &mut dyn FnMut(&Manifest, &[Link]) -> Result<()>,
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
        prev_row: Vec::new(),
        rows: 0,
        guessed: 0,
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
    let finish = |saved: Saved, reason: SurveyStopReason, complete: bool| -> RunResult {
        let keyframes = saved.manifest.tiles.len() as u32;
        events.emit(CoreEvent::RunFinished {
            reason,
            complete,
            rows: saved.rows,
            keyframes,
        });
        RunResult {
            keyframes,
            rows: saved.rows,
            reason,
            complete,
            perspective: saved.perspective,
            perspective_fitted: saved.perspective_fitted,
            guessed_links: saved.guessed,
            duration_ms: clock.now_ms().saturating_sub(start_ms),
            manifest: saved.manifest,
            links: saved.links,
        }
    };

    if let Some(reason) = stop_check() {
        return Ok(finish(saved, reason, false));
    }
    let mut current = match rig.frames.grab(opts.crop) {
        Ok(f) => f,
        Err(e) => return Ok(finish(saved, classify_error(&e, stop_check), false)),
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
                Stroke::Stop(reason) => return Ok(finish(saved, reason, false)),
            }
            strokes += 1;
            if strokes >= opts.max_strokes_per_line {
                return Ok(finish(saved, SurveyStopReason::EdgeReachedOrUnsure, false));
            }
        }
    }

    // 2. Rows: sweep, keep a keyframe after every stroke that moved the picture.
    let step_right = ground_move(&right, opts.crop, opts.perspective.as_ref());
    let step_left = ground_move(&left, opts.crop, opts.perspective.as_ref());
    let step_down = ground_move(&down, opts.crop, opts.perspective.as_ref());
    loop {
        let row = saved.rows;
        let forward = row.is_multiple_of(2);
        let (drag, step) = if forward {
            (&right, step_right)
        } else {
            (&left, step_left)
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
        let down_expected = if saved.perspective.is_some() && opts.perspective.is_none() {
            // Tilt fitted on row 0: recompute the vertical step in ground pixels.
            ground_move(&down, opts.crop, saved.perspective.as_ref())
        } else {
            step_down
        };
        let step = if saved.perspective.is_some() && opts.perspective.is_none() {
            ground_move(drag, opts.crop, saved.perspective.as_ref())
        } else {
            step
        };
        save_row(
            &mut saved,
            RowInput {
                raw,
                step,
                down: down_expected,
                crop: opts.crop,
                store,
                events,
            },
        )?;
        checkpoint(&saved.manifest, &saved.links)?;

        if let Some(reason) = stop {
            return Ok(finish(saved, reason, false));
        }
        if saved.rows >= opts.max_rows {
            return Ok(finish(saved, SurveyStopReason::EdgeReachedOrUnsure, false));
        }

        // 3. One stroke down; an unchanged picture means the bottom edge: done.
        match rig.stroke(&down, &current)? {
            Stroke::Moved(f) => current = f,
            Stroke::Unchanged(_) => return Ok(finish(saved, SurveyStopReason::EdgeReached, true)),
            Stroke::Stop(reason) => return Ok(finish(saved, reason, false)),
        }
    }
}
