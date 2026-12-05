use crate::error::{Error, Result};
use crate::geometry::Size;

/// One captured image, 4 bytes per pixel (BGRA, as Windows capture delivers it).
///
/// Rows may be padded: always step rows by `stride`, never by `width * 4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    size: Size,
    stride: usize,
    pixels: Vec<u8>,
}

impl Frame {
    pub const BYTES_PER_PIXEL: usize = 4;

    /// Checks that `stride` holds a full row and `pixels` holds every row.
    pub fn new(size: Size, stride: usize, pixels: Vec<u8>) -> Result<Self> {
        let row = size.width as usize * Self::BYTES_PER_PIXEL;
        if stride < row {
            return Err(Error::Invalid(format!("stride {stride} < row bytes {row}")));
        }
        let needed = match size.height {
            0 => 0,
            h => stride * (h as usize - 1) + row,
        };
        if pixels.len() < needed {
            return Err(Error::Invalid(format!(
                "frame needs {needed} bytes, got {}",
                pixels.len()
            )));
        }
        Ok(Self {
            size,
            stride,
            pixels,
        })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn stride(&self) -> usize {
        self.stride
    }

    /// The pixel bytes of row `y` without padding, or `None` past the last row.
    pub fn row(&self, y: u32) -> Option<&[u8]> {
        if y >= self.size.height {
            return None;
        }
        let start = y as usize * self.stride;
        Some(&self.pixels[start..start + self.size.width as usize * Self::BYTES_PER_PIXEL])
    }

    /// Converts this BGRA frame to tightly packed 8-bit grayscale, ignoring row padding.
    pub fn to_grayscale(&self) -> GrayImage {
        let w = self.size.width as usize;
        let h = self.size.height as usize;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..self.size.height {
            let row = self.row(y).expect("y < height");
            for px in row.as_chunks::<{ Self::BYTES_PER_PIXEL }>().0 {
                let b = px[0] as u32;
                let g = px[1] as u32;
                let r = px[2] as u32;
                pixels.push(((29 * b + 150 * g + 77 * r + 128) >> 8) as u8);
            }
        }
        GrayImage {
            size: self.size,
            pixels,
        }
    }

    /// Downscales this BGRA frame by an integer `factor` using a box average, ignoring row padding.
    pub fn downscale(&self, factor: u32) -> Result<Frame> {
        let (out_w, out_h) = checked_downscale_dims(self.size, factor)?;
        let f = factor as usize;
        let ow = out_w as usize;
        let oh = out_h as usize;
        let out_stride = ow * Self::BYTES_PER_PIXEL;
        let mut out = Vec::with_capacity(out_stride * oh);

        if factor == 1 {
            for y in 0..out_h {
                out.extend_from_slice(self.row(y).expect("y < height"));
            }
            return Frame::new(Size::new(out_w, out_h), out_stride, out);
        }

        let area = (f * f) as u32;
        let half = area / 2;
        let mut sums = vec![[0u32; 4]; ow];

        for oy in 0..oh {
            sums.fill([0u32; 4]);
            for dy in 0..f {
                let row = self.row((oy * f + dy) as u32).expect("within height");
                for (ox, acc) in sums.iter_mut().enumerate() {
                    let block = &row[ox * f * 4..(ox + 1) * f * 4];
                    for px in block.as_chunks::<4>().0 {
                        acc[0] += px[0] as u32;
                        acc[1] += px[1] as u32;
                        acc[2] += px[2] as u32;
                        acc[3] += px[3] as u32;
                    }
                }
            }
            for acc in &sums {
                for ch in acc {
                    out.push(((ch + half) / area) as u8);
                }
            }
        }

        Frame::new(Size::new(out_w, out_h), out_stride, out)
    }
}

fn checked_downscale_dims(size: Size, factor: u32) -> Result<(u32, u32)> {
    if factor == 0 {
        return Err(Error::Invalid("downscale factor must be >= 1".into()));
    }
    let out_w = size.width / factor;
    let out_h = size.height / factor;
    if out_w == 0 || out_h == 0 {
        return Err(Error::Invalid(format!(
            "image {}x{} is too small to downscale by {factor}",
            size.width, size.height
        )));
    }
    Ok((out_w, out_h))
}

/// Single-channel 8-bit grayscale image, tightly packed row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrayImage {
    size: Size,
    pixels: Vec<u8>,
}

impl GrayImage {
    pub fn new(size: Size, pixels: Vec<u8>) -> Result<Self> {
        let needed = size.area() as usize;
        if pixels.len() < needed {
            return Err(Error::Invalid(format!(
                "gray image needs {needed} bytes, got {}",
                pixels.len()
            )));
        }
        Ok(Self { size, pixels })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn row(&self, y: u32) -> Option<&[u8]> {
        if y >= self.size.height {
            return None;
        }
        let w = self.size.width as usize;
        let start = y as usize * w;
        Some(&self.pixels[start..start + w])
    }

    /// Downscales this grayscale image by an integer `factor` using a box average.
    pub fn downscale(&self, factor: u32) -> Result<Self> {
        let (out_w, out_h) = checked_downscale_dims(self.size, factor)?;
        if factor == 1 {
            return Ok(self.clone());
        }
        let f = factor as usize;
        let ow = out_w as usize;
        let oh = out_h as usize;
        let area = (f * f) as u32;
        let half = area / 2;
        let mut out = Vec::with_capacity(ow * oh);
        let mut sums = vec![0u32; ow];

        for oy in 0..oh {
            sums.fill(0);
            for dy in 0..f {
                let row = self.row((oy * f + dy) as u32).expect("within height");
                for (ox, acc) in sums.iter_mut().enumerate() {
                    let block = &row[ox * f..(ox + 1) * f];
                    *acc += block.iter().map(|&p| p as u32).sum::<u32>();
                }
            }
            for &sum in &sums {
                out.push(((sum + half) / area) as u8);
            }
        }

        Ok(Self {
            size: Size::new(out_w, out_h),
            pixels: out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_frame(size: Size, stride: usize, bgra: [u8; 4], pad_byte: u8) -> Frame {
        let row_bytes = size.width as usize * Frame::BYTES_PER_PIXEL;
        let total = if size.height == 0 {
            0
        } else {
            stride * (size.height as usize - 1) + row_bytes
        };
        let mut pixels = vec![pad_byte; total];
        for y in 0..size.height as usize {
            let start = y * stride;
            for x in 0..size.width as usize {
                let off = start + x * 4;
                pixels[off..off + 4].copy_from_slice(&bgra);
            }
        }
        Frame::new(size, stride, pixels).expect("valid solid frame")
    }

    #[test]
    fn rows_skip_padding() {
        // 2x2 pixels, stride 12 (4 bytes of padding per row).
        let mut px = vec![0u8; 12 + 8];
        px[12] = 7; // first byte of row 1
        let f = Frame::new(Size::new(2, 2), 12, px).expect("valid frame");
        assert_eq!(f.row(0).map(<[u8]>::len), Some(8));
        assert_eq!(f.row(1).map(|r| r[0]), Some(7));
        assert_eq!(f.row(2), None);
    }

    #[test]
    fn rejects_short_stride_and_short_buffer() {
        assert!(matches!(
            Frame::new(Size::new(2, 1), 7, vec![0; 8]),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            Frame::new(Size::new(2, 2), 8, vec![0; 15]),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn to_grayscale_ignores_padding_bytes() {
        let size = Size::new(4, 3);
        let tight = make_solid_frame(size, 16, [10, 20, 30, 255], 0);
        let mut padded_px = make_solid_frame(size, 28, [10, 20, 30, 255], 0xFF)
            .pixels
            .clone();
        // Mix garbage values in padding region of rows 0 and 1.
        padded_px[16] = 0xAA;
        padded_px[27] = 0x55;
        padded_px[28 + 16] = 0x01;
        let padded = Frame::new(size, 28, padded_px).expect("valid padded frame");

        let g_tight = tight.to_grayscale();
        let g_padded = padded.to_grayscale();
        assert_eq!(g_padded.size(), size);
        assert_eq!(g_padded, g_tight);
        let first = g_padded.pixels()[0];
        assert!(g_padded.pixels().iter().all(|&v| v == first));
    }

    #[test]
    fn downscale_ignores_padding_bytes() {
        let size = Size::new(8, 4);
        let tight = make_solid_frame(size, 32, [40, 80, 120, 255], 0);
        let padded = make_solid_frame(size, 48, [40, 80, 120, 255], 0xFF);

        let d_tight = tight.downscale(4).expect("downscale tight");
        let d_padded = padded.downscale(4).expect("downscale padded");
        assert_eq!(d_padded.size(), Size::new(2, 1));
        assert_eq!(d_padded, d_tight);
        assert_eq!(
            d_padded.row(0).expect("row 0"),
            &[40, 80, 120, 255, 40, 80, 120, 255]
        );
    }

    #[test]
    fn downscale_1600x800_by_4_gives_400x200() {
        let size = Size::new(1600, 800);
        let stride = 1600 * 4 + 32;
        let frame = make_solid_frame(size, stride, [60, 120, 180, 255], 0xFF);

        let small = frame.downscale(4).expect("downscale 1600x800");
        assert_eq!(small.size(), Size::new(400, 200));

        let gray = frame.to_grayscale();
        assert_eq!(gray.size(), size);
        let small_gray = gray.downscale(4).expect("downscale gray 1600x800");
        assert_eq!(small_gray.size(), Size::new(400, 200));
        let expected_luma = gray.pixels()[0];
        assert!(small_gray.pixels().iter().all(|&v| v == expected_luma));
    }

    #[test]
    fn uniform_colour_stays_one_value() {
        for bgra in [[0, 0, 0, 255], [255, 255, 255, 255], [37, 149, 211, 255]] {
            let f = make_solid_frame(Size::new(12, 8), 64, bgra, 0xCC);
            let gray = f.to_grayscale();
            let v = gray.pixels()[0];
            assert!(gray.pixels().iter().all(|&p| p == v));

            let gray_small = gray.downscale(4).expect("gray downscale");
            assert!(gray_small.pixels().iter().all(|&p| p == v));

            let f_small = f.downscale(4).expect("frame downscale");
            for y in 0..f_small.size().height {
                let row = f_small.row(y).expect("row");
                for px in row.as_chunks::<4>().0 {
                    assert_eq!(px, &bgra);
                }
            }
        }
    }

    #[test]
    fn downscale_rejects_invalid_factor() {
        let f = make_solid_frame(Size::new(4, 4), 16, [1, 2, 3, 255], 0);
        assert!(matches!(f.downscale(0), Err(Error::Invalid(_))));
        assert!(matches!(f.downscale(8), Err(Error::Invalid(_))));

        let g = f.to_grayscale();
        assert!(matches!(g.downscale(0), Err(Error::Invalid(_))));
        assert!(matches!(g.downscale(8), Err(Error::Invalid(_))));
    }
}
