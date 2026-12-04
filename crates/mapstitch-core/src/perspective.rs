use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::Size;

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
}
