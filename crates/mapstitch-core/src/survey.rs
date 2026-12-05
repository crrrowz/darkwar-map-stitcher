//! Pure map-survey runner: measures full width and height by dragging inside the crop,
//! tracking frame-to-frame offsets, checking scale against the reference frame, and stopping
//! safely on edges, unconfident matches, or user/safety stop signals.

use serde::{Deserialize, Serialize};

use crate::drag::{DEFAULT_DRAG_MARGIN_PX, inner_crop_bounds};
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::{Point, Rect, Size};
use crate::perspective::Perspective;
use crate::ports::{Clock, CoreEvent, Drag, EventSink, FrameSource, Pointer};
use crate::preview::{MAX_LIVE_PREVIEW_WIDTH, encode_preview_max_width};
use crate::scale::{ScaleCheck, ScaleStatus, check_scale};
use crate::still::{StillOptions, frame_difference};
use crate::tracker::{Tracker, TrackerOptions};

pub const DEFAULT_SURVEY_STROKE_FRACTION: f32 = 0.55;
pub const DEFAULT_SURVEY_MOVE_MS: u32 = 350;
pub const DEFAULT_SURVEY_HOLD_MS: u32 = 150;
pub const DEFAULT_EDGE_TOLERANCE_PX: u32 = 4;
pub const DEFAULT_PREVIEW_INTERVAL_MS: u64 = 200;
pub const DEFAULT_SURVEY_MAX_STROKES: u32 = 250;
/// Mean grey difference at or below which two settled frames count as "the picture did not
/// change": the map did not move, so the stroke hit the map edge.
pub const DEFAULT_EDGE_UNCHANGED_THRESHOLD: f32 = 1.5;
/// Unsure matches in a row (picture changes but cannot be matched) before the pass gives up.
pub const DEFAULT_MAX_UNSURE_IN_ROW: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurveyAxis {
    Width,
    Height,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurveyPhase {
    SeekingEdge,
    Measuring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurveyStopReason {
    EdgeReached,
    EdgeReachedOrUnsure,
    ZoomChanged,
    Stopped,
    Hotkey,
    FocusLost,
    CursorMoved,
    WindowClosed,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurveyPassOptions {
    pub crop: Rect,
    pub axis: SurveyAxis,
    pub seek_start_edge: bool,
    pub drag_margin_px: u32,
    pub stroke_fraction: f32,
    pub move_ms: u32,
    pub hold_ms: u32,
    pub edge_tolerance_px: u32,
    pub still_opts: StillOptions,
    pub preview_interval_ms: u64,
    pub max_strokes: u32,
    /// Camera tilt for this level and crop (D21). When set, every frame is rectified before
    /// tracking, so steps are measured on the flat ground and totals are in ground pixels.
    /// Without it, a tilted camera makes full strokes match unconfidently and the pass stops early.
    pub perspective: Option<Perspective>,
}

impl SurveyPassOptions {
    pub fn new(crop: Rect, axis: SurveyAxis) -> Self {
        Self {
            crop,
            axis,
            seek_start_edge: true,
            drag_margin_px: DEFAULT_DRAG_MARGIN_PX,
            stroke_fraction: DEFAULT_SURVEY_STROKE_FRACTION,
            move_ms: DEFAULT_SURVEY_MOVE_MS,
            hold_ms: DEFAULT_SURVEY_HOLD_MS,
            edge_tolerance_px: DEFAULT_EDGE_TOLERANCE_PX,
            still_opts: StillOptions::default(),
            preview_interval_ms: DEFAULT_PREVIEW_INTERVAL_MS,
            max_strokes: DEFAULT_SURVEY_MAX_STROKES,
            perspective: None,
        }
    }

    /// Size of the frames the tracker sees (the rectified size when a perspective is set).
    fn track_size(&self) -> Result<Size> {
        match &self.perspective {
            Some(p) => p.rectified_size(self.crop.size),
            None => Ok(self.crop.size),
        }
    }
}

/// True when the picture did not change between two settled frames (the map did not move).
/// Owner rule (D22): the picture also counts as unchanged when at least
/// [`EDGE_SAME_PIXEL_FRACTION`] of the pixels kept their grey level (within
/// [`EDGE_SAME_PIXEL_TOLERANCE`]), so a walking unit or a banner does not hide the edge.
/// On sparse L2 grass (`>90%` uniform ground with scattered icons/lines, possibly plus a static
/// screen banner), panning changes the positions of those non-banner textured blocks: require
/// that fewer than 25% of textured `16x16` blocks disagreed when `>= 4` textured blocks exist.
pub(crate) fn picture_unchanged(a: &Frame, b: &Frame) -> Result<bool> {
    let mean_diff = frame_difference(a, b)?;
    if mean_diff <= 0.15 {
        return Ok(true);
    }
    let size = a.size();
    let grey = |p: &[u8]| (p[0] as i32 + 2 * p[1] as i32 + p[2] as i32) / 4;
    let (mut same, mut total) = (0u64, 0u64);
    for y in (0..size.height).step_by(2) {
        let ra = a
            .row(y)
            .ok_or_else(|| Error::Invalid("row out of range".into()))?;
        let rb = b
            .row(y)
            .ok_or_else(|| Error::Invalid("row out of range".into()))?;
        for x in (0..size.width as usize).step_by(2) {
            let i = x * Frame::BYTES_PER_PIXEL;
            let ga = grey(&ra[i..i + 3]);
            let gb = grey(&rb[i..i + 3]);
            if (ga - gb).abs() <= EDGE_SAME_PIXEL_TOLERANCE {
                same += 1;
            }
            total += 1;
        }
    }
    if total == 0 || (same as f64) < total as f64 * EDGE_SAME_PIXEL_FRACTION {
        return Ok(false);
    }

    // Check 16x16 blocks so sparse moved map icons cannot masquerade as unchanged terrain.
    let blk = 16usize;
    let bw = size.width as usize / blk;
    let bh = size.height as usize / blk;
    let (mut textured, mut changed_textured) = (0usize, 0usize);
    for by in 0..bh {
        for bx in 0..bw {
            let (mut min_a, mut max_a) = (255i32, 0i32);
            let (mut min_b, mut max_b) = (255i32, 0i32);
            let mut diff_sum = 0i32;
            let mut cnt = 0i32;
            for dy in (0..blk).step_by(2) {
                let ra = a.row((by * blk + dy) as u32).expect("y < h");
                let rb = b.row((by * blk + dy) as u32).expect("y < h");
                for dx in (0..blk).step_by(2) {
                    let i = (bx * blk + dx) * Frame::BYTES_PER_PIXEL;
                    let ga = grey(&ra[i..i + 3]);
                    let gb = grey(&rb[i..i + 3]);
                    min_a = min_a.min(ga);
                    max_a = max_a.max(ga);
                    min_b = min_b.min(gb);
                    max_b = max_b.max(gb);
                    diff_sum += (ga - gb).abs();
                    cnt += 1;
                }
            }
            let span_a = max_a - min_a;
            let span_b = max_b - min_b;
            if span_a >= EDGE_BLOCK_CONTRAST_SPAN || span_b >= EDGE_BLOCK_CONTRAST_SPAN {
                textured += 1;
                if diff_sum > cnt * EDGE_BLOCK_CHANGE_MEAN {
                    changed_textured += 1;
                }
            }
        }
    }
    Ok(textured < 4 || changed_textured * 4 <= textured)
}

/// Share of pixels that must keep their grey level for "the picture did not change" (owner: 90 %).
const EDGE_SAME_PIXEL_FRACTION: f64 = 0.90;
/// Grey-level difference still counted as "the same pixel" (capture noise, light flicker).
const EDGE_SAME_PIXEL_TOLERANCE: i32 = 6;
/// Min-to-max grey span inside a 16x16 block for it to hold an icon/road/border/overlay.
const EDGE_BLOCK_CONTRAST_SPAN: i32 = 24;
/// Mean per-pixel grey difference above which a textured 16x16 block counts as moved.
const EDGE_BLOCK_CHANGE_MEAN: i32 = 8;

/// Rectifies `frame` with the pass perspective, or returns it unchanged.
fn track_frame(opts: &SurveyPassOptions, frame: &Frame) -> Result<Frame> {
    match &opts.perspective {
        Some(p) => p.rectify(frame),
        None => Ok(frame.clone()),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurveyPassResult {
    pub axis: SurveyAxis,
    pub total_px: u32,
    pub measured_span_px: u32,
    pub has_measurement: bool,
    pub partial: bool,
    pub strokes: u32,
    pub duration_ms: u64,
    pub reason: SurveyStopReason,
    pub reference_frame: Option<Frame>,
    pub scale_check: Option<ScaleCheck>,
}

fn is_window_closed_error(err: &Error) -> bool {
    matches!(err, Error::Invalid(msg) if msg.contains("no longer exists"))
}

pub(crate) fn classify_error(
    err: &Error,
    stop_check: &dyn Fn() -> Option<SurveyStopReason>,
) -> SurveyStopReason {
    if let Some(reason) = stop_check() {
        return reason;
    }
    if is_window_closed_error(err) {
        SurveyStopReason::WindowClosed
    } else {
        SurveyStopReason::Error
    }
}

fn emit_preview_if_due(
    frame: &Frame,
    clock: &dyn Clock,
    events: &dyn EventSink,
    last_preview_ms: &mut Option<u64>,
    interval_ms: u64,
) {
    let now = clock.now_ms();
    let due = match *last_preview_ms {
        None => true,
        Some(prev) => now.saturating_sub(prev) >= interval_ms,
    };
    if due && let Ok(preview) = encode_preview_max_width(frame, MAX_LIVE_PREVIEW_WIDTH) {
        *last_preview_ms = Some(now);
        events.emit(CoreEvent::SurveyPreview {
            data_url: preview.data_url,
            width: preview.width,
            height: preview.height,
        });
    }
}

pub(crate) fn wait_for_settled_frame(
    frames: &mut dyn FrameSource,
    region: Rect,
    clock: &dyn Clock,
    events: &dyn EventSink,
    stop_check: &dyn Fn() -> Option<SurveyStopReason>,
    opts: &SurveyPassOptions,
    last_preview_ms: &mut Option<u64>,
) -> std::result::Result<Frame, SurveyStopReason> {
    if let Some(reason) = stop_check() {
        return Err(reason);
    }
    let start = clock.now_ms();
    let mut prev = frames
        .grab(region)
        .map_err(|e| classify_error(&e, stop_check))?;
    emit_preview_if_due(
        &prev,
        clock,
        events,
        last_preview_ms,
        opts.preview_interval_ms,
    );

    let interval = opts.still_opts.interval_ms.max(1);
    loop {
        if let Some(reason) = stop_check() {
            return Err(reason);
        }
        let elapsed = clock.now_ms().saturating_sub(start);
        if elapsed >= opts.still_opts.max_wait_ms {
            return Err(SurveyStopReason::Error);
        }
        clock.sleep_ms(interval);
        if let Some(reason) = stop_check() {
            return Err(reason);
        }
        let next = frames
            .grab(region)
            .map_err(|e| classify_error(&e, stop_check))?;
        emit_preview_if_due(
            &next,
            clock,
            events,
            last_preview_ms,
            opts.preview_interval_ms,
        );

        match frame_difference(&prev, &next) {
            Ok(diff) if diff <= opts.still_opts.threshold => return Ok(next),
            Ok(_) => prev = next,
            Err(e) => return Err(classify_error(&e, stop_check)),
        }
    }
}

pub(crate) fn build_axis_drag(opts: &SurveyPassOptions, safe: Rect, forward: bool) -> Drag {
    let center = safe.center();
    match opts.axis {
        SurveyAxis::Width => {
            let max_span = (safe.size.width.saturating_sub(1)) as i32;
            let len = ((opts.crop.size.width as f32 * opts.stroke_fraction).round() as i32)
                .clamp(16.min(max_span), max_span);
            let left_x = (center.x - len / 2).max(safe.left());
            let right_x = (left_x + len).min(safe.right() - 1);
            // Moving view right (+x) drags mouse from right to left; seeking left (-x) drags left to right.
            let (from_x, to_x) = if forward {
                (right_x, left_x)
            } else {
                (left_x, right_x)
            };
            Drag {
                from: Point::new(from_x, center.y),
                to: Point::new(to_x, center.y),
                move_ms: opts.move_ms,
                hold_ms: opts.hold_ms,
            }
        }
        SurveyAxis::Height => {
            let max_span = (safe.size.height.saturating_sub(1)) as i32;
            let len = ((opts.crop.size.height as f32 * opts.stroke_fraction).round() as i32)
                .clamp(16.min(max_span), max_span);
            let top_y = (center.y - len / 2).max(safe.top());
            let bottom_y = (top_y + len).min(safe.bottom() - 1);
            // Moving view down (+y) drags mouse from bottom to top; seeking up (-y) drags top to bottom.
            let (from_y, to_y) = if forward {
                (bottom_y, top_y)
            } else {
                (top_y, bottom_y)
            };
            Drag {
                from: Point::new(center.x, from_y),
                to: Point::new(center.x, to_y),
                move_ms: opts.move_ms,
                hold_ms: opts.hold_ms,
            }
        }
    }
}

fn finish_survey(events: &dyn EventSink, result: SurveyPassResult) -> Result<SurveyPassResult> {
    events.emit(CoreEvent::SurveyFinished {
        axis: result.axis,
        reason: result.reason,
        partial: result.partial,
        total_px: result.total_px,
        strokes: result.strokes,
        scale_status: result.scale_check.map(|s| s.status),
    });
    Ok(result)
}

/// Runs one width or height survey pass using injected ports and a stop check.
pub fn run_survey_pass(
    frames: &mut dyn FrameSource,
    pointer: &mut dyn Pointer,
    clock: &dyn Clock,
    events: &dyn EventSink,
    stop_check: &dyn Fn() -> Option<SurveyStopReason>,
    reference_for_scale: Option<&Frame>,
    opts: &SurveyPassOptions,
) -> Result<SurveyPassResult> {
    if opts.crop.size.width < 64 || opts.crop.size.height < 64 {
        return Err(Error::Invalid("survey crop must be at least 64x64".into()));
    }
    if !opts.stroke_fraction.is_finite() || !(0.10..=0.70).contains(&opts.stroke_fraction) {
        return Err(Error::Invalid(format!(
            "survey stroke_fraction {} must be in 0.10..=0.70",
            opts.stroke_fraction
        )));
    }
    if opts.max_strokes == 0 {
        return Err(Error::Invalid("survey max_strokes must be > 0".into()));
    }
    if let Some(p) = &opts.perspective {
        p.validate_for_size(opts.crop.size)?;
    }
    let track_size = opts.track_size()?;

    let safe = inner_crop_bounds(opts.crop, opts.drag_margin_px)?;
    let pass_start_ms = clock.now_ms();
    let mut last_preview_ms: Option<u64> = None;

    if let Some(reason) = stop_check() {
        return finish_survey(
            events,
            SurveyPassResult {
                axis: opts.axis,
                total_px: 0,
                measured_span_px: 0,
                has_measurement: false,
                partial: false,
                strokes: 0,
                duration_ms: 0,
                reason,
                reference_frame: None,
                scale_check: None,
            },
        );
    }

    let initial_frame = match frames.grab(opts.crop) {
        Ok(f) => f,
        Err(e) => {
            return finish_survey(
                events,
                SurveyPassResult {
                    axis: opts.axis,
                    total_px: 0,
                    measured_span_px: 0,
                    has_measurement: false,
                    partial: false,
                    strokes: 0,
                    duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                    reason: classify_error(&e, stop_check),
                    reference_frame: None,
                    scale_check: None,
                },
            );
        }
    };
    emit_preview_if_due(
        &initial_frame,
        clock,
        events,
        &mut last_preview_ms,
        opts.preview_interval_ms,
    );

    let mut scale_check: Option<ScaleCheck> = None;
    if let Some(ref_frame) = reference_for_scale {
        let sc = check_scale(ref_frame, &initial_frame)?;
        scale_check = Some(sc);
        if sc.status == ScaleStatus::ZoomChanged {
            return finish_survey(
                events,
                SurveyPassResult {
                    axis: opts.axis,
                    total_px: 0,
                    measured_span_px: 0,
                    has_measurement: false,
                    partial: false,
                    strokes: 0,
                    duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                    reason: SurveyStopReason::ZoomChanged,
                    reference_frame: None,
                    scale_check,
                },
            );
        }
    }

    // Phase 1: Optional seek to start edge (left edge for width, top edge for height).
    let mut total_strokes: u32 = 0;
    let mut start_frame = initial_frame;
    if opts.seek_start_edge {
        let seek_drag = build_axis_drag(opts, safe, false);
        let mut seek_tracker = Tracker::new(TrackerOptions::for_frame_size(track_size))?;
        seek_tracker.feed(track_frame(opts, &start_frame)?)?;
        let mut seek_strokes = 0u32;
        let mut seek_unsure = 0u32;

        while seek_strokes < opts.max_strokes {
            if let Some(reason) = stop_check() {
                return finish_survey(
                    events,
                    SurveyPassResult {
                        axis: opts.axis,
                        total_px: 0,
                        measured_span_px: 0,
                        has_measurement: false,
                        partial: false,
                        strokes: total_strokes,
                        duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                        reason,
                        reference_frame: None,
                        scale_check,
                    },
                );
            }

            if let Err(e) = pointer.drag(&seek_drag) {
                return finish_survey(
                    events,
                    SurveyPassResult {
                        axis: opts.axis,
                        total_px: 0,
                        measured_span_px: 0,
                        has_measurement: false,
                        partial: false,
                        strokes: total_strokes,
                        duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                        reason: classify_error(&e, stop_check),
                        reference_frame: None,
                        scale_check,
                    },
                );
            }

            let settled = match wait_for_settled_frame(
                frames,
                opts.crop,
                clock,
                events,
                stop_check,
                opts,
                &mut last_preview_ms,
            ) {
                Ok(f) => f,
                Err(reason) => {
                    return finish_survey(
                        events,
                        SurveyPassResult {
                            axis: opts.axis,
                            total_px: 0,
                            measured_span_px: 0,
                            has_measurement: false,
                            partial: false,
                            strokes: total_strokes,
                            duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                            reason,
                            reference_frame: None,
                            scale_check,
                        },
                    );
                }
            };

            seek_strokes += 1;
            total_strokes += 1;
            // Edge rule (owner): the stroke did not change the picture -> the map is at its edge,
            // unless the matcher confidently saw a real move (plain green can look 90 % alike).
            let unchanged = picture_unchanged(&start_frame, &settled)?;
            let step = seek_tracker.feed(track_frame(opts, &settled)?)?;
            let seek_delta = match opts.axis {
                SurveyAxis::Width => -step.step.dx,
                SurveyAxis::Height => -step.step.dy,
            };
            if unchanged && !(step.confident && seek_delta > opts.edge_tolerance_px as i32) {
                start_frame = settled;
                break;
            }
            if !step.confident {
                // The picture moved but could not be matched: keep going toward the edge.
                seek_unsure += 1;
                start_frame = settled;
                events.emit(CoreEvent::SurveyProgress {
                    axis: opts.axis,
                    phase: SurveyPhase::SeekingEdge,
                    strokes: total_strokes,
                    last_step_px: 0,
                    total_px: 0,
                    confident: false,
                });
                if seek_unsure < DEFAULT_MAX_UNSURE_IN_ROW {
                    continue;
                }
                return finish_survey(
                    events,
                    SurveyPassResult {
                        axis: opts.axis,
                        total_px: 0,
                        measured_span_px: 0,
                        has_measurement: false,
                        partial: false,
                        strokes: total_strokes,
                        duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                        reason: SurveyStopReason::EdgeReachedOrUnsure,
                        reference_frame: None,
                        scale_check,
                    },
                );
            }
            seek_unsure = 0;
            let seek_moved = match opts.axis {
                SurveyAxis::Width => -step.step.dx,
                SurveyAxis::Height => -step.step.dy,
            };
            events.emit(CoreEvent::SurveyProgress {
                axis: opts.axis,
                phase: SurveyPhase::SeekingEdge,
                strokes: total_strokes,
                last_step_px: seek_moved,
                total_px: 0,
                confident: true,
            });
            start_frame = settled;
            if seek_moved <= opts.edge_tolerance_px as i32 {
                break;
            }
        }

        // Re-check scale at the start edge if initial check was inconclusive.
        if let Some(ref_frame) = reference_for_scale
            && scale_check.is_some_and(|s| s.status == ScaleStatus::Inconclusive)
        {
            let sc = check_scale(ref_frame, &start_frame)?;
            scale_check = Some(sc);
            if sc.status == ScaleStatus::ZoomChanged {
                return finish_survey(
                    events,
                    SurveyPassResult {
                        axis: opts.axis,
                        total_px: 0,
                        measured_span_px: 0,
                        has_measurement: false,
                        partial: false,
                        strokes: total_strokes,
                        duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
                        reason: SurveyStopReason::ZoomChanged,
                        reference_frame: None,
                        scale_check,
                    },
                );
            }
        }
    }

    // Phase 2: Measure across the map (left -> right for Width, top -> bottom for Height).
    let reference_out = Some(start_frame.clone());
    let crop_span = match opts.axis {
        SurveyAxis::Width => track_size.width,
        SurveyAxis::Height => track_size.height,
    };
    let measure_drag = build_axis_drag(opts, safe, true);
    let mut tracker = Tracker::new(TrackerOptions::for_frame_size(track_size))?;
    tracker.feed(track_frame(opts, &start_frame)?)?;

    let mut accumulated_span: i64 = 0;
    let mut measure_strokes: u32 = 0;
    let mut partial = false;
    let mut stop_reason = SurveyStopReason::EdgeReached;
    let mut prev_settled = start_frame.clone();
    let mut unsure_in_row = 0u32;
    let mut guessed_steps = 0u32;
    let mut last_good_delta: Option<i32> = None;
    let stroke_len = match opts.axis {
        SurveyAxis::Width => (measure_drag.from.x - measure_drag.to.x).abs(),
        SurveyAxis::Height => (measure_drag.from.y - measure_drag.to.y).abs(),
    };

    events.emit(CoreEvent::SurveyProgress {
        axis: opts.axis,
        phase: SurveyPhase::Measuring,
        strokes: total_strokes,
        last_step_px: 0,
        total_px: crop_span,
        confident: true,
    });

    while measure_strokes < opts.max_strokes {
        if let Some(reason) = stop_check() {
            partial = true;
            stop_reason = reason;
            break;
        }

        if let Err(e) = pointer.drag(&measure_drag) {
            partial = true;
            stop_reason = classify_error(&e, stop_check);
            break;
        }

        let settled = match wait_for_settled_frame(
            frames,
            opts.crop,
            clock,
            events,
            stop_check,
            opts,
            &mut last_preview_ms,
        ) {
            Ok(f) => f,
            Err(reason) => {
                partial = true;
                stop_reason = reason;
                break;
            }
        };

        measure_strokes += 1;
        total_strokes += 1;
        // Edge rule (owner): the stroke did not change the picture -> the far edge is reached,
        // unless the matcher confidently saw a real move (plain green can look 90 % alike).
        let unchanged = picture_unchanged(&prev_settled, &settled)?;
        prev_settled = settled.clone();
        let step = tracker.feed(track_frame(opts, &settled)?)?;
        let step_delta = match opts.axis {
            SurveyAxis::Width => step.step.dx,
            SurveyAxis::Height => step.step.dy,
        };
        if unchanged && !(step.confident && step_delta > opts.edge_tolerance_px as i32) {
            stop_reason = SurveyStopReason::EdgeReached;
            break;
        }
        if !step.confident {
            // The picture moved but could not be matched. Do not stop: count this stroke as the
            // last good step (or the stroke length) and mark the total as estimated (partial).
            unsure_in_row += 1;
            guessed_steps += 1;
            if unsure_in_row >= DEFAULT_MAX_UNSURE_IN_ROW {
                partial = true;
                stop_reason = SurveyStopReason::EdgeReachedOrUnsure;
                break;
            }
            let guess = last_good_delta.unwrap_or(stroke_len);
            accumulated_span += guess as i64;
            let cur_total = (accumulated_span.max(0) as u32).saturating_add(crop_span);
            events.emit(CoreEvent::SurveyProgress {
                axis: opts.axis,
                phase: SurveyPhase::Measuring,
                strokes: total_strokes,
                last_step_px: guess,
                total_px: cur_total,
                confident: false,
            });
            continue;
        }
        unsure_in_row = 0;

        let delta = match opts.axis {
            SurveyAxis::Width => step.step.dx,
            SurveyAxis::Height => step.step.dy,
        };
        if delta <= opts.edge_tolerance_px as i32 {
            partial = false;
            stop_reason = SurveyStopReason::EdgeReached;
            break;
        }

        last_good_delta = Some(delta);
        accumulated_span += delta as i64;
        let cur_total = (accumulated_span.max(0) as u32).saturating_add(crop_span);
        events.emit(CoreEvent::SurveyProgress {
            axis: opts.axis,
            phase: SurveyPhase::Measuring,
            strokes: total_strokes,
            last_step_px: delta,
            total_px: cur_total,
            confident: true,
        });
    }

    if measure_strokes >= opts.max_strokes && stop_reason == SurveyStopReason::EdgeReached {
        partial = true;
        stop_reason = SurveyStopReason::EdgeReachedOrUnsure;
    }

    if guessed_steps > 0 {
        partial = true;
    }
    let measured_span_px = accumulated_span.max(0) as u32;
    let total_px = measured_span_px.saturating_add(crop_span);
    finish_survey(
        events,
        SurveyPassResult {
            axis: opts.axis,
            total_px,
            measured_span_px,
            has_measurement: true,
            partial,
            strokes: total_strokes,
            duration_ms: clock.now_ms().saturating_sub(pass_start_ms),
            reason: stop_reason,
            reference_frame: reference_out,
            scale_check,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Textured test frame: a deterministic pseudo-random grey pattern in 4 x 4 blocks.
    fn textured(w: u32, h: u32, shift_x: u32) -> Frame {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let bx = (x + shift_x) / 4;
                let by = y / 4;
                let v = (bx.wrapping_mul(2_654_435_761) ^ by.wrapping_mul(40_503)) >> 7;
                let g = (v % 200) as u8 + 20;
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[g, g, g, 255]);
            }
        }
        Frame::new(Size::new(w, h), (w * 4) as usize, px).expect("frame")
    }

    /// Paints `count` solid squares of side `side` at fixed spots (a moving unit or a banner).
    fn with_squares(frame: &Frame, count: u32, side: u32) -> Frame {
        let size = frame.size();
        let mut px = Vec::with_capacity((size.width * size.height * 4) as usize);
        for y in 0..size.height {
            px.extend_from_slice(&frame.row(y).expect("row")[..(size.width * 4) as usize]);
        }
        for k in 0..count {
            let x0 = (k * 37) % (size.width - side);
            let y0 = (k * 53) % (size.height - side);
            for y in y0..y0 + side {
                for x in x0..x0 + side {
                    let i = ((y * size.width + x) * 4) as usize;
                    px[i..i + 4].copy_from_slice(&[250, 0, 250, 255]);
                }
            }
        }
        Frame::new(size, (size.width * 4) as usize, px).expect("frame")
    }

    #[test]
    fn edge_rule_ignores_a_few_moving_things_but_not_a_moved_map() {
        let a = textured(200, 160, 0);
        // ~6 % of the picture changes (a unit walking, a banner): still "the same picture".
        let busy = with_squares(&a, 4, 22);
        assert!(picture_unchanged(&a, &busy).expect("compare"));
        // The map moved by 12 px: the picture changed.
        let moved = textured(200, 160, 12);
        assert!(!picture_unchanged(&a, &moved).expect("compare"));
        // ~20 % changed: not the same picture.
        let very_busy = with_squares(&a, 12, 22);
        assert!(!picture_unchanged(&a, &very_busy).expect("compare"));
    }
}
