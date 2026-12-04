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
    DEFAULT_PREVIEW_INTERVAL_MS, DEFAULT_SURVEY_HOLD_MS, DEFAULT_SURVEY_MOVE_MS, SurveyAxis,
    SurveyPassOptions, SurveyStopReason, build_axis_drag, classify_error, picture_unchanged,
    wait_for_settled_frame,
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
    /// (id, position) of the keyframes of the last saved row.
    prev_row: Vec<(TileId, Offset)>,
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

/// Search window for links: the expected offset +/- one whole frame, so a stroke that moved
/// much less than expected (a partial stroke at the edge) is still found.
fn link_search(size: Size) -> Size {
    Size::new(size.width * 2, size.height * 2)
}

/// Measures the offset from `a` to `b`, falling back to `expected` (counted in `guessed`).
/// Returns (offset, score).
fn measure_or_guess(
    a: &Frame,
    b: &Frame,
    expected: Offset,
    guessed: &mut u32,
) -> Result<(Offset, f32)> {
    let m = measure_offset_with_min_overlap(
        a,
        b,
        expected,
        link_search(a.size()),
        DEFAULT_MIN_OVERLAP_FRACTION,
    )?;
    if m.confident {
        Ok((m.offset, m.score))
    } else {
        *guessed += 1;
        Ok((expected, GUESSED_LINK_SCORE))
    }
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

    // 1. Links along the row (measured from the images); near-duplicates are dropped.
    let dup = (
        size.width as i32 / DUPLICATE_FRACTION,
        size.height as i32 / DUPLICATE_FRACTION,
    );
    let mut kept: Vec<Frame> = Vec::with_capacity(rect.len());
    // Position of each kept keyframe relative to the first one.
    let mut rel: Vec<Offset> = Vec::with_capacity(rect.len());
    let mut row_links: Vec<(Offset, f32)> = Vec::new();
    for frame in rect {
        let Some(last) = kept.last() else {
            kept.push(frame);
            rel.push(Offset::ZERO);
            continue;
        };
        let m = measure_offset_with_min_overlap(
            last,
            &frame,
            step,
            link_search(size),
            DEFAULT_MIN_OVERLAP_FRACTION,
        )?;
        if m.confident && m.offset.dx.abs() < dup.0 && m.offset.dy.abs() < dup.1 {
            // Keep the newer picture (it reaches further, e.g. a partial stroke at the edge)
            // in place of the older one, so no strip of map is lost.
            saved.duplicates += 1;
            let last = kept.len() - 1;
            kept[last] = frame;
            if let Some(link) = row_links.last_mut() {
                rel[last] = rel[last] + m.offset;
                link.0 = link.0 + m.offset;
                link.1 = link.1.min(m.score);
            }
            continue;
        }
        let link = if m.confident {
            (m.offset, m.score)
        } else {
            saved.guessed += 1;
            (step, GUESSED_LINK_SCORE)
        };
        rel.push(rel[rel.len() - 1] + link.0);
        row_links.push(link);
        kept.push(frame);
    }
    let ids: Vec<TileId> = (0..kept.len() as u32)
        .map(|col| TileId { row, col })
        .collect();
    for (i, link) in row_links.into_iter().enumerate() {
        push_link(&mut saved.links, ids[i], ids[i + 1], link);
    }

    // 2. Place the row under the previous one and link every keyframe to the nearest keyframe
    //    of the row above.
    let mut base = match saved.prev_row.last() {
        Some(&(_, last_pos)) => last_pos + down,
        None => Offset::ZERO,
    };
    // The row above, unmasked (same order as `saved.prev_row`).
    let mut above = std::mem::take(&mut saved.pending);
    // Per kept keyframe: (index into `above`, measured offset from that keyframe to this one).
    let mut ups: Vec<Option<(usize, Offset)>> = vec![None; kept.len()];
    for (i, frame) in kept.iter().enumerate() {
        let pos = base + rel[i];
        let Some((ui, &(up_id, up_pos))) = saved
            .prev_row
            .iter()
            .enumerate()
            .min_by_key(|(_, (_, p))| (p.dx - pos.dx).abs())
        else {
            continue;
        };
        let link = match above.get(ui) {
            Some(p) => measure_or_guess(&p.frame, frame, pos - up_pos, &mut saved.guessed)?,
            None => {
                let up = store.read_tile(up_id)?;
                measure_or_guess(&up, frame, pos - up_pos, &mut saved.guessed)?
            }
        };
        if i == 0 {
            base = up_pos + link.0;
        }
        ups[i] = Some((ui, link.0));
        push_link(&mut saved.links, up_id, ids[i], link);
    }
    let positions: Vec<Offset> = rel.iter().map(|r| base + *r).collect();

    // 3. Vote on overlays with the aligned neighbours (along the row and the row above).
    //    First learn where fixed screen overlays sit (votes along the row), then vote again
    //    without witnesses that show such an overlay at the matching spot.
    for (i, frame) in kept.iter().enumerate() {
        let mut p = Pending::new(ids[i], frame.clone());
        if i > 0 {
            p.vote(&kept[i - 1], rel[i] - rel[i - 1], &[]);
        }
        if i + 1 < kept.len() {
            p.vote(&kept[i + 1], rel[i] - rel[i + 1], &[]);
        }
        saved.screen.add(&p.known, &p.disagree);
    }
    let screen = saved.screen.mask(size);
    let mut row_pending: Vec<Pending> = Vec::with_capacity(kept.len());
    for (i, frame) in kept.iter().enumerate() {
        let mut p = Pending::new(ids[i], frame.clone());
        if i > 0 {
            p.vote(&kept[i - 1], rel[i] - rel[i - 1], &screen);
        }
        if i + 1 < kept.len() {
            p.vote(&kept[i + 1], rel[i] - rel[i + 1], &screen);
        }
        if let Some((ui, off)) = ups[i]
            && let Some(up) = above.get(ui)
        {
            p.vote(&up.frame, off, &screen);
        }
        row_pending.push(p);
    }

    // 4. The row above gets the votes of this row (it could not see below before) and is
    //    written for the last time.
    for (j, up) in above.iter_mut().enumerate() {
        let up_pos = saved
            .prev_row
            .get(j)
            .map(|&(_, p)| p)
            .unwrap_or(Offset::ZERO);
        for (i, frame) in kept.iter().enumerate() {
            let rel_up = match ups[i] {
                Some((ui, off)) if ui == j => -off,
                _ => up_pos - positions[i],
            };
            up.vote(frame, rel_up, &screen);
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
            duplicates: saved.duplicates,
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
