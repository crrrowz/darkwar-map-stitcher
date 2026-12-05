#![allow(dead_code)]

use mapstitch_core::{Frame, Size};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldKind {
    Plain,
    Periodic64,
    NearFlat,
}

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_range(&mut self, bound: u32) -> u32 {
        (self.next_u64() % bound as u64) as u32
    }

    fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }
}

/// Deterministic synthetic world image stored as tightly packed BGRA pixels.
pub struct SynthWorld {
    pub size: Size,
    pixels: Vec<u8>,
}

impl SynthWorld {
    pub fn new(seed: u64, size: Size, kind: WorldKind) -> Self {
        let w = size.width as usize;
        let h = size.height as usize;
        let mut pixels = vec![0u8; w * h * 4];
        let mut rng = Rng::new(seed);

        match kind {
            WorldKind::Plain => {
                fill_plain_terrain(&mut pixels, w, h, &mut rng);
                draw_shapes(&mut pixels, w, h, &mut rng, false);
            }
            WorldKind::Periodic64 => {
                let mut tile = vec![0u8; 64 * 64 * 4];
                fill_periodic_tile(&mut tile, &mut rng);
                for y in 0..h {
                    let ty = y & 63;
                    for x in 0..w {
                        let tx = x & 63;
                        let src = (ty * 64 + tx) * 4;
                        let dst = (y * w + x) * 4;
                        pixels[dst..dst + 4].copy_from_slice(&tile[src..src + 4]);
                    }
                }
            }
            WorldKind::NearFlat => {
                let base_b = 96u8.wrapping_add(rng.next_u8() & 15);
                let base_g = 110u8.wrapping_add(rng.next_u8() & 15);
                let base_r = 100u8.wrapping_add(rng.next_u8() & 15);
                for px in pixels.as_chunks_mut::<4>().0 {
                    let d = (rng.next_range(5) as i32) - 2;
                    px[0] = (base_b as i32 + d).clamp(0, 255) as u8;
                    px[1] = (base_g as i32 + d).clamp(0, 255) as u8;
                    px[2] = (base_r as i32 + d).clamp(0, 255) as u8;
                    px[3] = 255;
                }
            }
        }

        Self { size, pixels }
    }

    pub fn from_pixels(size: Size, pixels: Vec<u8>) -> Self {
        Self { size, pixels }
    }

    /// Returns the BGRA pixel at `(x, y)`, clamped to the world bounds.
    pub fn pixel(&self, x: i64, y: i64) -> [u8; 4] {
        let cx = x.clamp(0, self.size.width as i64 - 1) as usize;
        let cy = y.clamp(0, self.size.height as i64 - 1) as usize;
        let i = (cy * self.size.width as usize + cx) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// Cuts a `view_size` view at `(x, y)` with `extra_pad_bytes` of sentinel padding per row.
    pub fn cut_view(&self, x: u32, y: u32, view_size: Size, extra_pad_bytes: usize) -> Frame {
        assert!(
            x + view_size.width <= self.size.width && y + view_size.height <= self.size.height,
            "view ({x}, {y}, {}x{}) exceeds world {}x{}",
            view_size.width,
            view_size.height,
            self.size.width,
            self.size.height
        );

        let row_bytes = view_size.width as usize * Frame::BYTES_PER_PIXEL;
        let stride = row_bytes + extra_pad_bytes;
        let total = if view_size.height == 0 {
            0
        } else {
            stride * (view_size.height as usize - 1) + row_bytes
        };
        let mut out = vec![0xDE; total];
        // Vary sentinel bytes in padding so reading padding is clearly detectable.
        for (i, b) in out.iter_mut().enumerate() {
            *b = match i & 3 {
                0 => 0xDE,
                1 => 0xAD,
                2 => 0xBE,
                _ => 0xEF,
            };
        }

        let ww = self.size.width as usize;
        for ry in 0..view_size.height as usize {
            let src_start = ((y as usize + ry) * ww + x as usize) * 4;
            let dst_start = ry * stride;
            out[dst_start..dst_start + row_bytes]
                .copy_from_slice(&self.pixels[src_start..src_start + row_bytes]);
        }

        Frame::new(view_size, stride, out).expect("valid synthetic frame")
    }
}

/// Replaces approximately `fraction` (e.g. 0.05 = 5%) of `frame`'s pixels with random patches.
pub fn add_moving_patches(frame: &Frame, seed: u64, fraction: f32) -> Frame {
    let size = frame.size();
    let w = size.width as usize;
    let h = size.height as usize;
    let stride = frame.stride();
    let row_bytes = w * Frame::BYTES_PER_PIXEL;
    let total = if h == 0 {
        0
    } else {
        stride * (h - 1) + row_bytes
    };

    let mut out = vec![0xA5; total];
    for y in 0..size.height {
        let dst = y as usize * stride;
        out[dst..dst + row_bytes].copy_from_slice(frame.row(y).expect("row"));
    }

    let target_pixels = ((w * h) as f32 * fraction).round() as usize;
    let mut changed_mask = vec![false; w * h];
    let mut changed_count = 0usize;
    let mut rng = Rng::new(seed ^ 0x517C_C1B7_2722_0A95);

    while changed_count < target_pixels {
        let pw = (20 + rng.next_range(45)) as usize;
        let ph = (20 + rng.next_range(45)) as usize;
        let px = rng.next_range(size.width.saturating_sub(pw as u32).max(1)) as usize;
        let py = rng.next_range(size.height.saturating_sub(ph as u32).max(1)) as usize;
        let colour = [rng.next_u8(), rng.next_u8(), rng.next_u8(), 255];

        for dy in 0..ph.min(h - py) {
            let row_off = (py + dy) * stride;
            let mask_row = (py + dy) * w;
            for dx in 0..pw.min(w - px) {
                if changed_count >= target_pixels {
                    break;
                }
                let idx = mask_row + px + dx;
                let off = row_off + (px + dx) * 4;
                // Ensure the patch visibly differs from underlying terrain.
                let mut c = colour;
                c[0] = c[0].wrapping_add(((dx * 7 + dy * 13) & 0x3F) as u8);
                c[1] = c[1].wrapping_add(((dx * 11 + dy * 5) & 0x3F) as u8);
                if out[off..off + 4] == c {
                    c[0] = c[0].wrapping_add(64);
                }
                out[off..off + 4].copy_from_slice(&c);
                if !changed_mask[idx] {
                    changed_mask[idx] = true;
                    changed_count += 1;
                }
            }
        }
    }

    Frame::new(size, stride, out).expect("valid patched frame")
}

fn fill_plain_terrain(pixels: &mut [u8], w: usize, h: usize, rng: &mut Rng) {
    // Coarse 32x32 value-noise grid bilinearly interpolated + pixel grain.
    let gx = w.div_ceil(32) + 2;
    let gy = h.div_ceil(32) + 2;
    let mut grid = vec![[0i32; 3]; gx * gy];
    for cell in &mut grid {
        cell[0] = 45 + rng.next_range(120) as i32;
        cell[1] = 60 + rng.next_range(130) as i32;
        cell[2] = 50 + rng.next_range(120) as i32;
    }

    for y in 0..h {
        let cy = y >> 5;
        let fy = (y & 31) as i32;
        for x in 0..w {
            let cx = x >> 5;
            let fx = (x & 31) as i32;

            let c00 = grid[cy * gx + cx];
            let c10 = grid[cy * gx + cx + 1];
            let c01 = grid[(cy + 1) * gx + cx];
            let c11 = grid[(cy + 1) * gx + cx + 1];

            let grain = (rng.next_range(29) as i32) - 14;
            let dst = (y * w + x) * 4;
            for ch in 0..3 {
                let top = c00[ch] * (32 - fx) + c10[ch] * fx;
                let bot = c01[ch] * (32 - fx) + c11[ch] * fx;
                let val = ((top * (32 - fy) + bot * fy) >> 10) + grain;
                pixels[dst + ch] = val.clamp(0, 255) as u8;
            }
            pixels[dst + 3] = 255;
        }
    }
}

fn fill_periodic_tile(tile: &mut [u8], rng: &mut Rng) {
    // 64x64 grass-like repeating tile with blades, tufts, and seeded micro-texture.
    for y in 0..64usize {
        for x in 0..64usize {
            let n = (rng.next_range(21) as i32) - 10;
            let wave = (((x * 3 + y * 5) % 64) as i32 - 32).abs() / 2;
            let dst = (y * 64 + x) * 4;
            tile[dst] = (48 + wave + n).clamp(0, 255) as u8;
            tile[dst + 1] = (105 + wave * 2 + n).clamp(0, 255) as u8;
            tile[dst + 2] = (55 + wave + n).clamp(0, 255) as u8;
            tile[dst + 3] = 255;
        }
    }
    draw_shapes(tile, 64, 64, rng, true);
}

fn draw_shapes(pixels: &mut [u8], w: usize, h: usize, rng: &mut Rng, wrap: bool) {
    let scale = ((w * h) / (256 * 256)).max(1);
    let num_rects = 12 * scale;
    let num_lines = 16 * scale;
    let num_dots = 40 * scale;

    for _ in 0..num_rects {
        let rw = (8 + rng.next_range(48)).min(w as u32) as usize;
        let rh = (8 + rng.next_range(48)).min(h as u32) as usize;
        let rx = rng.next_range(w as u32) as usize;
        let ry = rng.next_range(h as u32) as usize;
        let fill = [rng.next_u8(), rng.next_u8(), rng.next_u8(), 255];
        let border = [255 - fill[0], 255 - fill[1], 255 - fill[2], 255];

        for dy in 0..rh {
            for dx in 0..rw {
                let px = rx + dx;
                let py = ry + dy;
                let (x, y) = if wrap {
                    (px % w, py % h)
                } else if px < w && py < h {
                    (px, py)
                } else {
                    continue;
                };
                let c = if dx < 2 || dy < 2 || dx + 2 >= rw || dy + 2 >= rh {
                    border
                } else {
                    fill
                };
                let dst = (y * w + x) * 4;
                pixels[dst..dst + 4].copy_from_slice(&c);
            }
        }
    }

    for _ in 0..num_lines {
        let mut x0 = rng.next_range(w as u32) as i32;
        let mut y0 = rng.next_range(h as u32) as i32;
        let x1 = rng.next_range(w as u32) as i32;
        let y1 = rng.next_range(h as u32) as i32;
        let c = [rng.next_u8(), rng.next_u8(), rng.next_u8(), 255];

        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        for _ in 0..(w + h) {
            for oy in 0..=1 {
                for ox in 0..=1 {
                    let px = x0 + ox;
                    let py = y0 + oy;
                    let (ux, uy) = if wrap {
                        (
                            px.rem_euclid(w as i32) as usize,
                            py.rem_euclid(h as i32) as usize,
                        )
                    } else if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                        (px as usize, py as usize)
                    } else {
                        continue;
                    };
                    let dst = (uy * w + ux) * 4;
                    pixels[dst..dst + 4].copy_from_slice(&c);
                }
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    for _ in 0..num_dots {
        let cx = rng.next_range(w as u32) as i32;
        let cy = rng.next_range(h as u32) as i32;
        let r = (2 + rng.next_range(5)) as i32;
        let c = [rng.next_u8(), rng.next_u8(), rng.next_u8(), 255];
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    let px = cx + dx;
                    let py = cy + dy;
                    let (ux, uy) = if wrap {
                        (
                            px.rem_euclid(w as i32) as usize,
                            py.rem_euclid(h as i32) as usize,
                        )
                    } else if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                        (px as usize, py as usize)
                    } else {
                        continue;
                    };
                    let dst = (uy * w + ux) * 4;
                    pixels[dst..dst + 4].copy_from_slice(&c);
                }
            }
        }
    }
}
