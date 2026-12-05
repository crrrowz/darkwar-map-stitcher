use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::{Frame, GrayImage};
use crate::geometry::{Offset, Size};
use crate::matching::{
    local_high_pass_pixels, measure_offset, patch_stats, patch_zncc, suppress_stationary_overlays,
};
use crate::still::frame_difference;

/// 2D floating-point coordinate in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PointF {
    pub x: f64,
    pub y: f64,
}

impl PointF {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Homography between the tilted game camera crop and the flat ground plane,
/// normalized so scale at `(center_x, center_y)` is `1:1`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Perspective {
    pub center_x: f64,
    pub center_y: f64,
    /// Vertical perspective slope (`1 / horizon_distance_px`): positive when the top of the frame
    /// is farther from the camera than the bottom.
    pub tilt_y: f64,
    /// Horizontal perspective slope (small camera roll of the horizon line).
    pub tilt_x: f64,
    /// Horizontal optical-center shear when the crop is offset horizontally from the game centre.
    pub shear_x: f64,
}

impl Perspective {
    /// Minimum projective denominator at any frame corner (`1 + k_x u + k_y v`).
    pub const MIN_CORNER_DENOM: f64 = 0.15;

    pub const fn identity() -> Self {
        Self {
            center_x: 0.0,
            center_y: 0.0,
            tilt_y: 0.0,
            tilt_x: 0.0,
            shear_x: 0.0,
        }
    }

    pub fn from_params(frame_size: Size, tilt_y: f64, tilt_x: f64, shear_x: f64) -> Result<Self> {
        let p = Self {
            center_x: frame_size.width as f64 * 0.5,
            center_y: frame_size.height as f64 * 0.5,
            tilt_y,
            tilt_x,
            shear_x,
        };
        p.validate_for_size(frame_size)?;
        Ok(p)
    }

    pub fn is_identity(&self) -> bool {
        self.tilt_y.abs() < 1e-12 && self.tilt_x.abs() < 1e-12 && self.shear_x.abs() < 1e-12
    }

    pub fn validate_for_size(&self, frame_size: Size) -> Result<()> {
        if frame_size.is_empty() {
            return Err(Error::Invalid("frame size must not be empty".into()));
        }
        if !self.center_x.is_finite()
            || !self.center_y.is_finite()
            || !self.tilt_y.is_finite()
            || !self.tilt_x.is_finite()
            || !self.shear_x.is_finite()
        {
            return Err(Error::Invalid(
                "perspective parameters must be finite".into(),
            ));
        }
        let w = frame_size.width as f64;
        let h = frame_size.height as f64;
        for (x, y) in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)] {
            let u = x - self.center_x;
            let v = y - self.center_y;
            let denom = 1.0 + self.tilt_x * u + self.tilt_y * v;
            if denom < Self::MIN_CORNER_DENOM {
                return Err(Error::Invalid(format!(
                    "perspective horizon too close at ({x}, {y}): denom={denom:.4}"
                )));
            }
        }
        Ok(())
    }

    /// Returns a copy of this perspective shifted to a sub-crop whose top-left sits at `(x0, y0)`
    /// inside the original calibrated frame.
    pub fn for_subcrop(&self, x0: u32, y0: u32) -> Self {
        Self {
            center_x: self.center_x - x0 as f64,
            center_y: self.center_y - y0 as f64,
            ..*self
        }
    }

    /// Approximate vertical offset of the horizon line from `center_y`, in pixels.
    pub fn horizon_offset_px(&self) -> Option<f64> {
        (self.tilt_y.abs() > 1e-12).then(|| -1.0 / self.tilt_y)
    }

    /// Maps a screen-space crop point `(x, y)` to ground-plane coordinates.
    pub fn to_ground(&self, p: PointF) -> PointF {
        if self.is_identity() {
            return p;
        }
        let u = p.x - self.center_x;
        let v = p.y - self.center_y;
        let denom = 1.0 + self.tilt_x * u + self.tilt_y * v;
        if denom.abs() < 1e-9 {
            return p;
        }
        let gx = (u + self.shear_x * v) / denom;
        let gy = v / denom;
        PointF::new(self.center_x + gx, self.center_y + gy)
    }

    /// Maps a ground-plane point `(gx, gy)` back to screen-space crop coordinates.
    pub fn to_screen(&self, q: PointF) -> PointF {
        if self.is_identity() {
            return q;
        }
        let gx = q.x - self.center_x;
        let gy = q.y - self.center_y;
        let denom = 1.0 - self.tilt_x * gx + (self.tilt_x * self.shear_x - self.tilt_y) * gy;
        if denom.abs() < 1e-9 {
            return q;
        }
        let u = (gx - self.shear_x * gy) / denom;
        let v = gy / denom;
        PointF::new(self.center_x + u, self.center_y + v)
    }

    fn rectified_bounds(&self, frame_size: Size) -> Result<(PointF, Size)> {
        self.validate_for_size(frame_size)?;
        if self.is_identity() {
            return Ok((PointF::new(0.0, 0.0), frame_size));
        }
        let w = frame_size.width as f64;
        let h = frame_size.height as f64;
        let corners = [
            self.to_ground(PointF::new(0.0, 0.0)),
            self.to_ground(PointF::new(w, 0.0)),
            self.to_ground(PointF::new(0.0, h)),
            self.to_ground(PointF::new(w, h)),
        ];
        let min_x = corners
            .iter()
            .map(|c| c.x)
            .fold(f64::INFINITY, f64::min)
            .floor();
        let min_y = corners
            .iter()
            .map(|c| c.y)
            .fold(f64::INFINITY, f64::min)
            .floor();
        let max_x = corners
            .iter()
            .map(|c| c.x)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil();
        let max_y = corners
            .iter()
            .map(|c| c.y)
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil();
        let out_w = (max_x - min_x).max(1.0) as u32;
        let out_h = (max_y - min_y).max(1.0) as u32;
        Ok((PointF::new(min_x, min_y), Size::new(out_w, out_h)))
    }

    /// Top-left ground coordinate `(min_x, min_y)` of the rectified output canvas for `frame_size`.
    pub fn rectified_origin(&self, frame_size: Size) -> PointF {
        self.rectified_bounds(frame_size)
            .map_or(PointF::new(0.0, 0.0), |(origin, _)| origin)
    }

    /// Output dimensions of [`Self::rectify`] for a frame of `frame_size`.
    pub fn rectified_size(&self, frame_size: Size) -> Result<Size> {
        self.rectified_bounds(frame_size).map(|(_, size)| size)
    }

    /// Rectifies `frame` to a top-down ground-plane view using bilinear sampling.
    pub fn rectify(&self, frame: &Frame) -> Result<Frame> {
        let size = frame.size();
        let (origin, out_size) = self.rectified_bounds(size)?;
        let out_w = out_size.width as usize;
        let out_h = out_size.height as usize;
        let out_stride = out_w * Frame::BYTES_PER_PIXEL;
        let mut out = vec![0u8; out_stride * out_h];

        if self.is_identity() {
            for y in 0..size.height {
                let dst = y as usize * out_stride;
                out[dst..dst + out_stride].copy_from_slice(frame.row(y).expect("y < height"));
            }
            return Frame::new(out_size, out_stride, out);
        }

        let in_w = size.width;
        let in_h = size.height;
        let max_fx = (in_w - 1) as f64;
        let max_fy = (in_h - 1) as f64;
        let in_wf = in_w as f64;
        let in_hf = in_h as f64;

        for oy in 0..out_h {
            let gy = origin.y + oy as f64 + 0.5;
            let row_out = &mut out[oy * out_stride..(oy + 1) * out_stride];
            for ox in 0..out_w {
                let gx = origin.x + ox as f64 + 0.5;
                let s = self.to_screen(PointF::new(gx, gy));
                if s.x < 0.0 || s.y < 0.0 || s.x > in_wf || s.y > in_hf {
                    continue;
                }
                let fx = (s.x - 0.5).clamp(0.0, max_fx);
                let fy = (s.y - 0.5).clamp(0.0, max_fy);
                let x0 = fx.floor() as u32;
                let y0 = fy.floor() as u32;
                let x1 = (x0 + 1).min(in_w - 1);
                let y1 = (y0 + 1).min(in_h - 1);
                let wx = fx - x0 as f64;
                let wy = fy - y0 as f64;
                let w00 = (1.0 - wx) * (1.0 - wy);
                let w10 = wx * (1.0 - wy);
                let w01 = (1.0 - wx) * wy;
                let w11 = wx * wy;

                let r0 = frame.row(y0).expect("y0 < in_h");
                let r1 = frame.row(y1).expect("y1 < in_h");
                let i00 = x0 as usize * 4;
                let i10 = x1 as usize * 4;
                let dst = ox * 4;
                for ch in 0..3 {
                    let v = r0[i00 + ch] as f64 * w00
                        + r0[i10 + ch] as f64 * w10
                        + r1[i00 + ch] as f64 * w01
                        + r1[i10 + ch] as f64 * w11;
                    row_out[dst + ch] = v.round().clamp(0.0, 255.0) as u8;
                }
                row_out[dst + 3] = 255;
            }
        }

        Frame::new(out_size, out_stride, out)
    }
}

/// Summary of fitting a [`Perspective`] model from a sequence of overlapping frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerspectiveFit {
    pub perspective: Perspective,
    pub pairs_used: usize,
    pub blocks_used: usize,
    pub rms_before_px: f64,
    pub max_before_px: f64,
    pub rms_after_px: f64,
    pub max_after_px: f64,
}

/// Fits a [`Perspective`] model from a sequence of recorded frames of the same crop size.
///
/// Selects non-duplicate keyframes, measures block displacements across overlapping pairs,
/// and solves for the perspective parameters so every pair becomes a pure translation after
/// rectification.
pub fn fit_perspective_from_frames(frames: &[Frame]) -> Result<PerspectiveFit> {
    if frames.len() < 2 {
        return Err(Error::Invalid(
            "need at least 2 frames to fit perspective".into(),
        ));
    }
    let size = frames[0].size();
    if size.width < 64 || size.height < 64 {
        return Err(Error::Invalid(
            "frames must be at least 64x64 to fit perspective".into(),
        ));
    }
    for f in frames {
        if f.size() != size {
            return Err(Error::Invalid(
                "all frames for perspective fitting must have the same size".into(),
            ));
        }
    }

    let keyframes = select_fit_keyframes(frames)?;
    if keyframes.len() < 2 {
        return Err(Error::Invalid(
            "recording contains no panning motion for perspective fit".into(),
        ));
    }

    let observations = collect_block_observations(frames, &keyframes, size)?;
    if observations.blocks.len() < 8 || observations.pair_count == 0 {
        return Err(Error::Invalid(
            "too few textured block correspondences to fit perspective".into(),
        ));
    }

    solve_perspective_lm(&observations, size)
}

const FIT_STILL_THRESHOLD: f32 = 1.5;
const FIT_HIGH_PASS_RADIUS: usize = 12;
const FIT_MIN_HP_VAR: f64 = 12.0;
const FIT_MIN_GRAY_VAR: f64 = 4.0;
const FIT_MIN_BLOCK_SCORE: f64 = 0.58;
const MAX_FIT_PAIRS: usize = 16;

struct PairBlockObs {
    pair_idx: usize,
    pa: PointF,
    pb: PointF,
    weight: f64,
}

struct Observations {
    pair_count: usize,
    blocks: Vec<PairBlockObs>,
}

struct PreparedFrame {
    gray: GrayImage,
    hp: GrayImage,
}

fn select_fit_keyframes(frames: &[Frame]) -> Result<Vec<usize>> {
    let mut keyframes = vec![0usize];
    for i in 1..frames.len() {
        let last = *keyframes.last().expect("non-empty");
        if frame_difference(&frames[last], &frames[i])? > FIT_STILL_THRESHOLD {
            keyframes.push(i);
        }
    }
    Ok(keyframes)
}

fn prepare_masked_pair(a: &Frame, b: &Frame) -> Result<(PreparedFrame, PreparedFrame)> {
    let size = a.size();
    let ga = a.to_grayscale();
    let gb = b.to_grayscale();
    let mut ha = local_high_pass_pixels(&ga, FIT_HIGH_PASS_RADIUS);
    let mut hb = local_high_pass_pixels(&gb, FIT_HIGH_PASS_RADIUS);
    let mut pa = ga.pixels().to_vec();
    let mut pb = gb.pixels().to_vec();
    suppress_stationary_overlays(&mut ha, &mut hb, &mut pa, &mut pb, size);
    Ok((
        PreparedFrame {
            gray: GrayImage::new(size, pa)?,
            hp: GrayImage::new(size, ha)?,
        },
        PreparedFrame {
            gray: GrayImage::new(size, pb)?,
            hp: GrayImage::new(size, hb)?,
        },
    ))
}

fn collect_block_observations(
    frames: &[Frame],
    keyframes: &[usize],
    size: Size,
) -> Result<Observations> {
    let search_step = Size::new(
        (size.width as f32 * 0.90).round() as u32,
        (size.height as f32 * 0.90).round() as u32,
    );
    let mut cum: Vec<Option<Offset>> = Vec::with_capacity(keyframes.len());
    cum.push(Some(Offset::ZERO));
    let mut chain_ok = true;
    let mut step_offsets: Vec<(usize, usize, Offset)> = Vec::new();

    for k in 0..(keyframes.len() - 1) {
        let a = keyframes[k];
        let b = keyframes[k + 1];
        let m = measure_offset(&frames[a], &frames[b], Offset::ZERO, search_step)?;
        // Unrectified tilted frames can score < 0.50 in plain-translation ZNCC even when
        // the overlap center offset is accurate within a few pixels; accept >= 0.22 here
        // and let `measure_pair_blocks` validate local patch ZNCC >= 0.58.
        if m.score >= 0.22 {
            step_offsets.push((a, b, m.offset));
            if chain_ok && let Some(prev) = cum[k] {
                cum.push(Some(prev + m.offset));
            } else {
                cum.push(None);
            }
        } else {
            chain_ok = false;
            cum.push(None);
        }
    }

    let min_shift_x = (size.width as f64 * 0.10).round() as i32;
    let min_shift_y = (size.height as f64 * 0.10).round() as i32;
    let max_shift_x = (size.width as f64 * 0.55).round() as i32;
    let max_shift_y = (size.height as f64 * 0.55).round() as i32;

    let mut candidates: Vec<(usize, usize, Offset)> = Vec::new();
    for i in 0..keyframes.len() {
        let Some(ci) = cum[i] else { continue };
        for (j, cj_opt) in cum.iter().enumerate().skip(i + 1) {
            let Some(cj) = cj_opt else { continue };
            let off = *cj - ci;
            let abs_x = off.dx.abs();
            let abs_y = off.dy.abs();
            if abs_x <= max_shift_x
                && abs_y <= max_shift_y
                && (abs_x >= min_shift_x || abs_y >= min_shift_y)
            {
                candidates.push((keyframes[i], keyframes[j], off));
                if j > i + 1 {
                    break;
                }
            }
        }
    }
    if candidates.is_empty() {
        candidates = step_offsets;
    }

    let stride = (candidates.len() / MAX_FIT_PAIRS).max(1);
    let selected: Vec<(usize, usize, Offset)> = candidates
        .into_iter()
        .step_by(stride)
        .take(MAX_FIT_PAIRS)
        .collect();

    let mut blocks = Vec::new();
    let mut pair_count = 0usize;
    for (a_idx, b_idx, exp) in selected {
        let m = measure_offset(
            &frames[a_idx],
            &frames[b_idx],
            exp,
            Size::new(size.width / 5, size.height / 5),
        )?;
        if m.score < 0.20 {
            continue;
        }
        let pair_blocks =
            measure_pair_blocks(&frames[a_idx], &frames[b_idx], m.offset, pair_count)?;
        if pair_blocks.len() >= 4 {
            pair_count += 1;
            blocks.extend(pair_blocks);
        }
    }

    Ok(Observations { pair_count, blocks })
}

fn measure_pair_blocks(
    a: &Frame,
    b: &Frame,
    offset: Offset,
    pair_idx: usize,
) -> Result<Vec<PairBlockObs>> {
    let size = a.size();
    let w = size.width as i32;
    let h = size.height as i32;
    let nx0 = (-offset.dx).max(0);
    let ny0 = (-offset.dy).max(0);
    let nx1 = (w - offset.dx).min(w);
    let ny1 = (h - offset.dy).min(h);
    let ov_w = nx1 - nx0;
    let ov_h = ny1 - ny0;
    if ov_w < 120 || ov_h < 120 {
        return Ok(Vec::new());
    }
    let px0 = nx0 + offset.dx;
    let py0 = ny0 + offset.dy;

    let (prep_a, prep_b) = prepare_masked_pair(a, b)?;
    let grid = 5usize;
    let pad_x = ((ov_w as usize).saturating_sub(grid * 28) / 2).min(24);
    let pad_y = ((ov_h as usize).saturating_sub(grid * 28) / 2).min(24);
    let inner_w = ov_w as usize - pad_x * 2;
    let inner_h = ov_h as usize - pad_y * 2;
    let cell_w = inner_w / grid;
    let cell_h = inner_h / grid;
    let bw = cell_w.clamp(24, 36);
    let bh = cell_h.clamp(24, 36);
    let search_r = ((ov_w.min(ov_h)) / 9).clamp(16, 36);

    let mut out = Vec::with_capacity(grid * grid);
    for gy in 0..grid {
        let cy = pad_y + gy * cell_h + (cell_h - bh) / 2;
        for gx in 0..grid {
            let cx = pad_x + gx * cell_w + (cell_w - bw) / 2;
            let apx = (px0 as usize) + cx;
            let apy = (py0 as usize) + cy;
            let bnx = (nx0 as usize) + cx;
            let bny = (ny0 as usize) + cy;

            let (_, hp_var_a) = patch_stats(&prep_a.hp, apx, apy, bw, bh);
            let (_, gray_var_a) = patch_stats(&prep_a.gray, apx, apy, bw, bh);
            if hp_var_a < FIT_MIN_HP_VAR || gray_var_a < FIT_MIN_GRAY_VAR {
                continue;
            }

            let mut hit = search_block_subpixel(
                &prep_a.gray,
                &prep_b.gray,
                apx as i32,
                apy as i32,
                bnx as i32,
                bny as i32,
                bw,
                bh,
                search_r,
            );
            if hit.0 < 0.55 {
                let hp_hit = search_block_subpixel(
                    &prep_a.hp, &prep_b.hp, apx as i32, apy as i32, bnx as i32, bny as i32, bw, bh,
                    search_r,
                );
                if hp_hit.0 > hit.0 {
                    hit = hp_hit;
                }
            }
            let (score, jx, jy) = hit;
            if score < FIT_MIN_BLOCK_SCORE {
                continue;
            }
            let mbx = bnx as i32 - jx.round() as i32;
            let mby = bny as i32 - jy.round() as i32;
            if mbx < 0 || mby < 0 || mbx + bw as i32 > w || mby + bh as i32 > h {
                continue;
            }
            let (_, hp_var_b) = patch_stats(&prep_b.hp, mbx as usize, mby as usize, bw, bh);
            let (_, gray_var_b) = patch_stats(&prep_b.gray, mbx as usize, mby as usize, bw, bh);
            if hp_var_b < FIT_MIN_HP_VAR * 0.6 || gray_var_b < FIT_MIN_GRAY_VAR {
                continue;
            }

            let (cx_blk, cy_blk) = edge_centroid_in_block(
                &prep_a.hp,
                apx,
                apy,
                &prep_b.hp,
                mbx as usize,
                mby as usize,
                bw,
                bh,
            );
            let pa = PointF::new(apx as f64 + cx_blk, apy as f64 + cy_blk);
            let pb = PointF::new(bnx as f64 - jx + cx_blk, bny as f64 - jy + cy_blk);
            out.push(PairBlockObs {
                pair_idx,
                pa,
                pb,
                weight: score * score,
            });
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn search_block_subpixel(
    img_a: &GrayImage,
    img_b: &GrayImage,
    apx: i32,
    apy: i32,
    bnx: i32,
    bny: i32,
    bw: usize,
    bh: usize,
    search_r: i32,
) -> (f64, f64, f64) {
    let w = img_a.size().width as i32;
    let h = img_a.size().height as i32;

    let eval = |jx: i32, jy: i32| -> Option<f64> {
        let bx = bnx - jx;
        let by = bny - jy;
        if bx < 0 || by < 0 || bx + bw as i32 > w || by + bh as i32 > h {
            return None;
        }
        Some(patch_zncc(
            img_a,
            img_b,
            apx as usize,
            apy as usize,
            bx as usize,
            by as usize,
            bw,
            bh,
        ))
    };

    let mut best = (-1.0f64, 0i32, 0i32);
    let step = 3i32;
    let mut jy = -search_r;
    while jy <= search_r {
        let mut jx = -search_r;
        while jx <= search_r {
            if let Some(s) = eval(jx, jy)
                && s > best.0
            {
                best = (s, jx, jy);
            }
            jx += step;
        }
        jy += step;
    }

    let (_, cx, cy) = best;
    for fy in (cy - step)..=(cy + step) {
        for fx in (cx - step)..=(cx + step) {
            if let Some(s) = eval(fx, fy)
                && s > best.0
            {
                best = (s, fx, fy);
            }
        }
    }

    let (s0, bx, by) = best;
    if s0 < 0.3 {
        return (s0, bx as f64, by as f64);
    }
    let sx_l = eval(bx - 1, by).unwrap_or(s0);
    let sx_r = eval(bx + 1, by).unwrap_or(s0);
    let sy_u = eval(bx, by - 1).unwrap_or(s0);
    let sy_d = eval(bx, by + 1).unwrap_or(s0);
    let dx_sub = parabolic_peak(sx_l, s0, sx_r);
    let dy_sub = parabolic_peak(sy_u, s0, sy_d);
    (s0, bx as f64 + dx_sub, by as f64 + dy_sub)
}

#[inline]
fn parabolic_peak(left: f64, center: f64, right: f64) -> f64 {
    let denom = left - 2.0 * center + right;
    if denom >= -1e-9 {
        return 0.0;
    }
    (0.5 * (left - right) / denom).clamp(-0.5, 0.5)
}

#[allow(clippy::too_many_arguments)]
fn edge_centroid_in_block(
    p_hp: &GrayImage,
    mpx: usize,
    mpy: usize,
    n_hp: &GrayImage,
    mnx: usize,
    mny: usize,
    bw: usize,
    bh: usize,
) -> (f64, f64) {
    let pw = p_hp.size().width as usize;
    let nw = n_hp.size().width as usize;
    let pp = p_hp.pixels();
    let np = n_hp.pixels();
    let (mut sx, mut sy, mut sw) = (0.0f64, 0.0f64, 0.0f64);
    for y in 0..bh {
        let pr = &pp[(mpy + y) * pw + mpx..(mpy + y) * pw + mpx + bw];
        let nr = &np[(mny + y) * nw + mnx..(mny + y) * nw + mnx + bw];
        let yf = y as f64 + 0.5;
        for (x, (&a, &b)) in pr.iter().zip(nr.iter()).enumerate() {
            let ea = a.abs_diff(128) as f64;
            let eb = b.abs_diff(128) as f64;
            let w = ea * eb;
            if w > 64.0 {
                sx += w * (x as f64 + 0.5);
                sy += w * yf;
                sw += w;
            }
        }
    }
    if sw > 0.0 {
        (sx / sw, sy / sw)
    } else {
        (bw as f64 * 0.5, bh as f64 * 0.5)
    }
}

fn eval_residuals(
    obs: &Observations,
    weights: &[f64],
    persp: &Perspective,
) -> (f64, f64, f64, Vec<[f64; 2]>) {
    let mut sum_dx = vec![0.0f64; obs.pair_count];
    let mut sum_dy = vec![0.0f64; obs.pair_count];
    let mut sum_w = vec![0.0f64; obs.pair_count];
    let mut diffs = Vec::with_capacity(obs.blocks.len());

    for (b, &w) in obs.blocks.iter().zip(weights.iter()) {
        let ga = persp.to_ground(b.pa);
        let gb = persp.to_ground(b.pb);
        let dx = ga.x - gb.x;
        let dy = ga.y - gb.y;
        diffs.push([dx, dy]);
        sum_dx[b.pair_idx] += w * dx;
        sum_dy[b.pair_idx] += w * dy;
        sum_w[b.pair_idx] += w;
    }

    let mut mean_d = vec![[0.0f64; 2]; obs.pair_count];
    for p in 0..obs.pair_count {
        if sum_w[p] > 0.0 {
            mean_d[p] = [sum_dx[p] / sum_w[p], sum_dy[p] / sum_w[p]];
        }
    }

    let mut res = Vec::with_capacity(obs.blocks.len());
    let mut weighted_sse = 0.0f64;
    let mut unweighted_sq_sum = 0.0f64;
    let mut max_err = 0.0f64;
    let mut active_cnt = 0usize;

    for (i, b) in obs.blocks.iter().enumerate() {
        let rx = diffs[i][0] - mean_d[b.pair_idx][0];
        let ry = diffs[i][1] - mean_d[b.pair_idx][1];
        res.push([rx, ry]);
        let w = weights[i];
        let err2 = rx * rx + ry * ry;
        weighted_sse += w * err2;
        if w > 0.0 {
            unweighted_sq_sum += err2;
            max_err = max_err.max(err2.sqrt());
            active_cnt += 1;
        }
    }

    let rms = if active_cnt > 0 {
        (unweighted_sq_sum / active_cnt as f64).sqrt()
    } else {
        0.0
    };
    (weighted_sse, rms, max_err, res)
}

fn median_of(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.total_cmp(b));
    vals[vals.len() / 2]
}

fn initialize_params_robust(obs: &Observations, size: Size, half_h: f64) -> [f64; 2] {
    let mut best_loss = f64::INFINITY;
    let mut best_alpha_y = 0.0f64;
    let mut dxs = Vec::new();
    let mut dys = Vec::new();

    // Coarse 1D scan over normalized tilt_y (`alpha_y = tilt_y * half_h`) using per-pair
    // component-wise medians so gross outlier blocks cannot pull the initial estimate.
    for step in -12i32..=12i32 {
        let alpha_y = step as f64 * 0.025; // covers tilt_y up to +/- 0.3 / half_h
        let Ok(p) = Perspective::from_params(size, alpha_y / half_h, 0.0, 0.0) else {
            continue;
        };
        let mut loss = 0.0f64;
        for pair_idx in 0..obs.pair_count {
            dxs.clear();
            dys.clear();
            for b in obs.blocks.iter().filter(|b| b.pair_idx == pair_idx) {
                let ga = p.to_ground(b.pa);
                let gb = p.to_ground(b.pb);
                dxs.push(ga.x - gb.x);
                dys.push(ga.y - gb.y);
            }
            if dxs.is_empty() {
                continue;
            }
            let mx = median_of(&mut dxs.clone());
            let my = median_of(&mut dys.clone());
            for (&dx, &dy) in dxs.iter().zip(dys.iter()) {
                let err = ((dx - mx).powi(2) + (dy - my).powi(2)).sqrt();
                // Truncated L1 (winsorized at 4 px) resists outlier blocks cleanly.
                loss += err.min(4.0);
            }
        }
        if loss < best_loss {
            best_loss = loss;
            best_alpha_y = alpha_y;
        }
    }
    [best_alpha_y, 0.0]
}

fn solve_perspective_lm(obs: &Observations, size: Size) -> Result<PerspectiveFit> {
    let base_weights: Vec<f64> = obs.blocks.iter().map(|b| b.weight).collect();
    let mut weights = base_weights.clone();

    let id_persp = Perspective::from_params(size, 0.0, 0.0, 0.0)?;

    let half_w = (size.width as f64 * 0.5).max(1.0);
    let half_h = (size.height as f64 * 0.5).max(1.0);
    let mut params = initialize_params_robust(obs, size, half_h); // [tilt_y * half_h, tilt_x * half_w]
    let to_persp = |p: [f64; 2]| -> Result<Perspective> {
        Perspective::from_params(size, p[0] / half_h, p[1] / half_w, 0.0)
    };

    // Seed IRLS weights from per-pair median residuals at the robust initialization so a single
    // bogus block cannot corrupt a pair's mean shift on iteration 0.
    {
        let p_init = to_persp(params)?;
        let mut dxs = Vec::new();
        let mut dys = Vec::new();
        let mut pair_med = vec![[0.0f64; 2]; obs.pair_count];
        for (pair_idx, med) in pair_med.iter_mut().enumerate() {
            dxs.clear();
            dys.clear();
            for b in obs.blocks.iter().filter(|b| b.pair_idx == pair_idx) {
                let ga = p_init.to_ground(b.pa);
                let gb = p_init.to_ground(b.pb);
                dxs.push(ga.x - gb.x);
                dys.push(ga.y - gb.y);
            }
            if !dxs.is_empty() {
                *med = [median_of(&mut dxs), median_of(&mut dys)];
            }
        }
        for (idx, (b, &bw)) in obs.blocks.iter().zip(base_weights.iter()).enumerate() {
            let ga = p_init.to_ground(b.pa);
            let gb = p_init.to_ground(b.pb);
            let rx = (ga.x - gb.x) - pair_med[b.pair_idx][0];
            let ry = (ga.y - gb.y) - pair_med[b.pair_idx][1];
            let err = (rx * rx + ry * ry).sqrt();
            weights[idx] = if err > 6.0 {
                0.0
            } else {
                bw / (1.0 + (err / 2.0).powi(2))
            };
        }
    }

    for _irls in 0..4 {
        let mut lambda = 1e-3f64;
        for _iter in 0..15 {
            let cur_p = to_persp(params)?;
            let (cur_sse, _, _, cur_res) = eval_residuals(obs, &weights, &cur_p);

            let eps = 1e-5f64;
            let mut jac_cols = Vec::with_capacity(2);
            for dim in 0..2 {
                let mut p_plus = params;
                p_plus[dim] += eps;
                let res_plus = to_persp(p_plus)
                    .map(|pp| eval_residuals(obs, &weights, &pp).3)
                    .unwrap_or_else(|_| cur_res.clone());
                let col: Vec<[f64; 2]> = res_plus
                    .iter()
                    .zip(cur_res.iter())
                    .map(|(rp, rc)| [(rp[0] - rc[0]) / eps, (rp[1] - rc[1]) / eps])
                    .collect();
                jac_cols.push(col);
            }

            let mut h = [[0.0f64; 2]; 2];
            let mut g = [0.0f64; 2];
            let mut w_sum = 0.0f64;
            for (i, &w) in weights.iter().enumerate() {
                if w <= 0.0 {
                    continue;
                }
                w_sum += w;
                let r = cur_res[i];
                for a in 0..2 {
                    let ja = jac_cols[a][i];
                    g[a] -= w * (ja[0] * r[0] + ja[1] * r[1]);
                    for b in 0..2 {
                        let jb = jac_cols[b][i];
                        h[a][b] += w * (ja[0] * jb[0] + ja[1] * jb[1]);
                    }
                }
            }
            let reg_scale = w_sum.max(1.0);
            h[1][1] += 1e-3 * reg_scale;
            for (dim, row) in h.iter_mut().enumerate() {
                row[dim] += lambda * (row[dim].abs() + 1e-4 * reg_scale);
            }

            let det = h[0][0] * h[1][1] - h[0][1] * h[1][0];
            if det.abs() < 1e-12 {
                break;
            }
            let delta = [
                (g[0] * h[1][1] - g[1] * h[0][1]) / det,
                (h[0][0] * g[1] - h[1][0] * g[0]) / det,
            ];
            let candidate = [params[0] + delta[0], params[1] + delta[1]];
            let cand_ok = to_persp(candidate).ok().and_then(|cp| {
                let (sse, _, _, _) = eval_residuals(obs, &weights, &cp);
                (sse < cur_sse).then_some(sse)
            });

            if cand_ok.is_some() {
                params = candidate;
                lambda = (lambda * 0.4).max(1e-6);
                let step_norm = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
                if step_norm < 1e-7 {
                    break;
                }
            } else {
                lambda *= 5.0;
                if lambda > 1e6 {
                    break;
                }
            }
        }

        let p_now = to_persp(params)?;
        let (_, _, _, res_now) = eval_residuals(obs, &weights, &p_now);
        let errs: Vec<f64> = res_now
            .iter()
            .map(|r| (r[0] * r[0] + r[1] * r[1]).sqrt())
            .collect();
        let mut sorted = errs.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let mad = sorted[sorted.len() / 2].max(0.35);
        let cut = (mad * 3.0).clamp(1.6, 2.0);
        let inliers = errs.iter().filter(|&&e| e <= cut).count();
        for (idx, (&err, &bw)) in errs.iter().zip(base_weights.iter()).enumerate() {
            weights[idx] = if err > cut && inliers >= 8 {
                0.0
            } else {
                bw / (1.0 + (err / 1.5).powi(2))
            };
        }
    }

    let fitted = to_persp(params)?;
    let inlier_mask: Vec<f64> = weights
        .iter()
        .zip(base_weights.iter())
        .map(|(&w, &bw)| if w > 0.0 { bw } else { 0.0 })
        .collect();
    let (_, rms_before_px, max_before_px, _) = eval_residuals(obs, &inlier_mask, &id_persp);
    let (_, rms_after_px, max_after_px, _) = eval_residuals(obs, &inlier_mask, &fitted);
    let active_blocks = inlier_mask.iter().filter(|&&w| w > 0.0).count();

    Ok(PerspectiveFit {
        perspective: fitted,
        pairs_used: obs.pair_count,
        blocks_used: active_blocks,
        rms_before_px,
        max_before_px,
        rms_after_px,
        max_after_px,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_to_screen_to_ground_within_0_01_px() {
        let size = Size::new(611, 862);
        let p = Perspective::from_params(size, 2.2e-4, -1.5e-5, 0.012).expect("valid");
        let mut moved = false;
        for gy in (0..=size.height).step_by(86) {
            for gx in (0..=size.width).step_by(61) {
                let s = PointF::new(gx as f64 + 0.5, gy as f64 + 0.5);
                let g = p.to_ground(s);
                if (g.x - s.x).abs() > 1.0 || (g.y - s.y).abs() > 1.0 {
                    moved = true;
                }
                let back = p.to_screen(g);
                let err = ((back.x - s.x).powi(2) + (back.y - s.y).powi(2)).sqrt();
                assert!(
                    err <= 0.01,
                    "round-trip error {err:.6} at {s:?} -> {g:?} -> {back:?}"
                );
            }
        }
        assert!(
            moved,
            "non-identity perspective must transform non-center points"
        );
    }

    #[test]
    fn identity_rectify_equals_input() {
        let size = Size::new(40, 30);
        let row_bytes = size.width as usize * 4;
        let stride = row_bytes + 16;
        let mut px = vec![0xAAu8; stride * size.height as usize];
        for y in 0..size.height as usize {
            for x in 0..size.width as usize {
                let off = y * stride + x * 4;
                px[off] = (x * 7 + y * 3) as u8;
                px[off + 1] = (x * 11 + y * 5) as u8;
                px[off + 2] = (x * 13 + y * 17) as u8;
                px[off + 3] = 255;
            }
        }
        let frame = Frame::new(size, stride, px).expect("frame");
        let rect = Perspective::identity().rectify(&frame).expect("rectify");
        assert_eq!(rect.size(), size);
        for y in 0..size.height {
            assert_eq!(rect.row(y), frame.row(y));
        }
    }

    #[test]
    fn synthetic_world_10_pans_rectify_matches_world_within_1_mae() {
        let world_w = 1200u32;
        let world_h = 1200u32;
        let mut world = vec![0u8; (world_w * world_h * 4) as usize];
        for y in 0..world_h {
            for x in 0..world_w {
                let off = ((y * world_w + x) * 4) as usize;
                // Smooth multi-frequency terrain so bilinear resampling has minimal aliasing.
                let xf = x as f64 * 0.04;
                let yf = y as f64 * 0.04;
                let b = (128.0 + 70.0 * xf.sin() * yf.cos()) as u8;
                let g = (128.0 + 70.0 * (xf * 0.7 + 1.0).cos() * (yf * 1.1).sin()) as u8;
                let r = (128.0 + 70.0 * ((xf + yf) * 0.5).sin()) as u8;
                world[off] = b;
                world[off + 1] = g;
                world[off + 2] = r;
                world[off + 3] = 255;
            }
        }

        let sample_world = |wx: f64, wy: f64| -> [u8; 4] {
            let x0 = wx.floor().clamp(0.0, (world_w - 2) as f64) as u32;
            let y0 = wy.floor().clamp(0.0, (world_h - 2) as f64) as u32;
            let fx = (wx - x0 as f64).clamp(0.0, 1.0);
            let fy = (wy - y0 as f64).clamp(0.0, 1.0);
            let mut out = [255u8; 4];
            for ch in 0..3 {
                let c00 = world[((y0 * world_w + x0) * 4) as usize + ch] as f64;
                let c10 = world[((y0 * world_w + x0 + 1) * 4) as usize + ch] as f64;
                let c01 = world[(((y0 + 1) * world_w + x0) * 4) as usize + ch] as f64;
                let c11 = world[(((y0 + 1) * world_w + x0 + 1) * 4) as usize + ch] as f64;
                let top = c00 * (1.0 - fx) + c10 * fx;
                let bot = c01 * (1.0 - fx) + c11 * fx;
                out[ch] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
            out
        };

        let view = Size::new(300, 400);
        let persp = Perspective::from_params(view, 2.5e-4, -2.0e-5, 0.015).expect("persp");
        let pans = [
            (400.0, 400.0),
            (480.0, 410.0),
            (550.0, 430.0),
            (620.0, 450.0),
            (690.0, 470.0),
            (420.0, 520.0),
            (500.0, 560.0),
            (580.0, 600.0),
            (660.0, 650.0),
            (720.0, 700.0),
        ];

        for (pan_idx, &(pan_x, pan_y)) in pans.iter().enumerate() {
            let stride = view.width as usize * 4;
            let mut cam_px = vec![0u8; stride * view.height as usize];
            for sy in 0..view.height {
                for sx in 0..view.width {
                    let g = persp.to_ground(PointF::new(sx as f64 + 0.5, sy as f64 + 0.5));
                    let wx = pan_x + (g.x - persp.center_x);
                    let wy = pan_y + (g.y - persp.center_y);
                    let px = sample_world(wx - 0.5, wy - 0.5);
                    let off = (sy as usize * stride) + sx as usize * 4;
                    cam_px[off..off + 4].copy_from_slice(&px);
                }
            }
            let cam_frame = Frame::new(view, stride, cam_px).expect("cam frame");
            let rect = persp.rectify(&cam_frame).expect("rectify");
            assert!(
                rect.size().width > view.width,
                "tilted rectify must expand top width beyond {}",
                view.width
            );

            let origin = persp.rectified_origin(view);
            let mut abs_err_sum = 0u64;
            let mut count = 0u64;
            for oy in 2..(rect.size().height - 2) {
                let row = rect.row(oy).expect("row");
                for ox in 2..(rect.size().width - 2) {
                    let off = ox as usize * 4;
                    if row[off + 3] < 255 {
                        continue;
                    }
                    let wx = pan_x + (origin.x + ox as f64 + 0.5 - persp.center_x);
                    let wy = pan_y + (origin.y + oy as f64 + 0.5 - persp.center_y);
                    let truth = sample_world(wx - 0.5, wy - 0.5);
                    for ch in 0..3 {
                        abs_err_sum += row[off + ch].abs_diff(truth[ch]) as u64;
                    }
                    count += 3;
                }
            }
            assert!(count > 100_000, "too few valid pixels in pan {pan_idx}");
            let mae = abs_err_sum as f64 / count as f64;
            assert!(mae <= 1.0, "pan {pan_idx} MAE={mae:.4} > 1.0");
        }
    }

    #[test]
    fn fits_synthetic_perspective_from_tilted_pans_within_0_5_px() {
        let world_w = 1400usize;
        let world_h = 1400usize;
        let mut world = vec![0u8; world_w * world_h * 4];
        // Deterministic non-periodic 32x32 bilinear noise + multi-scale features.
        let gx = world_w / 24 + 2;
        let gy = world_h / 24 + 2;
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next_u32 = || -> u32 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as u32
        };
        let mut grid = vec![[0i32; 3]; gx * gy];
        for cell in &mut grid {
            cell[0] = 40 + (next_u32() % 140) as i32;
            cell[1] = 50 + (next_u32() % 150) as i32;
            cell[2] = 45 + (next_u32() % 140) as i32;
        }
        for y in 0..world_h {
            let cy = y / 24;
            let fy = (y % 24) as f64 / 24.0;
            for x in 0..world_w {
                let cx = x / 24;
                let fx = (x % 24) as f64 / 24.0;
                let c00 = grid[cy * gx + cx];
                let c10 = grid[cy * gx + cx + 1];
                let c01 = grid[(cy + 1) * gx + cx];
                let c11 = grid[(cy + 1) * gx + cx + 1];
                let grain = (next_u32() % 17) as i32 - 8;
                let off = (y * world_w + x) * 4;
                for ch in 0..3 {
                    let top = c00[ch] as f64 * (1.0 - fx) + c10[ch] as f64 * fx;
                    let bot = c01[ch] as f64 * (1.0 - fx) + c11[ch] as f64 * fx;
                    let v = (top * (1.0 - fy) + bot * fy).round() as i32 + grain;
                    world[off + ch] = v.clamp(0, 255) as u8;
                }
                world[off + 3] = 255;
            }
        }
        // Stamp deterministic blobs so high-pass texture is strong everywhere.
        for _ in 0..1800 {
            let rx = (next_u32() % (world_w as u32 - 20)) as usize;
            let ry = (next_u32() % (world_h as u32 - 20)) as usize;
            let rw = 6 + (next_u32() % 14) as usize;
            let rh = 6 + (next_u32() % 14) as usize;
            let col = [
                (next_u32() & 255) as u8,
                (next_u32() & 255) as u8,
                (next_u32() & 255) as u8,
                255,
            ];
            for dy in 0..rh {
                for dx in 0..rw {
                    let off = ((ry + dy) * world_w + (rx + dx)) * 4;
                    world[off..off + 4].copy_from_slice(&col);
                }
            }
        }
        let sample_world = |wx: f64, wy: f64| -> [u8; 4] {
            let x0 = wx.floor().clamp(0.0, (world_w - 2) as f64) as usize;
            let y0 = wy.floor().clamp(0.0, (world_h - 2) as f64) as usize;
            let fx = (wx - x0 as f64).clamp(0.0, 1.0);
            let fy = (wy - y0 as f64).clamp(0.0, 1.0);
            let mut out = [255u8; 4];
            for ch in 0..3 {
                let c00 = world[(y0 * world_w + x0) * 4 + ch] as f64;
                let c10 = world[(y0 * world_w + x0 + 1) * 4 + ch] as f64;
                let c01 = world[((y0 + 1) * world_w + x0) * 4 + ch] as f64;
                let c11 = world[((y0 + 1) * world_w + x0 + 1) * 4 + ch] as f64;
                let top = c00 * (1.0 - fx) + c10 * fx;
                let bot = c01 * (1.0 - fx) + c11 * fx;
                out[ch] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
            out
        };

        let view = Size::new(400, 500);
        let truth = Perspective::from_params(view, 2.8e-4, -3.0e-5, 0.0).expect("truth");
        let pans = [
            (500.0, 420.0),
            (500.0, 520.0),
            (500.0, 620.0),
            (610.0, 620.0),
            (720.0, 620.0),
            (720.0, 730.0),
        ];

        let frames: Vec<Frame> = pans
            .iter()
            .map(|&(pan_x, pan_y)| {
                let stride = view.width as usize * 4;
                let mut cam_px = vec![0u8; stride * view.height as usize];
                for sy in 0..view.height {
                    for sx in 0..view.width {
                        let g = truth.to_ground(PointF::new(sx as f64 + 0.5, sy as f64 + 0.5));
                        let wx = pan_x + (g.x - truth.center_x);
                        let wy = pan_y + (g.y - truth.center_y);
                        let px = sample_world(wx - 0.5, wy - 0.5);
                        let off = (sy as usize * stride) + sx as usize * 4;
                        cam_px[off..off + 4].copy_from_slice(&px);
                    }
                }
                Frame::new(view, stride, cam_px).expect("cam")
            })
            .collect();

        let fit = fit_perspective_from_frames(&frames).expect("fit perspective");
        assert!(
            fit.pairs_used >= 3 && fit.blocks_used >= 20,
            "too few observations: pairs={}, blocks={}",
            fit.pairs_used,
            fit.blocks_used
        );
        assert!(
            fit.rms_before_px > 2.0,
            "expected substantial pre-fit distortion, got {:.3}",
            fit.rms_before_px
        );
        assert!(
            fit.rms_after_px <= 0.5,
            "expected post-fit RMS <= 0.5 px, got {:.4}",
            fit.rms_after_px
        );
        assert!(
            (fit.perspective.tilt_y - truth.tilt_y).abs() <= 4.0e-5,
            "tilt_y mismatch: fitted={:.6e} vs truth={:.6e}",
            fit.perspective.tilt_y,
            truth.tilt_y
        );
        assert!(
            (fit.perspective.tilt_x - truth.tilt_x).abs() <= 4.0e-5,
            "tilt_x mismatch: fitted={:.6e} vs truth={:.6e}",
            fit.perspective.tilt_x,
            truth.tilt_x
        );
    }

    #[test]
    fn recovers_parameters_with_half_pixel_block_noise() {
        let size = Size::new(600, 800);
        let truth = Perspective::from_params(size, 2.1e-4, -1.2e-5, 0.0).expect("truth");
        let shifts = [
            (0.0, 220.0),
            (0.0, -240.0),
            (210.0, 0.0),
            (-230.0, 0.0),
            (150.0, 160.0),
        ];
        let mut blocks = Vec::new();
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let mut noise = || -> f64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let frac = ((seed >> 32) as u32) as f64 / u32::MAX as f64;
            frac - 0.5 // +/- 0.5 px noise
        };
        for (pair_idx, &(dx, dy)) in shifts.iter().enumerate() {
            for gy in -2..=2 {
                for gx in -2..=2 {
                    let pa = PointF::new(300.0 + gx as f64 * 90.0, 400.0 + gy as f64 * 120.0);
                    let ga = truth.to_ground(pa);
                    let gb = PointF::new(ga.x - dx, ga.y - dy);
                    let pb = truth.to_screen(gb);
                    let noisy_pb = PointF::new(pb.x + noise(), pb.y + noise());
                    blocks.push(PairBlockObs {
                        pair_idx,
                        pa,
                        pb: noisy_pb,
                        weight: 0.9,
                    });
                }
            }
        }
        let obs = Observations {
            pair_count: shifts.len(),
            blocks,
        };
        let fit = solve_perspective_lm(&obs, size).expect("solve noisy blocks");
        assert!(fit.rms_after_px <= 0.5, "rms={:.4}", fit.rms_after_px);
        assert!((fit.perspective.tilt_y - truth.tilt_y).abs() <= 1.0e-5);
        assert!((fit.perspective.tilt_x - truth.tilt_x).abs() <= 1.0e-5);
    }
}
