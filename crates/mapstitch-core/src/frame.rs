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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
