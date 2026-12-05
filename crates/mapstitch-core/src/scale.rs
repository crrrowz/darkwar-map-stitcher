//! Pure zoom/scale verification comparing a fresh frame against a survey reference frame.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::{Frame, GrayImage};
use crate::geometry::Size;

/// Minimum correlation score required before trusting a scale comparison (otherwise `Inconclusive`).
const MIN_SCALE_MATCH_SCORE: f32 = 0.40;

/// Minimum score advantage over `1.00` required for `0.97` or `1.03` to flag a zoom change.
const ZOOM_SCORE_MARGIN: f32 = 0.015;

/// Outcome of [`check_scale`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScaleStatus {
    Ok,
    ZoomChanged,
    Inconclusive,
}

/// Result of comparing a fresh frame at scale `1.00` vs `0.97` and `1.03` against a reference frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScaleCheck {
    pub status: ScaleStatus,
    pub score_0_97: f32,
    pub score_1_00: f32,
    pub score_1_03: f32,
}

/// Compares `fresh` against `reference` at scales `0.97`, `1.00`, and `1.03`.
pub fn check_scale(reference: &Frame, fresh: &Frame) -> Result<ScaleCheck> {
    if reference.size().is_empty() || fresh.size().is_empty() {
        return Err(Error::Invalid(
            "scale check frames must not be empty".into(),
        ));
    }

    let ref_full = reference.to_grayscale();
    let fresh_full = fresh.to_grayscale();

    let (ref_gray, fresh_gray) = if ref_full.size().width >= 256 && ref_full.size().height >= 256 {
        (ref_full.downscale(2)?, fresh_full.downscale(2)?)
    } else {
        (ref_full, fresh_full)
    };

    let common = Size::new(
        ref_gray.size().width.min(fresh_gray.size().width),
        ref_gray.size().height.min(fresh_gray.size().height),
    );
    if common.width < 32 || common.height < 32 {
        return Err(Error::Invalid("frames too small for scale check".into()));
    }

    let ref_crop = center_crop_gray(&ref_gray, common)?;
    let fresh_crop = center_crop_gray(&fresh_gray, common)?;

    let score_0_97 = best_scaled_zncc(&ref_crop, &fresh_crop, 0.97);
    let score_1_00 = best_scaled_zncc(&ref_crop, &fresh_crop, 1.00);
    let score_1_03 = best_scaled_zncc(&ref_crop, &fresh_crop, 1.03);

    let best_off_scale = score_0_97.max(score_1_03);
    let best_overall = score_1_00.max(best_off_scale);

    let status = if best_overall < MIN_SCALE_MATCH_SCORE {
        ScaleStatus::Inconclusive
    } else if best_off_scale > score_1_00 + ZOOM_SCORE_MARGIN {
        ScaleStatus::ZoomChanged
    } else {
        ScaleStatus::Ok
    };

    Ok(ScaleCheck {
        status,
        score_0_97,
        score_1_00,
        score_1_03,
    })
}

fn center_crop_gray(img: &GrayImage, target: Size) -> Result<GrayImage> {
    if img.size() == target {
        return Ok(img.clone());
    }
    let ox = (img.size().width - target.width) as usize / 2;
    let oy = (img.size().height - target.height) as usize / 2;
    let tw = target.width as usize;
    let th = target.height as usize;
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        let row = img.row((oy + y) as u32).expect("within height");
        out.extend_from_slice(&row[ox..ox + tw]);
    }
    GrayImage::new(target, out)
}

fn rescale_gray_around_center(img: &GrayImage, scale: f32) -> GrayImage {
    if (scale - 1.0).abs() < 1e-6 {
        return img.clone();
    }
    let size = img.size();
    let w = size.width as usize;
    let h = size.height as usize;
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let px = img.pixels();
    let mut out = vec![0u8; w * h];

    for y in 0..h {
        let sy = (cy + (y as f32 - cy) / scale).clamp(0.0, (h - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(h - 1);
        let fy = sy - y0 as f32;
        let r0 = y0 * w;
        let r1 = y1 * w;
        for x in 0..w {
            let sx = (cx + (x as f32 - cx) / scale).clamp(0.0, (w - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(w - 1);
            let fx = sx - x0 as f32;

            let p00 = px[r0 + x0] as f32;
            let p10 = px[r0 + x1] as f32;
            let p01 = px[r1 + x0] as f32;
            let p11 = px[r1 + x1] as f32;
            let top = p00 + (p10 - p00) * fx;
            let bot = p01 + (p11 - p01) * fx;
            out[y * w + x] = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
        }
    }
    GrayImage::new(size, out).expect("same dimensions")
}

fn best_scaled_zncc(ref_img: &GrayImage, fresh_img: &GrayImage, scale: f32) -> f32 {
    let scaled = rescale_gray_around_center(fresh_img, scale);
    let w = ref_img.size().width as i32;
    let h = ref_img.size().height as i32;

    // Coarse-to-fine translation search within +/-16% of frame size (handles small pan drift).
    let max_shift_x = (w / 6).clamp(6, 48);
    let max_shift_y = (h / 6).clamp(6, 48);

    let (coarse_dx, coarse_dy) = if w >= 64 && h >= 64 {
        let r2 = ref_img.downscale(2).expect("downscale ref");
        let s2 = scaled.downscale(2).expect("downscale scaled");
        let (dx2, dy2, _) = search_zncc(&r2, &s2, max_shift_x / 2, max_shift_y / 2, 0, 0);
        (dx2 * 2, dy2 * 2)
    } else {
        (0, 0)
    };

    let (_, _, best) = search_zncc(ref_img, &scaled, 3, 3, coarse_dx, coarse_dy);
    best
}

fn search_zncc(
    ref_img: &GrayImage,
    cand_img: &GrayImage,
    radius_x: i32,
    radius_y: i32,
    center_dx: i32,
    center_dy: i32,
) -> (i32, i32, f32) {
    let w = ref_img.size().width as i32;
    let h = ref_img.size().height as i32;
    // Use central 82% of reference so 3% rescale borders stay inside bounds.
    let margin_x = (w / 11).max(2);
    let margin_y = (h / 11).max(2);
    let tpl_w = (w - margin_x * 2).max(8) as usize;
    let tpl_h = (h - margin_y * 2).max(8) as usize;

    let mut best_score = -1.0f32;
    let mut best_dx = center_dx;
    let mut best_dy = center_dy;

    for dy in (center_dy - radius_y)..=(center_dy + radius_y) {
        let cy0 = margin_y + dy;
        if cy0 < 0 || cy0 + tpl_h as i32 > h {
            continue;
        }
        for dx in (center_dx - radius_x)..=(center_dx + radius_x) {
            let cx0 = margin_x + dx;
            if cx0 < 0 || cx0 + tpl_w as i32 > w {
                continue;
            }
            let s = patch_zncc_gray(
                ref_img,
                cand_img,
                margin_x as usize,
                margin_y as usize,
                cx0 as usize,
                cy0 as usize,
                tpl_w,
                tpl_h,
            );
            if s > best_score {
                best_score = s;
                best_dx = dx;
                best_dy = dy;
            }
        }
    }
    (best_dx, best_dy, best_score)
}

#[allow(clippy::too_many_arguments)]
fn patch_zncc_gray(
    a: &GrayImage,
    b: &GrayImage,
    ax0: usize,
    ay0: usize,
    bx0: usize,
    by0: usize,
    w: usize,
    h: usize,
) -> f32 {
    let aw = a.size().width as usize;
    let bw = b.size().width as usize;
    let ap = a.pixels();
    let bp = b.pixels();

    let mut sum_a = 0f64;
    let mut sum_b = 0f64;
    let mut sum_aa = 0f64;
    let mut sum_bb = 0f64;
    let mut sum_ab = 0f64;
    let n = (w * h) as f64;

    for y in 0..h {
        let arow = &ap[(ay0 + y) * aw + ax0..(ay0 + y) * aw + ax0 + w];
        let brow = &bp[(by0 + y) * bw + bx0..(by0 + y) * bw + bx0 + w];
        for i in 0..w {
            let va = arow[i] as f64;
            let vb = brow[i] as f64;
            sum_a += va;
            sum_b += vb;
            sum_aa += va * va;
            sum_bb += vb * vb;
            sum_ab += va * vb;
        }
    }

    let var_a = sum_aa - (sum_a * sum_a) / n;
    let var_b = sum_bb - (sum_b * sum_b) / n;
    if var_a <= 1e-6 || var_b <= 1e-6 {
        return 0.0;
    }
    let cov = sum_ab - (sum_a * sum_b) / n;
    (cov / (var_a * var_b).sqrt()).clamp(-1.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_frames() {
        let ok = Frame::new(Size::new(64, 64), 64 * 4, vec![128; 64 * 64 * 4]).unwrap();
        let empty = Frame::new(Size::new(0, 64), 0, vec![]).unwrap();
        assert!(matches!(check_scale(&empty, &ok), Err(Error::Invalid(_))));
        assert!(matches!(check_scale(&ok, &empty), Err(Error::Invalid(_))));
    }
}
