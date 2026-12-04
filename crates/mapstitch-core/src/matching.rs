//! Coarse-to-fine offset matching between two map frames.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::{Frame, GrayImage};
use crate::geometry::{Offset, Size};

/// Default minimum overlap fraction required along both axes at every pyramid level.
pub const DEFAULT_MIN_OVERLAP_FRACTION: f32 = 0.25;

/// Minimum pixel standard deviation in grayscale levels `[0..255]` required for a confident match.
const MIN_CONTRAST_STD: f64 = 4.0;
/// Minimum normalized score required for a confident match.
const MIN_CONFIDENT_SCORE: f32 = 0.50;
/// Quantizes a correlation score to `1e-5` steps so sorting has a strict total order while
/// treating near-identical peaks (e.g. periodic replicas) as ties broken by closeness to `expected`.
#[inline]
fn score_key(score: f64) -> i64 {
    if score.is_nan() {
        i64::MIN
    } else {
        (score * 100_000.0).round() as i64
    }
}

/// Result of measuring how far the map view moved from `prev` to `next`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OffsetMatch {
    /// Measured offset: the pixel at `(x, y)` in `next` shows the same map point
    /// as the pixel at `(x + dx, y + dy)` in `prev` (how far the view moved over the map).
    pub offset: Offset,
    /// Normalized correlation score in `[-1.0, 1.0]` at the winning offset.
    pub score: f32,
    /// False when the overlap has too little contrast (e.g. near-flat terrain) or weak match.
    pub confident: bool,
}

#[derive(Debug, Clone, Copy)]
struct Candidate {
    dx: i32,
    dy: i32,
    score: f64,
    dist2: i64,
}

/// Measures how far the view moved over the map between `prev` and `next`
/// using [`DEFAULT_MIN_OVERLAP_FRACTION`] (25%).
///
/// Meaning of [`OffsetMatch::offset`]: the pixel at `(x, y)` in `next` shows the same map point
/// as the pixel at `(x + dx, y + dy)` in `prev` — i.e., how far the view moved over the map.
/// The true offset is assumed to lie within `expected +/- search / 2` on each axis.
pub fn measure_offset(
    prev: &Frame,
    next: &Frame,
    expected: Offset,
    search: Size,
) -> Result<OffsetMatch> {
    measure_offset_with_min_overlap(prev, next, expected, search, DEFAULT_MIN_OVERLAP_FRACTION)
}

/// Like [`measure_offset`], with a configurable minimum overlap fraction in `(0.0, 1.0]`
/// enforced on both width and height at every pyramid level.
pub fn measure_offset_with_min_overlap(
    prev: &Frame,
    next: &Frame,
    expected: Offset,
    search: Size,
    min_overlap_fraction: f32,
) -> Result<OffsetMatch> {
    if prev.size() != next.size() {
        return Err(Error::Invalid(format!(
            "frame sizes differ: {:?} vs {:?}",
            prev.size(),
            next.size()
        )));
    }
    if prev.size().is_empty() {
        return Err(Error::Invalid("frames must not be empty".into()));
    }
    if search.is_empty() {
        return Err(Error::Invalid("search size must not be empty".into()));
    }
    if !min_overlap_fraction.is_finite()
        || min_overlap_fraction <= 0.0
        || min_overlap_fraction > 1.0
    {
        return Err(Error::Invalid(format!(
            "min_overlap_fraction must be in (0.0, 1.0], got {min_overlap_fraction}"
        )));
    }

    let size = prev.size();
    let half_w = (search.width / 2) as i32;
    let half_h = (search.height / 2) as i32;
    let min_dx = expected.dx.saturating_sub(half_w);
    let max_dx = expected.dx.saturating_add(half_w);
    let min_dy = expected.dy.saturating_sub(half_h);
    let max_dy = expected.dy.saturating_add(half_h);

    let p1 = prev.to_grayscale();
    let n1 = next.to_grayscale();

    // Small images: score directly at full resolution.
    if size.width < 64 || size.height < 64 {
        let min_ov = min_overlap_pixels(size, min_overlap_fraction);
        return refine_full_res(
            &p1,
            &n1,
            expected,
            (min_dx, max_dx, min_dy, max_dy),
            min_ov.width,
            min_ov.height,
        );
    }

    let p2 = p1.downscale(2)?;
    let n2 = n1.downscale(2)?;
    let p4 = p2.downscale(2)?;
    let n4 = n2.downscale(2)?;

    let seeds_for_4x: Vec<(i32, i32)> =
        if size.width >= 256 && size.height >= 256 && (search.width > 192 || search.height > 192) {
            let p8 = p4.downscale(2)?;
            let n8 = n4.downscale(2)?;
            let s8 = IntegralPair::new(&p8, &n8);
            let exp8 = Offset::new(div_round(expected.dx, 8), div_round(expected.dy, 8));
            let min_ov8 = min_overlap_pixels(p8.size(), min_overlap_fraction);

            let rx0 = floor_div(min_dx, 8) - 1;
            let rx1 = ceil_div(max_dx, 8) + 1;
            let ry0 = floor_div(min_dy, 8) - 1;
            let ry1 = ceil_div(max_dy, 8) + 1;

            let mut list8 = Vec::new();
            for dy in ry0..=ry1 {
                for dx in rx0..=rx1 {
                    if let Some(score) = s8.zncc(dx, dy, min_ov8.width, min_ov8.height) {
                        list8.push(Candidate {
                            dx,
                            dy,
                            score,
                            dist2: dist2(dx, dy, exp8),
                        });
                    }
                }
            }
            top_distinct_peaks(&mut list8, 16, 2, None)
                .into_iter()
                .map(|c| (c.dx * 2, c.dy * 2))
                .collect()
        } else {
            Vec::new()
        };

    // Stage 4x
    let s4 = IntegralPair::new(&p4, &n4);
    let exp4 = Offset::new(div_round(expected.dx, 4), div_round(expected.dy, 4));
    let min_ov4 = min_overlap_pixels(p4.size(), min_overlap_fraction);
    let b4 = SearchBounds::scaled(min_dx, max_dx, min_dy, max_dy, 4);

    let mut list4 = if seeds_for_4x.is_empty() {
        search_rect(&s4, b4, exp4, min_ov4)
    } else {
        search_around_seeds(&s4, &seeds_for_4x, 3, b4, exp4, min_ov4)
    };
    let seeds_for_2x: Vec<(i32, i32)> = top_distinct_peaks(&mut list4, 12, 2, Some(0.15))
        .into_iter()
        .map(|c| (c.dx * 2, c.dy * 2))
        .collect();

    // Stage 2x
    let s2 = IntegralPair::new(&p2, &n2);
    let exp2 = Offset::new(div_round(expected.dx, 2), div_round(expected.dy, 2));
    let min_ov2 = min_overlap_pixels(p2.size(), min_overlap_fraction);
    let b2 = SearchBounds::scaled(min_dx, max_dx, min_dy, max_dy, 2);

    let mut list2 = if seeds_for_2x.is_empty() {
        search_rect(&s2, b2, exp2, min_ov2)
    } else {
        search_around_seeds(&s2, &seeds_for_2x, 3, b2, exp2, min_ov2)
    };
    let best2 = top_distinct_peaks(&mut list2, 9, 4, Some(0.08));

    // Stage 1x: refine around the winning 2x peak(s), clamped to allowed search bounds.
    let min_ov1 = min_overlap_pixels(size, min_overlap_fraction);
    if best2.is_empty() {
        return refine_full_res(
            &p1,
            &n1,
            expected,
            (min_dx, max_dx, min_dy, max_dy),
            min_ov1.width,
            min_ov1.height,
        );
    }

    let seeds1: Vec<(i32, i32)> = best2.iter().map(|b| (b.dx * 2, b.dy * 2)).collect();
    let radius = if seeds1.len() == 1 { 3 } else { 2 };
    refine_full_res_around_seeds(
        &p1,
        &n1,
        expected,
        &seeds1,
        radius,
        (min_dx, max_dx, min_dy, max_dy),
        min_ov1,
    )
}

#[inline]
fn min_overlap_pixels(level_size: Size, fraction: f32) -> Size {
    let w = ((level_size.width as f64 * fraction as f64).ceil() as u32).clamp(1, level_size.width);
    let h =
        ((level_size.height as f64 * fraction as f64).ceil() as u32).clamp(1, level_size.height);
    Size::new(w, h)
}

#[derive(Debug, Clone, Copy)]
struct SearchBounds {
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
}

impl SearchBounds {
    fn scaled(min_dx: i32, max_dx: i32, min_dy: i32, max_dy: i32, factor: i32) -> Self {
        Self {
            min_x: floor_div(min_dx, factor) - 1,
            max_x: ceil_div(max_dx, factor) + 1,
            min_y: floor_div(min_dy, factor) - 1,
            max_y: ceil_div(max_dy, factor) + 1,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Overlap {
    px0: usize,
    py0: usize,
    nx0: usize,
    ny0: usize,
    w: usize,
    h: usize,
}

fn refine_full_res(
    p: &GrayImage,
    n: &GrayImage,
    expected: Offset,
    bounds: (i32, i32, i32, i32),
    min_ov_w: u32,
    min_ov_h: u32,
) -> Result<OffsetMatch> {
    let (fx0, fx1, fy0, fy1) = bounds;
    let mut coords = Vec::with_capacity(((fx1 - fx0 + 1).max(0) * (fy1 - fy0 + 1).max(0)) as usize);
    for dy in fy0..=fy1 {
        for dx in fx0..=fx1 {
            coords.push((dx, dy));
        }
    }
    evaluate_full_res_coords(p, n, expected, &coords, Size::new(min_ov_w, min_ov_h))
}

fn refine_full_res_around_seeds(
    p: &GrayImage,
    n: &GrayImage,
    expected: Offset,
    seeds: &[(i32, i32)],
    radius: i32,
    bounds: (i32, i32, i32, i32),
    min_ov: Size,
) -> Result<OffsetMatch> {
    let (bx0, bx1, by0, by1) = bounds;
    let mut coords = Vec::new();
    for &(sx, sy) in seeds {
        let x0 = (sx - radius).max(bx0);
        let x1 = (sx + radius).min(bx1);
        let y0 = (sy - radius).max(by0);
        let y1 = (sy + radius).min(by1);
        for dy in y0..=y1 {
            for dx in x0..=x1 {
                coords.push((dx, dy));
            }
        }
    }
    coords.sort_unstable();
    coords.dedup();
    evaluate_full_res_coords(p, n, expected, &coords, min_ov)
}

fn evaluate_full_res_coords(
    p: &GrayImage,
    n: &GrayImage,
    expected: Offset,
    coords: &[(i32, i32)],
    min_ov: Size,
) -> Result<OffsetMatch> {
    let w = p.size().width as i32;
    let h = p.size().height as i32;
    let mut best: Option<(Offset, f64, bool, i64)> = None;

    for &(dx, dy) in coords {
        let Some(ov) = overlap_rect(w, h, dx, dy, min_ov.width as i32, min_ov.height as i32) else {
            continue;
        };
        let (score, has_contrast) = if ov.w >= 64 && ov.h >= 64 {
            trimmed_block_zncc(p, n, ov)
        } else {
            global_zncc_direct(p, n, ov)
        };

        let d2 = dist2(dx, dy, expected);
        let sk = score_key(score);
        let better = match best {
            None => true,
            Some((_, b_score, _, b_d2)) => {
                let bk = score_key(b_score);
                sk > bk || (sk == bk && d2 < b_d2)
            }
        };
        if better {
            best = Some((Offset::new(dx, dy), score, has_contrast, d2));
        }
    }

    Ok(match best {
        Some((offset, score, has_contrast, _)) => {
            let score_f32 = score.clamp(-1.0, 1.0) as f32;
            OffsetMatch {
                offset,
                score: score_f32,
                confident: has_contrast && score_f32 >= MIN_CONFIDENT_SCORE,
            }
        }
        None => OffsetMatch {
            offset: expected,
            score: 0.0,
            confident: false,
        },
    })
}

/// Computes a 4x4 block-wise trimmed ZNCC over the overlap so up to ~18% outlier patches
/// (e.g. moving troops/clouds) are discarded without pulling the alignment off.
fn trimmed_block_zncc(p: &GrayImage, n: &GrayImage, ov: Overlap) -> (f64, bool) {
    const GRID: usize = 4;
    let pw = p.size().width as usize;
    let nw = n.size().width as usize;
    let p_px = p.pixels();
    let n_px = n.pixels();

    let mut tile_scores = [0.0f64; GRID * GRID];
    let mut tile_count = 0usize;
    let mut textured_tiles = 0usize;

    for ty in 0..GRID {
        let y_start = (ty * ov.h) / GRID;
        let y_end = ((ty + 1) * ov.h) / GRID;
        if y_end <= y_start {
            continue;
        }
        for tx in 0..GRID {
            let x_start = (tx * ov.w) / GRID;
            let x_end = ((tx + 1) * ov.w) / GRID;
            let tw = x_end - x_start;
            let th = y_end - y_start;
            if tw == 0 || th == 0 {
                continue;
            }
            let cnt = (tw * th) as f64;
            let mut sp = 0u64;
            let mut sn = 0u64;
            let mut spp = 0u64;
            let mut snn = 0u64;
            let mut spn = 0u64;

            for ry in y_start..y_end {
                let pr = &p_px
                    [(ov.py0 + ry) * pw + ov.px0 + x_start..(ov.py0 + ry) * pw + ov.px0 + x_end];
                let nr = &n_px
                    [(ov.ny0 + ry) * nw + ov.nx0 + x_start..(ov.ny0 + ry) * nw + ov.nx0 + x_end];
                let (mut rsp, mut rsn, mut rspp, mut rsnn, mut rspn) =
                    (0u32, 0u32, 0u32, 0u32, 0u32);
                for (&a, &b) in pr.iter().zip(nr.iter()) {
                    let au = a as u32;
                    let bu = b as u32;
                    rsp += au;
                    rsn += bu;
                    rspp += au * au;
                    rsnn += bu * bu;
                    rspn += au * bu;
                }
                sp += rsp as u64;
                sn += rsn as u64;
                spp += rspp as u64;
                snn += rsnn as u64;
                spn += rspn as u64;
            }

            let var_p = spp as f64 - (sp as f64 * sp as f64) / cnt;
            let var_n = snn as f64 - (sn as f64 * sn as f64) / cnt;
            let min_var = MIN_CONTRAST_STD * MIN_CONTRAST_STD * cnt;
            if var_p >= min_var && var_n >= min_var {
                textured_tiles += 1;
            }
            if var_p > 1e-6 * cnt && var_n > 1e-6 * cnt {
                let cov = spn as f64 - (sp as f64 * sn as f64) / cnt;
                tile_scores[tile_count] = (cov / (var_p * var_n).sqrt()).clamp(-1.0, 1.0);
                tile_count += 1;
            }
        }
    }

    if tile_count == 0 {
        return (0.0, false);
    }

    let valid = &mut tile_scores[..tile_count];
    valid.sort_by(|a, b| a.total_cmp(b));
    let drop_low = (tile_count / 5).min(tile_count.saturating_sub(1));
    let kept = &valid[drop_low..];
    let avg = kept.iter().sum::<f64>() / kept.len() as f64;
    let has_contrast = textured_tiles >= (tile_count / 4).max(1);
    (avg, has_contrast)
}

fn global_zncc_direct(p: &GrayImage, n: &GrayImage, ov: Overlap) -> (f64, bool) {
    let pw = p.size().width as usize;
    let nw = n.size().width as usize;
    let p_px = p.pixels();
    let n_px = n.pixels();
    let cnt = (ov.w * ov.h) as f64;

    let (mut sp, mut sn, mut spp, mut snn, mut spn) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for ry in 0..ov.h {
        let pr = &p_px[(ov.py0 + ry) * pw + ov.px0..(ov.py0 + ry) * pw + ov.px0 + ov.w];
        let nr = &n_px[(ov.ny0 + ry) * nw + ov.nx0..(ov.ny0 + ry) * nw + ov.nx0 + ov.w];
        let (mut rsp, mut rsn, mut rspp, mut rsnn, mut rspn) = (0u32, 0u32, 0u32, 0u32, 0u32);
        for (&a, &b) in pr.iter().zip(nr.iter()) {
            let au = a as u32;
            let bu = b as u32;
            rsp += au;
            rsn += bu;
            rspp += au * au;
            rsnn += bu * bu;
            rspn += au * bu;
        }
        sp += rsp as u64;
        sn += rsn as u64;
        spp += rspp as u64;
        snn += rsnn as u64;
        spn += rspn as u64;
    }

    let var_p = spp as f64 - (sp as f64 * sp as f64) / cnt;
    let var_n = snn as f64 - (sn as f64 * sn as f64) / cnt;
    let min_var = MIN_CONTRAST_STD * MIN_CONTRAST_STD * cnt;
    let has_contrast = var_p >= min_var && var_n >= min_var;
    if var_p <= 1e-6 * cnt || var_n <= 1e-6 * cnt {
        return (0.0, false);
    }
    let cov = spn as f64 - (sp as f64 * sn as f64) / cnt;
    let score = (cov / (var_p * var_n).sqrt()).clamp(-1.0, 1.0);
    (score, has_contrast)
}

/// Summed-area tables for two equally sized grayscale images, enabling O(1) region means and variances.
struct IntegralPair<'a> {
    p: &'a GrayImage,
    n: &'a GrayImage,
    w: usize,
    h: usize,
    sum_p: Vec<u64>,
    sum_pp: Vec<u64>,
    sum_n: Vec<u64>,
    sum_nn: Vec<u64>,
}

impl<'a> IntegralPair<'a> {
    fn new(p: &'a GrayImage, n: &'a GrayImage) -> Self {
        let w = p.size().width as usize;
        let h = p.size().height as usize;
        let (sum_p, sum_pp) = build_integral(p.pixels(), w, h);
        let (sum_n, sum_nn) = build_integral(n.pixels(), w, h);
        Self {
            p,
            n,
            w,
            h,
            sum_p,
            sum_pp,
            sum_n,
            sum_nn,
        }
    }

    fn zncc(&self, dx: i32, dy: i32, min_ov_w: u32, min_ov_h: u32) -> Option<f64> {
        let ov = overlap_rect(
            self.w as i32,
            self.h as i32,
            dx,
            dy,
            min_ov_w as i32,
            min_ov_h as i32,
        )?;
        let cnt = (ov.w * ov.h) as f64;
        let stride = self.w + 1;
        let sp = rect_sum(
            &self.sum_p,
            stride,
            ov.px0,
            ov.py0,
            ov.px0 + ov.w,
            ov.py0 + ov.h,
        ) as f64;
        let spp = rect_sum(
            &self.sum_pp,
            stride,
            ov.px0,
            ov.py0,
            ov.px0 + ov.w,
            ov.py0 + ov.h,
        ) as f64;
        let sn = rect_sum(
            &self.sum_n,
            stride,
            ov.nx0,
            ov.ny0,
            ov.nx0 + ov.w,
            ov.ny0 + ov.h,
        ) as f64;
        let snn = rect_sum(
            &self.sum_nn,
            stride,
            ov.nx0,
            ov.ny0,
            ov.nx0 + ov.w,
            ov.ny0 + ov.h,
        ) as f64;

        let var_p = spp - (sp * sp) / cnt;
        let var_n = snn - (sn * sn) / cnt;
        if var_p <= 1e-6 * cnt || var_n <= 1e-6 * cnt {
            return Some(0.0);
        }

        let p_px = self.p.pixels();
        let n_px = self.n.pixels();
        let mut spn = 0u64;
        for ry in 0..ov.h {
            let pr = &p_px[(ov.py0 + ry) * self.w + ov.px0..(ov.py0 + ry) * self.w + ov.px0 + ov.w];
            let nr = &n_px[(ov.ny0 + ry) * self.w + ov.nx0..(ov.ny0 + ry) * self.w + ov.nx0 + ov.w];
            let mut row_dot = 0u32;
            for (&a, &b) in pr.iter().zip(nr.iter()) {
                row_dot += (a as u32) * (b as u32);
            }
            spn += row_dot as u64;
        }

        let cov = spn as f64 - (sp * sn) / cnt;
        Some((cov / (var_p * var_n).sqrt()).clamp(-1.0, 1.0))
    }
}

fn build_integral(pixels: &[u8], w: usize, h: usize) -> (Vec<u64>, Vec<u64>) {
    let stride = w + 1;
    let mut sum = vec![0u64; stride * (h + 1)];
    let mut sum_sq = vec![0u64; stride * (h + 1)];
    for y in 0..h {
        let mut row_s = 0u64;
        let mut row_sq = 0u64;
        let src = y * w;
        let prev_row = y * stride;
        let cur_row = (y + 1) * stride;
        for x in 0..w {
            let v = pixels[src + x] as u64;
            row_s += v;
            row_sq += v * v;
            sum[cur_row + x + 1] = sum[prev_row + x + 1] + row_s;
            sum_sq[cur_row + x + 1] = sum_sq[prev_row + x + 1] + row_sq;
        }
    }
    (sum, sum_sq)
}

#[inline]
fn rect_sum(sat: &[u64], stride: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> u64 {
    sat[y1 * stride + x1] + sat[y0 * stride + x0] - sat[y0 * stride + x1] - sat[y1 * stride + x0]
}

fn search_rect(
    pair: &IntegralPair<'_>,
    bounds: SearchBounds,
    expected: Offset,
    min_ov: Size,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    for dy in bounds.min_y..=bounds.max_y {
        for dx in bounds.min_x..=bounds.max_x {
            if let Some(score) = pair.zncc(dx, dy, min_ov.width, min_ov.height) {
                out.push(Candidate {
                    dx,
                    dy,
                    score,
                    dist2: dist2(dx, dy, expected),
                });
            }
        }
    }
    out
}

fn search_around_seeds(
    pair: &IntegralPair<'_>,
    seeds: &[(i32, i32)],
    radius: i32,
    bounds: SearchBounds,
    expected: Offset,
    min_ov: Size,
) -> Vec<Candidate> {
    let mut coords = Vec::new();
    for &(sx, sy) in seeds {
        let x0 = (sx - radius).max(bounds.min_x);
        let x1 = (sx + radius).min(bounds.max_x);
        let y0 = (sy - radius).max(bounds.min_y);
        let y1 = (sy + radius).min(bounds.max_y);
        for dy in y0..=y1 {
            for dx in x0..=x1 {
                coords.push((dx, dy));
            }
        }
    }
    coords.sort_unstable();
    coords.dedup();
    let mut out = Vec::with_capacity(coords.len());
    for (dx, dy) in coords {
        if let Some(score) = pair.zncc(dx, dy, min_ov.width, min_ov.height) {
            out.push(Candidate {
                dx,
                dy,
                score,
                dist2: dist2(dx, dy, expected),
            });
        }
    }
    out
}

fn top_distinct_peaks(
    candidates: &mut [Candidate],
    limit: usize,
    min_sep: i32,
    max_drop: Option<f64>,
) -> Vec<Candidate> {
    candidates.sort_by(|a, b| {
        score_key(b.score)
            .cmp(&score_key(a.score))
            .then_with(|| a.dist2.cmp(&b.dist2))
    });

    let Some(first) = candidates.first() else {
        return Vec::new();
    };
    let min_score = max_drop.map_or(f64::NEG_INFINITY, |drop| first.score - drop);

    let mut chosen: Vec<Candidate> = Vec::with_capacity(limit);
    for &c in candidates.iter() {
        if c.score < min_score {
            break;
        }
        let far_enough = chosen
            .iter()
            .all(|k| (k.dx - c.dx).abs() > min_sep || (k.dy - c.dy).abs() > min_sep);
        if far_enough {
            chosen.push(c);
            if chosen.len() >= limit {
                break;
            }
        }
    }
    chosen
}

#[inline]
fn overlap_rect(w: i32, h: i32, dx: i32, dy: i32, min_ov_w: i32, min_ov_h: i32) -> Option<Overlap> {
    let nx0 = (-dx).max(0);
    let ny0 = (-dy).max(0);
    let nx1 = (w - dx).min(w);
    let ny1 = (h - dy).min(h);
    let ow = nx1 - nx0;
    let oh = ny1 - ny0;
    if ow < min_ov_w || oh < min_ov_h {
        return None;
    }
    let px0 = nx0 + dx;
    let py0 = ny0 + dy;
    Some(Overlap {
        px0: px0 as usize,
        py0: py0 as usize,
        nx0: nx0 as usize,
        ny0: ny0 as usize,
        w: ow as usize,
        h: oh as usize,
    })
}

#[inline]
fn dist2(dx: i32, dy: i32, expected: Offset) -> i64 {
    let ex = dx as i64 - expected.dx as i64;
    let ey = dy as i64 - expected.dy as i64;
    ex * ex + ey * ey
}

#[inline]
fn floor_div(a: i32, b: i32) -> i32 {
    a.div_euclid(b)
}

#[inline]
fn ceil_div(a: i32, b: i32) -> i32 {
    -((-a).div_euclid(b))
}

#[inline]
fn div_round(a: i32, b: i32) -> i32 {
    if a >= 0 {
        (a + b / 2) / b
    } else {
        -((-a + b / 2) / b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank_frame(w: u32, h: u32) -> Frame {
        let stride = w as usize * Frame::BYTES_PER_PIXEL;
        Frame::new(Size::new(w, h), stride, vec![0; stride * h as usize]).expect("frame")
    }

    #[test]
    fn rejects_mismatched_sizes_and_empty_search() {
        let a = blank_frame(64, 64);
        let b = blank_frame(64, 32);
        assert!(matches!(
            measure_offset(&a, &b, Offset::ZERO, Size::new(16, 16)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            measure_offset(&a, &a, Offset::ZERO, Size::new(0, 16)),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            measure_offset(&a, &a, Offset::ZERO, Size::new(16, 0)),
            Err(Error::Invalid(_))
        ));
        let empty = blank_frame(0, 0);
        assert!(matches!(
            measure_offset(&empty, &empty, Offset::ZERO, Size::new(16, 16)),
            Err(Error::Invalid(_))
        ));
    }
}
