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
        (score * 2000.0).round() as i64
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
    let mut p_gray_px = p_gray.pixels().to_vec();
    let mut n_gray_px = n_gray.pixels().to_vec();
    let p_masked = fill_transparent_with_mean(prev, &mut p_gray_px);
    let n_masked = fill_transparent_with_mean(next, &mut n_gray_px);
    let p_gray_clean = if p_masked {
        GrayImage::new(size, p_gray_px.clone())?
    } else {
        p_gray.clone()
    };
    let n_gray_clean = if n_masked {
        GrayImage::new(size, n_gray_px.clone())?
    } else {
        n_gray.clone()
    };

    // Small images: score directly at full resolution.
    if size.width < 64 || size.height < 64 {
        let min_ov = min_overlap_pixels(size, min_overlap_fraction);
        let pair = RefinePair {
            p: &p_gray_clean,
            n: &n_gray_clean,
            p_hp: None,
            n_hp: None,
            p_gray: &p_gray_clean,
            n_gray: &n_gray_clean,
        };
        return refine_full_res(
            &pair,
            expected,
            (min_dx, max_dx, min_dy, max_dy),
            min_ov.width,
            min_ov.height,
        );
    }

    let mut p_hp_px = local_high_pass_pixels(&p_gray_clean, HIGH_PASS_RADIUS);
    let mut n_hp_px = local_high_pass_pixels(&n_gray_clean, HIGH_PASS_RADIUS);
    if p_masked {
        zero_hp_transparent(prev, &mut p_hp_px);
    }
    if n_masked {
        zero_hp_transparent(next, &mut n_hp_px);
    }
    suppress_stationary_overlays(
        &mut p_hp_px,
        &mut n_hp_px,
        &mut p_gray_px,
        &mut n_gray_px,
        size,
    );
    let p_edge1 = edge_energy_image(size, &p_hp_px);
    let n_edge1 = edge_energy_image(size, &n_hp_px);
    let p_hp1 = GrayImage::new(size, p_hp_px)?;
    let n_hp1 = GrayImage::new(size, n_hp_px)?;
    let p_coarse1 = GrayImage::new(size, p_gray_px)?;
    let n_coarse1 = GrayImage::new(size, n_gray_px)?;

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
    let best2 = top_distinct_peaks(&mut list2, 9, 4, Some(0.22));

    // Stage 1x: refine around the winning 2x peak(s), clamped to allowed search bounds.
    let min_ov1 = min_overlap_pixels(size, min_overlap_fraction);
    let pair = RefinePair {
        p: &p_coarse1,
        n: &n_coarse1,
        p_hp: Some(&p_hp1),
        n_hp: Some(&n_hp1),
        p_gray: &p_gray_clean,
        n_gray: &n_gray_clean,
    };
    if best2.is_empty() {
        return refine_full_res(
            &pair,
            expected,
            (min_dx, max_dx, min_dy, max_dy),
            min_ov1.width,
            min_ov1.height,
        );
    }

    let seeds1: Vec<(i32, i32)> = best2.iter().map(|b| (b.dx * 2, b.dy * 2)).collect();
    refine_full_res_around_seeds(
        &pair,
        expected,
        &seeds1,
        3,
        (min_dx, max_dx, min_dy, max_dy),
        min_ov1,
    )
}

/// Replaces `alpha == 0` out-of-bounds rectified corners with the mean opaque luminance so
/// local high-pass filtering does not create artificial boundary halos. Returns `true` when
/// the frame contains a mix of transparent and opaque pixels.
fn fill_transparent_with_mean(frame: &Frame, gray_px: &mut [u8]) -> bool {
    let size = frame.size();
    let w = size.width as usize;
    let mut opaque_sum = 0u64;
    let mut opaque_cnt = 0u64;
    let mut has_transparent = false;
    for y in 0..size.height {
        let row = frame.row(y).expect("y < height");
        let g_row = &gray_px[y as usize * w..(y as usize + 1) * w];
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[3] == 0 {
                has_transparent = true;
            } else {
                opaque_sum += g_row[x] as u64;
                opaque_cnt += 1;
            }
        }
    }
    if !has_transparent || opaque_cnt == 0 {
        return false;
    }
    let mean = (opaque_sum / opaque_cnt) as u8;
    for y in 0..size.height {
        let row = frame.row(y).expect("y < height");
        let g_row = &mut gray_px[y as usize * w..(y as usize + 1) * w];
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[3] == 0 {
                g_row[x] = mean;
            }
        }
    }
    true
}

fn zero_hp_transparent(frame: &Frame, hp_px: &mut [u8]) {
    let size = frame.size();
    let w = size.width as usize;
    for y in 0..size.height {
        let row = frame.row(y).expect("y < height");
        let h_row = &mut hp_px[y as usize * w..(y as usize + 1) * w];
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[3] == 0 {
                h_row[x] = 128;
            }
        }
    }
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

struct RefinePair<'a> {
    p: &'a GrayImage,
    n: &'a GrayImage,
    p_hp: Option<&'a GrayImage>,
    n_hp: Option<&'a GrayImage>,
    p_gray: &'a GrayImage,
    n_gray: &'a GrayImage,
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
    evaluate_full_res_coords(pair, expected, &coords, Size::new(min_ov_w, min_ov_h), None)
}

fn refine_full_res_around_seeds(
    pair: &RefinePair<'_>,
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
    evaluate_full_res_coords(pair, expected, &coords, min_ov, Some(bounds))
}

fn evaluate_full_res_coords(
    pair: &RefinePair<'_>,
    expected: Offset,
    coords: &[(i32, i32)],
    min_ov: Size,
    climb_bounds: Option<(i32, i32, i32, i32)>,
) -> Result<OffsetMatch> {
    let w = pair.p.size().width as i32;
    let h = pair.p.size().height as i32;
    let mut evaluated: Vec<(Offset, f64, bool, i64)> = Vec::with_capacity(coords.len());
    let mut best: Option<(Offset, f64, bool, i64)> = None;

    let eval_point = |dx: i32, dy: i32| -> Option<(Offset, f64, bool, i64)> {
        let ov = overlap_rect(w, h, dx, dy, min_ov.width as i32, min_ov.height as i32)?;
        let (score, has_contrast) = if ov.w >= 64 && ov.h >= 64 {
            trimmed_block_zncc(pair.p, pair.n, pair.p_gray, pair.n_gray, ov)
        } else {
            global_zncc_direct(pair.p, pair.n, ov)
        };
        Some((
            Offset::new(dx, dy),
            score,
            has_contrast,
            dist2(dx, dy, expected),
        ))
    };

    let is_better = |cand: &(Offset, f64, bool, i64), cur: &Option<(Offset, f64, bool, i64)>| {
        let sk = score_key(cand.1);
        match cur {
            None => true,
            Some((_, b_score, _, b_d2)) => {
                let bk = score_key(*b_score);
                sk > bk || (sk == bk && cand.3 < *b_d2)
            }
        }
    };

    for &(dx, dy) in coords {
        if let Some(cand) = eval_point(dx, dy) {
            evaluated.push(cand);
            if is_better(&cand, &best) {
                best = Some(cand);
            }
        }
    }

    if let Some((bx0, bx1, by0, by1)) = climb_bounds {
        for _ in 0..8 {
            let Some((cur_off, _, _, _)) = best else {
                break;
            };
            let mut improved = false;
            for ny in (cur_off.dy - 1).max(by0)..=(cur_off.dy + 1).min(by1) {
                for nx in (cur_off.dx - 1).max(bx0)..=(cur_off.dx + 1).min(bx1) {
                    let off = Offset::new(nx, ny);
                    if evaluated.iter().any(|c| c.0 == off) {
                        continue;
                    }
                    if let Some(cand) = eval_point(nx, ny) {
                        evaluated.push(cand);
                        if is_better(&cand, &best) {
                            best = Some(cand);
                            improved = true;
                        }
                    }
                }
            }
            if !improved {
                break;
            }
        }
    }

    Ok(match best {
        Some((offset, score, has_contrast, _)) => {
            let second_score = evaluated
                .iter()
                .filter(|(c_off, _, _, _)| {
                    (c_off.dx - offset.dx).abs() > 8 || (c_off.dy - offset.dy).abs() > 8
                })
                .map(|(_, s, _, _)| *s)
                .fold(f64::NEG_INFINITY, f64::max);
            let min_margin = if score < 0.72 { 0.12 } else { 0.08 };
            let distinct_peak =
                score >= 0.88 || second_score.is_infinite() || (score - second_score) >= min_margin;
            let score_at = |dx: i32, dy: i32| {
                evaluated
                    .iter()
                    .find(|(o, _, _, _)| o.dx == dx && o.dy == dy)
                    .map(|(_, s, _, _)| *s)
            };
            let boundary_clipped = score < 0.88
                && climb_bounds.is_some_and(|(bx0, bx1, by0, by1)| {
                    (offset.dx == bx0
                        && score_at(offset.dx + 1, offset.dy).is_some_and(|s| s < score - 1e-4))
                        || (offset.dx == bx1
                            && score_at(offset.dx - 1, offset.dy).is_some_and(|s| s < score - 1e-4))
                        || (offset.dy == by0
                            && score_at(offset.dx, offset.dy + 1).is_some_and(|s| s < score - 1e-4))
                        || (offset.dy == by1
                            && score_at(offset.dx, offset.dy - 1).is_some_and(|s| s < score - 1e-4))
                });
            let hp_aligned = match (pair.p_hp, pair.n_hp) {
                (Some(php), Some(nhp)) if has_contrast && score < 0.85 => overlap_rect(
                    w,
                    h,
                    offset.dx,
                    offset.dy,
                    min_ov.width as i32,
                    min_ov.height as i32,
                )
                .is_some_and(|ov| {
                    if ov.w >= 64 && ov.h >= 64 {
                        let (hp_score, hp_ok) =
                            trimmed_block_zncc(php, nhp, pair.p_gray, pair.n_gray, ov);
                        hp_ok && hp_score >= 0.25
                    } else {
                        true
                    }
                }),
                _ => true,
            };
            let score_f32 = score.clamp(-1.0, 1.0) as f32;
            OffsetMatch {
                offset,
                score: score_f32,
                confident: has_contrast
                    && distinct_peak
                    && !boundary_clipped
                    && hp_aligned
                    && score_f32 >= MIN_CONFIDENT_SCORE,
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
    let has_contrast =
        grayscale_textured >= (total_blocks / 6).max(2) && hp_active >= (total_blocks / 4).max(3);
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
