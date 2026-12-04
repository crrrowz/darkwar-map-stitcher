//! Coarse-to-fine offset matching between two map frames.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::{Frame, GrayImage};
use crate::geometry::{Offset, Size};

/// Default minimum overlap fraction required along both axes at every pyramid level.
pub const DEFAULT_MIN_OVERLAP_FRACTION: f32 = 0.25;

/// Minimum pixel standard deviation in grayscale levels `[0..255]` required for a confident match.
const MIN_CONTRAST_STD: f64 = 4.0;
/// Minimum local-high-pass standard deviation (2x amplified) for a tile to count as textured.
const MIN_HP_TEXTURE_STD: f64 = 3.5;
/// Local box radius (pixels) for high-pass contrast extraction (25x25 window).
const HIGH_PASS_RADIUS: usize = 12;
/// Minimum normalized score required for a confident match.
const MIN_CONFIDENT_SCORE: f32 = 0.50;
/// Quantizes a correlation score to `5e-4` steps so sorting has a strict total order while
/// treating near-identical peaks (e.g. periodic replicas with minor border-mean diffs) as ties
/// broken by closeness to `expected`.
#[inline]
fn score_key(score: f64) -> i64 {
    if score.is_nan() {
        i64::MIN
    } else {
        (score * 200.0).round() as i64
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

    let p_gray = prev.to_grayscale();
    let n_gray = next.to_grayscale();

    // Small images: score directly at full resolution.
    if size.width < 64 || size.height < 64 {
        let min_ov = min_overlap_pixels(size, min_overlap_fraction);
        let pair = RefinePair {
            p: &p_gray,
            n: &n_gray,
            p_gray: &p_gray,
            n_gray: &n_gray,
        };
        return refine_full_res(
            &pair,
            expected,
            (min_dx, max_dx, min_dy, max_dy),
            min_ov.width,
            min_ov.height,
        );
    }

    let mut p_hp_px = local_high_pass_pixels(&p_gray, HIGH_PASS_RADIUS);
    let mut n_hp_px = local_high_pass_pixels(&n_gray, HIGH_PASS_RADIUS);
    let mut p_gray_px = p_gray.pixels().to_vec();
    let mut n_gray_px = n_gray.pixels().to_vec();
    suppress_stationary_overlays(
        &mut p_hp_px,
        &mut n_hp_px,
        &mut p_gray_px,
        &mut n_gray_px,
        size,
    );
    let p_edge1 = edge_energy_image(size, &p_hp_px);
    let n_edge1 = edge_energy_image(size, &n_hp_px);
    let p_coarse1 = GrayImage::new(size, p_gray_px)?;
    let n_coarse1 = GrayImage::new(size, n_gray_px)?;
    let p1 = GrayImage::new(size, p_hp_px)?;
    let n1 = GrayImage::new(size, n_hp_px)?;

    let p2 = p_edge1.downscale(2)?;
    let n2 = n_edge1.downscale(2)?;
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
            top_distinct_peaks(&mut list8, 24, 2, None)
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
    let seeds_for_2x: Vec<(i32, i32)> = top_distinct_peaks(&mut list4, 16, 2, Some(0.15))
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
    let best2 = top_distinct_peaks(&mut list2, 9, 4, Some(0.12));

    // Stage 1x: refine around the winning 2x peak(s), clamped to allowed search bounds.
    let min_ov1 = min_overlap_pixels(size, min_overlap_fraction);
    if best2.is_empty() {
        let pair = RefinePair {
            p: &p_coarse1,
            n: &n_coarse1,
            p_gray: &p_gray,
            n_gray: &n_gray,
        };
        return refine_full_res(
            &pair,
            expected,
            (min_dx, max_dx, min_dy, max_dy),
            min_ov1.width,
            min_ov1.height,
        );
    }

    let seeds1: Vec<(i32, i32)> = best2.iter().map(|b| (b.dx * 2, b.dy * 2)).collect();
    let radius = if seeds1.len() == 1 { 3 } else { 2 };
    let rigid = refine_full_res_around_seeds(
        &p_coarse1,
        &n_coarse1,
        &p_gray,
        &n_gray,
        expected,
        &seeds1,
        radius,
        (min_dx, max_dx, min_dy, max_dy),
        min_ov1,
    )?;

    // When a pure rigid shift scores near-perfectly (orthographic/synthetic maps or near-still
    // captures), keep it immediately. Lower scores indicate either low contrast or 2.5D perspective
    // tilt, where the affine block solver is strictly more accurate at the overlap center.
    if rigid.score >= 0.93 || size.width < 128 || size.height < 128 {
        return Ok(rigid);
    }

    // For tilted/2.5D game cameras (perspective keystone across the view), refine the top distinct
    // coarse candidates allowing smooth per-block local warps so edge blocks aren't penalized.
    let mut warp_seeds: Vec<(i32, i32)> = Vec::with_capacity(4);
    warp_seeds.push((rigid.offset.dx, rigid.offset.dy));
    for &(sx, sy) in seeds1.iter() {
        if warp_seeds
            .iter()
            .all(|&(wx, wy)| (wx - sx).abs() > 16 || (wy - sy).abs() > 16)
        {
            warp_seeds.push((sx, sy));
            if warp_seeds.len() >= 4 {
                break;
            }
        }
    }
    let warped = refine_block_warp(
        &p_coarse1,
        &n_coarse1,
        &p1,
        &n1,
        expected,
        &warp_seeds,
        (min_dx, max_dx, min_dy, max_dy),
        min_ov1,
    );
    Ok(
        if score_key(warped.score as f64) >= score_key(rigid.score as f64)
            && (warped.confident || !rigid.confident)
        {
            warped
        } else {
            rigid
        },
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

/// Extracts zero-centered local high-pass detail (`128 + 2 * (gray - local_mean)`)
/// so smooth vignette/lighting shading across sparse terrain cancels out.
pub(crate) fn local_high_pass_pixels(gray: &GrayImage, radius: usize) -> Vec<u8> {
    let w = gray.size().width as usize;
    let h = gray.size().height as usize;
    let px = gray.pixels();
    let stride = w + 1;
    let mut sat = vec![0u32; stride * (h + 1)];
    for y in 0..h {
        let mut row_acc = 0u32;
        let row = &px[y * w..(y + 1) * w];
        let prev_off = y * stride;
        let cur_off = (y + 1) * stride;
        for x in 0..w {
            row_acc += row[x] as u32;
            sat[cur_off + x + 1] = sat[prev_off + x + 1] + row_acc;
        }
    }

    let mut out = vec![128u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius + 1).min(h);
        let top = y0 * stride;
        let bot = y1 * stride;
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius + 1).min(w);
            let area = ((x1 - x0) * (y1 - y0)) as i32;
            let sum = (sat[bot + x1] + sat[top + x0] - sat[top + x1] - sat[bot + x0]) as i32;
            let mean = sum / area;
            let val = px[y * w + x] as i32;
            out[y * w + x] = (128 + (val - mean) * 2).clamp(0, 255) as u8;
        }
    }
    out
}

/// Non-negative edge energy `min(255, 2 * |hp - 128|)` for coarse downscaling so adjacent
/// positive and negative lobes never cancel each other out under 4x/8x box averaging.
fn edge_energy_image(size: Size, hp_px: &[u8]) -> GrayImage {
    let out: Vec<u8> = hp_px
        .iter()
        .map(|&v| v.abs_diff(128).saturating_mul(2))
        .collect();
    GrayImage::new(size, out).expect("same dimensions")
}

/// Suppresses stationary UI banners/badges (e.g. notification strips fixed at pixel y while
/// the rest of the map moved). Leaves everything intact if most textured blocks match at (0, 0).
pub(crate) fn suppress_stationary_overlays(
    p_hp: &mut [u8],
    n_hp: &mut [u8],
    p_gray: &mut [u8],
    n_gray: &mut [u8],
    size: Size,
) {
    let w = size.width as usize;
    let h = size.height as usize;
    const BLK: usize = 16;
    let cols = w / BLK;
    let rows = h / BLK;
    if cols == 0 || rows == 0 {
        return;
    }

    let mut stationary_blocks: Vec<(usize, usize)> = Vec::new();
    let mut textured_blocks = 0usize;
    let mut non_banner_sum = 0u64;
    let mut non_banner_cnt = 0u64;

    for by in 0..rows {
        let y0 = by * BLK;
        for bx in 0..cols {
            let x0 = bx * BLK;
            let mut edge_sum = 0u32;
            let mut diff_sum = 0u32;
            let mut block_gray = 0u32;
            for dy in 0..BLK {
                let row_idx = (y0 + dy) * w + x0;
                for dx in 0..BLK {
                    let pv = p_hp[row_idx + dx];
                    let nv = n_hp[row_idx + dx];
                    edge_sum += pv.abs_diff(128) as u32 + nv.abs_diff(128) as u32;
                    diff_sum += pv.abs_diff(nv) as u32;
                    block_gray += p_gray[row_idx + dx] as u32;
                }
            }
            if edge_sum >= (BLK * BLK * 2 * 6) as u32 {
                textured_blocks += 1;
                if diff_sum * 4 <= edge_sum {
                    stationary_blocks.push((bx, by));
                    continue;
                }
            }
            non_banner_sum += block_gray as u64;
            non_banner_cnt += (BLK * BLK) as u64;
        }
    }

    if textured_blocks >= 4
        && !stationary_blocks.is_empty()
        && stationary_blocks.len() * 3 <= textured_blocks
    {
        let fill_gray = non_banner_sum
            .checked_div(non_banner_cnt)
            .map_or(120, |avg| avg as u8);
        for (bx, by) in stationary_blocks {
            let y0 = by * BLK;
            let x0 = bx * BLK;
            for dy in 0..BLK {
                let start = (y0 + dy) * w + x0;
                p_hp[start..start + BLK].fill(128);
                n_hp[start..start + BLK].fill(128);
                p_gray[start..start + BLK].fill(fill_gray);
                n_gray[start..start + BLK].fill(fill_gray);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct WarpFit {
    px: [f64; 4],
    py: [f64; 4],
}

struct BlockGridMatch {
    dx: i32,
    dy: i32,
    score: f64,
    fit: WarpFit,
}

struct BlockBest {
    offset: Offset,
    score: f64,
    dist2: i64,
    fit: WarpFit,
}

struct RefinePair<'a> {
    p: &'a GrayImage,
    n: &'a GrayImage,
    p_gray: &'a GrayImage,
    n_gray: &'a GrayImage,
}

/// Evaluates candidate seeds with a 2-pass per-block local alignment (`4x4` grid) and fits a
/// regularized linear warp field `d(u, v) = c0 + a*u + b*v` evaluated at the exact overlap
/// center `(u=0, v=0)` so 2.5D perspective foreshortening cancels symmetrically (`A->B` == `-B->A`)
/// and multi-step chains (`A->B + B->C == A->C`) remain consistent.
#[allow(clippy::too_many_arguments)]
fn refine_block_warp(
    p_gray_masked: &GrayImage,
    n_gray_masked: &GrayImage,
    p_hp: &GrayImage,
    n_hp: &GrayImage,
    expected: Offset,
    seeds: &[(i32, i32)],
    bounds: (i32, i32, i32, i32),
    min_ov: Size,
) -> OffsetMatch {
    let w = p_gray_masked.size().width as i32;
    let h = p_gray_masked.size().height as i32;
    let (bx0, bx1, by0, by1) = bounds;
    let mut best: Option<BlockBest> = None;

    for &(cdx, cdy) in seeds {
        let Some(grid_match) = eval_block_grid(
            p_gray_masked,
            n_gray_masked,
            p_hp,
            n_hp,
            cdx,
            cdy,
            3,
            None,
            bounds,
            min_ov,
        ) else {
            continue;
        };

        if overlap_rect(
            w,
            h,
            grid_match.dx,
            grid_match.dy,
            min_ov.width as i32,
            min_ov.height as i32,
        )
        .is_none()
        {
            continue;
        }
        let d2 = dist2(grid_match.dx, grid_match.dy, expected);
        let sk = score_key(grid_match.score);
        let better = match best {
            None => true,
            Some(ref b) => {
                let bk = score_key(b.score);
                sk > bk || (sk == bk && d2 < b.dist2)
            }
        };
        if better {
            best = Some(BlockBest {
                offset: Offset::new(grid_match.dx.clamp(bx0, bx1), grid_match.dy.clamp(by0, by1)),
                score: grid_match.score,
                dist2: d2,
                fit: grid_match.fit,
            });
        }
    }

    // Converge from the winning seed with slope-guided 1-px symmetric search so outer
    // perspective blocks align cleanly and forward/reverse sample identical pixels.
    if let Some(first_best) = best {
        let mut cur_dx = first_best.offset.dx;
        let mut cur_dy = first_best.offset.dy;
        let mut plane = first_best.fit;
        best = Some(first_best);
        for _pass in 0..4 {
            let Some(gm) = eval_block_grid(
                p_gray_masked,
                n_gray_masked,
                p_hp,
                n_hp,
                cur_dx,
                cur_dy,
                1,
                Some(plane),
                bounds,
                min_ov,
            ) else {
                break;
            };
            if overlap_rect(
                w,
                h,
                gm.dx,
                gm.dy,
                min_ov.width as i32,
                min_ov.height as i32,
            )
            .is_none()
            {
                break;
            }
            let converged = gm.dx == cur_dx && gm.dy == cur_dy;
            cur_dx = gm.dx;
            cur_dy = gm.dy;
            plane = gm.fit;
            best = Some(BlockBest {
                offset: Offset::new(cur_dx, cur_dy),
                score: gm.score,
                dist2: dist2(cur_dx, cur_dy, expected),
                fit: plane,
            });
            if converged {
                break;
            }
        }
    }

    match best {
        Some(b) => {
            let score_f32 = b.score.clamp(-1.0, 1.0) as f32;
            OffsetMatch {
                offset: b.offset,
                score: score_f32,
                confident: score_f32 >= MIN_CONFIDENT_SCORE,
            }
        }
        None => OffsetMatch {
            offset: expected,
            score: 0.0,
            confident: false,
        },
    }
}

#[derive(Clone, Copy)]
struct BlockObs {
    u: f64,
    v: f64,
    jx: f64,
    jy: f64,
    score: f64,
    hp_score: f64,
}

#[inline]
fn split_sym_shift(j: i32) -> (i32, i32) {
    let p_off = j.div_euclid(2);
    let n_off = p_off - j;
    (p_off, n_off)
}

#[allow(clippy::too_many_arguments)]
fn scan_block_sym(
    img_p: &GrayImage,
    img_n: &GrayImage,
    ov: Overlap,
    x0: usize,
    y0: usize,
    bw: usize,
    bh: usize,
    base_jx: i32,
    base_jy: i32,
    search_r: i32,
    coarse_step: i32,
) -> (f64, i32, i32) {
    let w = img_p.size().width as i32;
    let h = img_p.size().height as i32;
    let mut local = (-1.0f64, base_jx, base_jy);
    let eval_cand = |jx: i32, jy: i32, local: &mut (f64, i32, i32)| {
        let (p_ox, n_ox) = split_sym_shift(jx);
        let (p_oy, n_oy) = split_sym_shift(jy);
        let px = (ov.px0 + x0) as i32 + p_ox;
        let py = (ov.py0 + y0) as i32 + p_oy;
        let nx = (ov.nx0 + x0) as i32 + n_ox;
        let ny = (ov.ny0 + y0) as i32 + n_oy;
        if px >= 0
            && py >= 0
            && px + bw as i32 <= w
            && py + bh as i32 <= h
            && nx >= 0
            && ny >= 0
            && nx + bw as i32 <= w
            && ny + bh as i32 <= h
        {
            let s = patch_zncc(
                img_p,
                img_n,
                px as usize,
                py as usize,
                nx as usize,
                ny as usize,
                bw,
                bh,
            );
            let better = s > local.0 + 1e-12
                || ((s - local.0).abs() <= 1e-12
                    && jx * jx + jy * jy < local.1 * local.1 + local.2 * local.2);
            if better {
                *local = (s, jx, jy);
            }
        }
    };

    let mut jy = base_jy - search_r;
    while jy <= base_jy + search_r {
        let mut jx = base_jx - search_r;
        while jx <= base_jx + search_r {
            eval_cand(jx, jy, &mut local);
            jx += coarse_step;
        }
        jy += coarse_step;
    }
    if coarse_step > 1 {
        let fine_r = coarse_step - 1;
        let (_, cj_x, cj_y) = local;
        for fy in (cj_y - fine_r)..=(cj_y + fine_r) {
            for fx in (cj_x - fine_r)..=(cj_x + fine_r) {
                eval_cand(fx, fy, &mut local);
            }
        }
    }
    local
}

#[allow(clippy::too_many_arguments)]
fn eval_block_grid(
    p_gray_masked: &GrayImage,
    n_gray_masked: &GrayImage,
    p_hp: &GrayImage,
    n_hp: &GrayImage,
    cdx: i32,
    cdy: i32,
    coarse_step: i32,
    guided_plane: Option<WarpFit>,
    bounds: (i32, i32, i32, i32),
    min_ov: Size,
) -> Option<BlockGridMatch> {
    let w = p_gray_masked.size().width as i32;
    let h = p_gray_masked.size().height as i32;
    let (bx0, bx1, by0, by1) = bounds;
    let ov = overlap_rect(w, h, cdx, cdy, min_ov.width as i32, min_ov.height as i32)?;

    let grid = if ov.w >= 200 && ov.h >= 200 { 4 } else { 3 };
    let pad_x = ((ov.w - grid * 20) / 2).min(18);
    let pad_y = ((ov.h - grid * 20) / 2).min(24);
    if pad_x < 4 || pad_y < 4 {
        return None;
    }
    let inner_w = ov.w - pad_x * 2;
    let inner_h = ov.h - pad_y * 2;
    let mut obs: Vec<BlockObs> = Vec::with_capacity(grid * grid);
    let half_w = (ov.w as f64 / 2.0).max(1.0);
    let half_h = (ov.h as f64 / 2.0).max(1.0);

    for gy in 0..grid {
        let y0 = pad_y + gy * inner_h / grid;
        let y1 = pad_y + (gy + 1) * inner_h / grid;
        let bh = y1 - y0;
        if bh < 18 {
            continue;
        }
        for gx in 0..grid {
            let x0 = pad_x + gx * inner_w / grid;
            let x1 = pad_x + (gx + 1) * inner_w / grid;
            let bw = x1 - x0;
            if bw < 18 {
                continue;
            }
            let (_, hp_var_n0) = patch_stats(n_hp, ov.nx0 + x0, ov.ny0 + y0, bw, bh);
            let (_, hp_var_p0) = patch_stats(p_hp, ov.px0 + x0, ov.py0 + y0, bw, bh);
            if hp_var_n0.max(hp_var_p0) < MIN_HP_TEXTURE_STD * MIN_HP_TEXTURE_STD {
                continue;
            }

            let u0 = (x0 as f64 + bw as f64 / 2.0 - half_w) / half_w;
            let v0 = (y0 as f64 + bh as f64 / 2.0 - half_h) / half_h;
            let (base_jx, base_jy, search_r) = match guided_plane {
                Some(fit) => {
                    let gx_pred =
                        (fit.px[1] * u0 + fit.px[2] * v0 + fit.px[3] * v0 * v0).round() as i32;
                    let gy_pred =
                        (fit.py[1] * u0 + fit.py[2] * v0 + fit.py[3] * v0 * v0).round() as i32;
                    (gx_pred.clamp(-36, 36), gy_pred.clamp(-42, 42), 10i32)
                }
                None => (0, 0, pad_x.max(pad_y) as i32),
            };

            let mut local = scan_block_sym(
                p_gray_masked,
                n_gray_masked,
                ov,
                x0,
                y0,
                bw,
                bh,
                base_jx,
                base_jy,
                search_r,
                coarse_step,
            );
            if guided_plane.is_some() && local.0 < 0.45 {
                let hp_local = scan_block_sym(
                    p_hp,
                    n_hp,
                    ov,
                    x0,
                    y0,
                    bw,
                    bh,
                    base_jx,
                    base_jy,
                    search_r,
                    coarse_step,
                );
                if hp_local.0 >= 0.50 && hp_local.0 * 0.94 > local.0 {
                    local = (hp_local.0 * 0.94, hp_local.1, hp_local.2);
                }
            }

            // Verify BOTH matched patches carry real texture (symmetric under p <-> n).
            let (p_ox, n_ox) = split_sym_shift(local.1);
            let (p_oy, n_oy) = split_sym_shift(local.2);
            let mpx = (ov.px0 + x0) as i32 + p_ox;
            let mpy = (ov.py0 + y0) as i32 + p_oy;
            let mnx = (ov.nx0 + x0) as i32 + n_ox;
            let mny = (ov.ny0 + y0) as i32 + n_oy;
            if mpx < 0
                || mpy < 0
                || mnx < 0
                || mny < 0
                || mpx + bw as i32 > w
                || mpy + bh as i32 > h
                || mnx + bw as i32 > w
                || mny + bh as i32 > h
            {
                continue;
            }
            let (mpx, mpy, mnx, mny) = (mpx as usize, mpy as usize, mnx as usize, mny as usize);
            let (_, hp_var_p) = patch_stats(p_hp, mpx, mpy, bw, bh);
            let (_, hp_var_n) = patch_stats(n_hp, mnx, mny, bw, bh);
            let (_, gray_var_p) = patch_stats(p_gray_masked, mpx, mpy, bw, bh);
            let (_, gray_var_n) = patch_stats(n_gray_masked, mnx, mny, bw, bh);
            if hp_var_p.min(hp_var_n) < (MIN_HP_TEXTURE_STD * MIN_HP_TEXTURE_STD) * 0.5
                || gray_var_p.min(gray_var_n) < 4.0
            {
                continue;
            }
            let hp_score = if local.0 >= 0.25 && local.0 < 0.54 {
                patch_zncc(p_hp, n_hp, mpx, mpy, mnx, mny, bw, bh)
            } else {
                0.0
            };

            let (cx_blk, cy_blk) = edge_centroid_in_block(p_hp, mpx, mpy, n_hp, mnx, mny, bw, bh);
            let mid_ox = (p_ox + n_ox) as f64 * 0.5;
            let mid_oy = (p_oy + n_oy) as f64 * 0.5;
            let u = (x0 as f64 + cx_blk + mid_ox - half_w) / half_w;
            let v = (y0 as f64 + cy_blk + mid_oy - half_h) / half_h;
            obs.push(BlockObs {
                u,
                v,
                jx: local.1 as f64,
                jy: local.2 as f64,
                score: local.0,
                hp_score,
            });
        }
    }

    if obs.len() < 3 {
        return None;
    }

    // Fit smooth displacement surface (`1, u, v, v^2`) with IRLS to handle 2.5D curvature and
    // reject moving objects / banners, then evaluate at exact overlap center `(u=0, v=0)`.
    let (px_fit, py_fit, residuals) = fit_center_affine(&obs);

    let mut inlier_scores: Vec<f64> = obs
        .iter()
        .zip(residuals.iter())
        .filter_map(|(o, err)| {
            let s = o.score.max(o.hp_score);
            if s >= 0.40 && *err <= 5.5 {
                Some(s)
            } else {
                None
            }
        })
        .collect();
    let tight_strong = obs
        .iter()
        .zip(residuals.iter())
        .filter(|(o, err)| o.score.max(o.hp_score) >= 0.55 && **err <= 4.5)
        .count();
    let valid_blocks = obs
        .iter()
        .filter(|o| o.score.max(o.hp_score) >= 0.40)
        .count()
        .max(1);
    let avg = if (inlier_scores.len() >= 3
        && tight_strong >= 2
        && inlier_scores.len() * 2 >= valid_blocks)
        || (tight_strong >= 3 && inlier_scores.len() * 2 >= valid_blocks)
    {
        inlier_scores.sort_by(|a, b| a.total_cmp(b));
        let drop_low = (inlier_scores.len() / 5).min(inlier_scores.len().saturating_sub(1));
        let kept = &inlier_scores[drop_low..];
        kept.iter().sum::<f64>() / kept.len() as f64
    } else {
        let mut all_scores: Vec<f64> = obs.iter().map(|o| o.score.max(o.hp_score)).collect();
        all_scores.sort_by(|a, b| a.total_cmp(b));
        let drop_low = (all_scores.len() / 4).min(all_scores.len().saturating_sub(1));
        let kept = &all_scores[drop_low..];
        kept.iter().sum::<f64>() / kept.len() as f64
    };

    let final_dx = (cdx + px_fit[0].round() as i32).clamp(bx0, bx1);
    let final_dy = (cdy + py_fit[0].round() as i32).clamp(by0, by1);
    Some(BlockGridMatch {
        dx: final_dx,
        dy: final_dy,
        score: avg,
        fit: WarpFit {
            px: px_fit,
            py: py_fit,
        },
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn edge_centroid_in_block(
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

/// Robustly fits `d(u, v) = c0 + a*u + b*v + q*v^2` (`q = 0` for x, and for y unless
/// active blocks span both top and bottom) and returns `(px, py, per_block_residuals)`.
fn fit_center_affine(obs: &[BlockObs]) -> ([f64; 4], [f64; 4], Vec<f64>) {
    let good_count = obs
        .iter()
        .filter(|o| o.score.max(o.hp_score) >= 0.40)
        .count();
    let min_init = if good_count >= 3 { 0.40 } else { 0.0 };
    let base_weight = |o: &BlockObs| -> f64 {
        let s = o.score.max(o.hp_score);
        if s >= min_init { s * s } else { 0.0 }
    };
    let mut weights: Vec<f64> = obs.iter().map(base_weight).collect();
    let mut px = [0.0f64; 4];
    let mut py = [0.0f64; 4];

    for _iter in 0..3 {
        px = solve_weighted_poly(obs, &weights, true);
        py = solve_weighted_poly(obs, &weights, false);
        let inliers = obs
            .iter()
            .filter(|o| {
                let s = o.score.max(o.hp_score);
                let ex = o.jx - (px[0] + px[1] * o.u + px[2] * o.v + px[3] * o.v * o.v);
                let ey = o.jy - (py[0] + py[1] * o.u + py[2] * o.v + py[3] * o.v * o.v);
                s >= min_init && (ex * ex + ey * ey) <= 25.0
            })
            .count();
        for (idx, o) in obs.iter().enumerate() {
            let ex = o.jx - (px[0] + px[1] * o.u + px[2] * o.v + px[3] * o.v * o.v);
            let ey = o.jy - (py[0] + py[1] * o.u + py[2] * o.v + py[3] * o.v * o.v);
            let err2 = ex * ex + ey * ey;
            let base = base_weight(o);
            weights[idx] = if err2 > 25.0 && inliers >= 3 {
                0.0
            } else if err2 > 25.0 {
                0.005 * base
            } else {
                base / (1.0 + err2 / 4.0)
            };
        }
    }

    let residuals = obs
        .iter()
        .map(|o| {
            let ex = o.jx - (px[0] + px[1] * o.u + px[2] * o.v + px[3] * o.v * o.v);
            let ey = o.jy - (py[0] + py[1] * o.u + py[2] * o.v + py[3] * o.v * o.v);
            (ex * ex + ey * ey).sqrt()
        })
        .collect();
    (px, py, residuals)
}

fn solve_weighted_poly(obs: &[BlockObs], weights: &[f64], is_x: bool) -> [f64; 4] {
    let mut a = [[0.0f64; 4]; 4];
    let mut b = [0.0f64; 4];
    let mut w_sum = 0.0f64;
    let mut active = 0usize;
    let mut has_left = false;
    let mut has_right = false;
    let mut has_top = false;
    let mut has_bot = false;

    for (o, &w) in obs.iter().zip(weights.iter()) {
        if w > 0.0 {
            active += 1;
            if o.u < -0.15 {
                has_left = true;
            }
            if o.u > 0.15 {
                has_right = true;
            }
            if o.v < -0.15 {
                has_top = true;
            }
            if o.v > 0.15 {
                has_bot = true;
            }
        }
        let basis = [1.0, o.u, o.v, o.v * o.v];
        let val = if is_x { o.jx } else { o.jy };
        w_sum += w;
        for r in 0..4 {
            b[r] += w * basis[r] * val;
            for c in 0..4 {
                a[r][c] += w * basis[r] * basis[c];
            }
        }
    }
    let reg_base = w_sum.max(1e-6);
    let u_span = has_left && has_right && active >= 4;
    let v_span = has_top && has_bot && active >= 4;
    a[1][1] += if u_span { 0.008 } else { 0.15 } * reg_base;
    a[2][2] += if v_span { 0.006 } else { 0.12 } * reg_base;
    if !is_x && v_span {
        a[3][3] += 0.03 * reg_base;
    } else {
        a[3][3] += 1e6 * reg_base;
    }

    solve_4x4(a, b).unwrap_or_else(|| {
        let mut num = 0.0;
        let mut den = 0.0;
        for (o, &w) in obs.iter().zip(weights.iter()) {
            let val = if is_x { o.jx } else { o.jy };
            num += w * val;
            den += w;
        }
        [if den > 0.0 { num / den } else { 0.0 }, 0.0, 0.0, 0.0]
    })
}

fn solve_4x4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let mut piv = col;
        for row in (col + 1)..4 {
            if a[row][col].abs() > a[piv][col].abs() {
                piv = row;
            }
        }
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        let inv = 1.0 / a[col][col];
        for cell in &mut a[col][col..4] {
            *cell *= inv;
        }
        b[col] *= inv;
        let piv_row = a[col];
        for row in 0..4 {
            if row != col {
                let f = a[row][col];
                for (dst, &src) in a[row][col..4].iter_mut().zip(&piv_row[col..4]) {
                    *dst -= f * src;
                }
                b[row] -= f * b[col];
            }
        }
    }
    Some(b)
}

pub(crate) fn patch_stats(
    img: &GrayImage,
    x0: usize,
    y0: usize,
    bw: usize,
    bh: usize,
) -> (f64, f64) {
    let w = img.size().width as usize;
    let px = img.pixels();
    let (mut s, mut ss) = (0u64, 0u64);
    let cnt = (bw * bh) as f64;
    for y in 0..bh {
        let row = &px[(y0 + y) * w + x0..(y0 + y) * w + x0 + bw];
        let (mut rs, mut rss) = (0u32, 0u32);
        for &v in row {
            let vu = v as u32;
            rs += vu;
            rss += vu * vu;
        }
        s += rs as u64;
        ss += rss as u64;
    }
    let var = (ss as f64 - (s as f64 * s as f64) / cnt) / cnt;
    (s as f64 / cnt, var)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn patch_zncc(
    p: &GrayImage,
    n: &GrayImage,
    px0: usize,
    py0: usize,
    nx0: usize,
    ny0: usize,
    bw: usize,
    bh: usize,
) -> f64 {
    let pw = p.size().width as usize;
    let nw = n.size().width as usize;
    let p_px = p.pixels();
    let n_px = n.pixels();
    let cnt = (bw * bh) as f64;
    let (mut sp, mut sn, mut spp, mut snn, mut spn) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for y in 0..bh {
        let pr = &p_px[(py0 + y) * pw + px0..(py0 + y) * pw + px0 + bw];
        let nr = &n_px[(ny0 + y) * nw + nx0..(ny0 + y) * nw + nx0 + bw];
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
    if var_p <= 1e-6 * cnt || var_n <= 1e-6 * cnt {
        return 0.0;
    }
    let cov = spn as f64 - (sp as f64 * sn as f64) / cnt;
    (cov / (var_p * var_n).sqrt()).clamp(-1.0, 1.0)
}

fn refine_full_res(
    pair: &RefinePair<'_>,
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
    evaluate_full_res_coords(
        pair.p,
        pair.n,
        pair.p_gray,
        pair.n_gray,
        expected,
        &coords,
        Size::new(min_ov_w, min_ov_h),
    )
}

#[allow(clippy::too_many_arguments)]
fn refine_full_res_around_seeds(
    p: &GrayImage,
    n: &GrayImage,
    p_gray: &GrayImage,
    n_gray: &GrayImage,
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
    evaluate_full_res_coords(p, n, p_gray, n_gray, expected, &coords, min_ov)
}

fn evaluate_full_res_coords(
    p: &GrayImage,
    n: &GrayImage,
    p_gray: &GrayImage,
    n_gray: &GrayImage,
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
            trimmed_block_zncc(p, n, p_gray, n_gray, ov)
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

/// Computes block-wise trimmed ZNCC over the overlap (6x6 on >= 192x192 overlaps, 4x4 otherwise).
/// Empty flat blocks are skipped so sparse icons over smooth terrain aren't diluted, while up to
/// 25% outlier blocks (moving troops, stationary banner edges) are trimmed.
fn trimmed_block_zncc(
    p: &GrayImage,
    n: &GrayImage,
    p_gray: &GrayImage,
    n_gray: &GrayImage,
    ov: Overlap,
) -> (f64, bool) {
    let grid = if ov.w >= 192 && ov.h >= 192 { 6 } else { 4 };
    let pw = p.size().width as usize;
    let nw = n.size().width as usize;
    let p_px = p.pixels();
    let n_px = n.pixels();
    let pg_px = p_gray.pixels();
    let ng_px = n_gray.pixels();

    let mut tile_scores = [0.0f64; 36];
    let mut tile_count = 0usize;
    let mut grayscale_textured = 0usize;
    let mut hp_active = 0usize;
    let mut total_blocks = 0usize;

    for ty in 0..grid {
        let y_start = (ty * ov.h) / grid;
        let y_end = ((ty + 1) * ov.h) / grid;
        if y_end <= y_start {
            continue;
        }
        for tx in 0..grid {
            let x_start = (tx * ov.w) / grid;
            let x_end = ((tx + 1) * ov.w) / grid;
            let tw = x_end - x_start;
            let th = y_end - y_start;
            if tw == 0 || th == 0 {
                continue;
            }
            total_blocks += 1;
            let cnt = (tw * th) as f64;
            let (mut sp, mut sn, mut spp, mut snn, mut spn) = (0u64, 0u64, 0u64, 0u64, 0u64);
            let (mut gsp, mut gsn, mut gspp, mut gsnn) = (0u64, 0u64, 0u64, 0u64);

            for ry in y_start..y_end {
                let p_off = (ov.py0 + ry) * pw + ov.px0 + x_start;
                let n_off = (ov.ny0 + ry) * nw + ov.nx0 + x_start;
                let pr = &p_px[p_off..p_off + tw];
                let nr = &n_px[n_off..n_off + tw];
                let pgr = &pg_px[p_off..p_off + tw];
                let ngr = &ng_px[n_off..n_off + tw];

                let (mut rsp, mut rsn, mut rspp, mut rsnn, mut rspn) =
                    (0u32, 0u32, 0u32, 0u32, 0u32);
                let (mut rgsp, mut rgsn, mut rgspp, mut rgsnn) = (0u32, 0u32, 0u32, 0u32);
                for (((&a, &b), &ga), &gb) in
                    pr.iter().zip(nr.iter()).zip(pgr.iter()).zip(ngr.iter())
                {
                    let au = a as u32;
                    let bu = b as u32;
                    rsp += au;
                    rsn += bu;
                    rspp += au * au;
                    rsnn += bu * bu;
                    rspn += au * bu;

                    let gau = ga as u32;
                    let gbu = gb as u32;
                    rgsp += gau;
                    rgsn += gbu;
                    rgspp += gau * gau;
                    rgsnn += gbu * gbu;
                }
                sp += rsp as u64;
                sn += rsn as u64;
                spp += rspp as u64;
                snn += rsnn as u64;
                spn += rspn as u64;
                gsp += rgsp as u64;
                gsn += rgsn as u64;
                gspp += rgspp as u64;
                gsnn += rgsnn as u64;
            }

            let var_pg = gspp as f64 - (gsp as f64 * gsp as f64) / cnt;
            let var_ng = gsnn as f64 - (gsn as f64 * gsn as f64) / cnt;
            let min_gray_var = MIN_CONTRAST_STD * MIN_CONTRAST_STD * cnt;
            if var_pg >= min_gray_var && var_ng >= min_gray_var {
                grayscale_textured += 1;
            }

            let var_p = spp as f64 - (sp as f64 * sp as f64) / cnt;
            let var_n = snn as f64 - (sn as f64 * sn as f64) / cnt;
            let min_hp_var = MIN_HP_TEXTURE_STD * MIN_HP_TEXTURE_STD * cnt;
            let p_has = var_p >= min_hp_var;
            let n_has = var_n >= min_hp_var;
            if p_has || n_has {
                hp_active += 1;
            }

            if p_has && n_has {
                let cov = spn as f64 - (sp as f64 * sn as f64) / cnt;
                tile_scores[tile_count] = (cov / (var_p * var_n).sqrt()).clamp(-1.0, 1.0);
                tile_count += 1;
            } else if (p_has && var_n < 0.35 * min_hp_var) || (n_has && var_p < 0.35 * min_hp_var) {
                // Strong edges paired with flat grass: clear mismatch penalty.
                tile_scores[tile_count] = 0.0;
                tile_count += 1;
            }
        }
    }

    if tile_count == 0 {
        return (0.0, false);
    }

    let valid = &mut tile_scores[..tile_count];
    valid.sort_by(|a, b| a.total_cmp(b));
    let drop_low = (tile_count / 4).min(tile_count.saturating_sub(1));
    let kept = &valid[drop_low..];
    let avg = kept.iter().sum::<f64>() / kept.len() as f64;
    let has_contrast = grayscale_textured >= 1 && hp_active >= (total_blocks / 6).max(2);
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
