//! Minimal 24- and 32-bit uncompressed BMP encoder and decoder.

use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::Size;

/// Encodes `frame` (BGRA, top-down) into a bottom-up Windows BMP byte buffer: 24-bit when every
/// pixel is opaque, 32-bit with alpha when any pixel is transparent (rectified corners, masked
/// game banners), so transparency survives the trip to disk.
///
/// Source row padding bytes are never read or copied.
pub fn encode_bmp(frame: &Frame) -> Vec<u8> {
    const FILE_HEADER_SIZE: usize = 14;
    const INFO_HEADER_SIZE: usize = 40;
    const HEADER_SIZE: usize = FILE_HEADER_SIZE + INFO_HEADER_SIZE;

    let size = frame.size();
    let w = size.width as usize;
    let h = size.height as usize;
    let has_alpha = (0..size.height).any(|y| {
        frame.row(y).expect("y < height")[..w * Frame::BYTES_PER_PIXEL]
            .as_chunks::<{ Frame::BYTES_PER_PIXEL }>()
            .0
            .iter()
            .any(|px| px[3] != 255)
    });
    let bytes_per_px = if has_alpha { 4 } else { 3 };
    let unpadded_row = w * bytes_per_px;
    let row_stride = (unpadded_row + 3) & !3;
    let pad_bytes = row_stride - unpadded_row;
    let image_size = row_stride * h;
    let file_size = HEADER_SIZE + image_size;

    let mut out = Vec::with_capacity(file_size);

    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(HEADER_SIZE as u32).to_le_bytes());

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&(INFO_HEADER_SIZE as u32).to_le_bytes());
    out.extend_from_slice(&(size.width as i32).to_le_bytes());
    out.extend_from_slice(&(size.height as i32).to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&(bytes_per_px as u16 * 8).to_le_bytes()); // bits per pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB (uncompressed)
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes()); // x pixels per meter
    out.extend_from_slice(&0i32.to_le_bytes()); // y pixels per meter
    out.extend_from_slice(&0u32.to_le_bytes()); // colors used
    out.extend_from_slice(&0u32.to_le_bytes()); // important colors

    let row_pad = [0u8; 3];
    for y in (0..size.height).rev() {
        let row = frame.row(y).expect("y < height");
        for px in row.as_chunks::<{ Frame::BYTES_PER_PIXEL }>().0 {
            out.extend_from_slice(&px[..bytes_per_px]);
        }
        if pad_bytes > 0 {
            out.extend_from_slice(&row_pad[..pad_bytes]);
        }
    }

    out
}

/// Decodes an uncompressed 24- or 32-bit Windows BMP (bottom-up or top-down) into a BGRA [`Frame`].
pub fn decode_bmp(bytes: &[u8]) -> Result<Frame> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err(Error::Invalid("not a valid BMP file".into()));
    }
    let pixel_offset = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    let dib_size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    if dib_size < 40 {
        return Err(Error::Invalid("unsupported BMP DIB header".into()));
    }
    if pixel_offset < 14usize.saturating_add(dib_size as usize) {
        return Err(Error::Invalid("BMP pixel offset overlaps header".into()));
    }
    let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let height = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
    let planes = u16::from_le_bytes([bytes[26], bytes[27]]);
    let bpp = u16::from_le_bytes([bytes[28], bytes[29]]);
    let compression = u32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]);

    if planes != 1 {
        return Err(Error::Invalid(format!("invalid BMP planes: {planes}")));
    }
    if width <= 0 || height == 0 || height == i32::MIN {
        return Err(Error::Invalid("invalid BMP dimensions".into()));
    }
    if compression != 0 || (bpp != 24 && bpp != 32) {
        return Err(Error::Invalid(format!(
            "unsupported BMP format: bpp={bpp}, compression={compression}"
        )));
    }

    let w = width as u32;
    let h = height.unsigned_abs();
    let top_down = height < 0;
    let bytes_per_px = (bpp / 8) as usize;
    let src_stride = (w as usize)
        .checked_mul(bytes_per_px)
        .and_then(|n| n.checked_add(3))
        .map(|n| n & !3)
        .ok_or_else(|| Error::Invalid("BMP row stride overflow".into()))?;
    let needed = src_stride
        .checked_mul(h as usize)
        .and_then(|n| pixel_offset.checked_add(n))
        .ok_or_else(|| Error::Invalid("BMP size overflow".into()))?;
    if bytes.len() < needed {
        return Err(Error::Invalid("truncated BMP pixel data".into()));
    }

    let dst_stride = w as usize * Frame::BYTES_PER_PIXEL;
    let mut out = vec![0u8; dst_stride * h as usize];
    for y in 0..h {
        let src_y = if top_down { y } else { h - 1 - y };
        let src_row = &bytes[pixel_offset + src_y as usize * src_stride..];
        let dst_row = &mut out[y as usize * dst_stride..];
        for x in 0..w as usize {
            let s = x * bytes_per_px;
            let d = x * 4;
            dst_row[d] = src_row[s];
            dst_row[d + 1] = src_row[s + 1];
            dst_row[d + 2] = src_row[s + 2];
            dst_row[d + 3] = if bytes_per_px == 4 {
                src_row[s + 3]
            } else {
                255
            };
        }
    }

    Frame::new(Size::new(w, h), dst_stride, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;

    #[test]
    fn transparent_pixels_survive_encode_and_decode() {
        let mut px = vec![200u8; 5 * 3 * 4];
        px[3] = 0; // first pixel transparent
        let frame = Frame::new(Size::new(5, 3), 5 * 4, px).unwrap();
        let bmp = encode_bmp(&frame);
        assert_eq!(u16_le(&bmp[28..30]), 32);
        let back = decode_bmp(&bmp).unwrap();
        assert_eq!(back.row(0).unwrap()[3], 0);
        assert_eq!(back.row(0).unwrap()[7], 200);
        assert_eq!(back.row(2).unwrap()[..4], [200, 200, 200, 200]);
    }

    fn u16_le(bytes: &[u8]) -> u16 {
        u16::from_le_bytes([bytes[0], bytes[1]])
    }

    fn u32_le(bytes: &[u8]) -> u32 {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    fn i32_le(bytes: &[u8]) -> i32 {
        i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    #[test]
    fn header_and_length_for_3x2_and_padded_stride() {
        // 3x2 frame with padded stride 20 (8 bytes of sentinel padding per row).
        let mut px = vec![0xEEu8; 20 + 12];
        // Row 0: 3 pixels
        px[0..12].copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255]);
        // Row 1: 3 pixels
        px[20..32].copy_from_slice(&[10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255]);

        let frame = Frame::new(Size::new(3, 2), 20, px).expect("valid frame");
        let bmp = encode_bmp(&frame);

        // 24-bit BMP row stride for width 3 = 12 bytes (9 data + 3 zero padding); 2 rows = 24 bytes.
        assert_eq!(bmp.len(), 54 + 24);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(u32_le(&bmp[2..6]), 78); // total file size
        assert_eq!(u32_le(&bmp[10..14]), 54); // pixel data offset
        assert_eq!(u32_le(&bmp[14..18]), 40); // BITMAPINFOHEADER size
        assert_eq!(i32_le(&bmp[18..22]), 3); // width
        assert_eq!(i32_le(&bmp[22..26]), 2); // positive height = bottom-up
        assert_eq!(u16_le(&bmp[26..28]), 1); // planes
        assert_eq!(u16_le(&bmp[28..30]), 24); // bpp
        assert_eq!(u32_le(&bmp[30..34]), 0); // BI_RGB
        assert_eq!(u32_le(&bmp[34..38]), 24); // image size

        // Source padding bytes (0xEE) must never appear in the BMP output.
        assert!(!bmp.contains(&0xEE));
    }

    #[test]
    fn pixel_bytes_of_2x2_are_bottom_up_bgr() {
        // Row 0 (top): (1,2,3), (4,5,6); Row 1 (bottom): (11,12,13), (14,15,16)
        // Stride = 16 (8 bytes of 0xAA padding per row).
        let mut px = vec![0xAAu8; 16 + 8];
        px[0..8].copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
        px[16..24].copy_from_slice(&[11, 12, 13, 255, 14, 15, 16, 255]);

        let frame = Frame::new(Size::new(2, 2), 16, px).expect("valid frame");
        let bmp = encode_bmp(&frame);

        // Width 2 * 3 = 6 bytes -> padded to 8 bytes per row; total = 54 + 16 = 70.
        assert_eq!(bmp.len(), 70);
        // First BMP row = bottom row (source row 1), zero-padded to 8 bytes.
        assert_eq!(&bmp[54..62], &[11, 12, 13, 14, 15, 16, 0, 0]);
        // Second BMP row = top row (source row 0), zero-padded to 8 bytes.
        assert_eq!(&bmp[62..70], &[1, 2, 3, 4, 5, 6, 0, 0]);
    }

    #[test]
    fn round_trip_odd_widths_and_padded_stride() {
        for (w, h, extra_pad) in [(1u32, 1u32, 4usize), (3, 2, 8), (5, 3, 12)] {
            let row_bytes = w as usize * Frame::BYTES_PER_PIXEL;
            let stride = row_bytes + extra_pad;
            let mut px = vec![0xDDu8; stride * h as usize];
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let off = y * stride + x * 4;
                    px[off] = ((x * 37 + y * 13) & 0xFF) as u8;
                    px[off + 1] = ((x * 19 + y * 53) & 0xFF) as u8;
                    px[off + 2] = ((x * 71 + y * 29) & 0xFF) as u8;
                    px[off + 3] = 255;
                }
            }
            let src = Frame::new(Size::new(w, h), stride, px).expect("valid source frame");
            let bmp = encode_bmp(&src);
            let decoded = decode_bmp(&bmp).expect("decode round-trip");
            assert_eq!(decoded.size(), Size::new(w, h));
            for y in 0..h {
                assert_eq!(decoded.row(y), src.row(y));
            }
        }
    }

    #[test]
    fn decodes_32bit_top_down_and_bottom_up() {
        let make_32bit = |top_down: bool| -> Vec<u8> {
            let mut out = vec![0u8; 54 + 16];
            out[0..2].copy_from_slice(b"BM");
            out[2..6].copy_from_slice(&(70u32).to_le_bytes());
            out[10..14].copy_from_slice(&(54u32).to_le_bytes());
            out[14..18].copy_from_slice(&(40u32).to_le_bytes());
            out[18..22].copy_from_slice(&(2i32).to_le_bytes());
            let h: i32 = if top_down { -2 } else { 2 };
            out[22..26].copy_from_slice(&h.to_le_bytes());
            out[26..28].copy_from_slice(&(1u16).to_le_bytes());
            out[28..30].copy_from_slice(&(32u16).to_le_bytes());
            out[34..38].copy_from_slice(&(16u32).to_le_bytes());
            // First row in file: pixels (1,2,3,4), (5,6,7,8)
            out[54..62].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
            // Second row in file: pixels (11,12,13,14), (15,16,17,18)
            out[62..70].copy_from_slice(&[11, 12, 13, 14, 15, 16, 17, 18]);
            out
        };

        let top = decode_bmp(&make_32bit(true)).expect("32-bit top-down");
        assert_eq!(top.row(0).unwrap(), &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(top.row(1).unwrap(), &[11, 12, 13, 14, 15, 16, 17, 18]);

        let bot = decode_bmp(&make_32bit(false)).expect("32-bit bottom-up");
        assert_eq!(bot.row(0).unwrap(), &[11, 12, 13, 14, 15, 16, 17, 18]);
        assert_eq!(bot.row(1).unwrap(), &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn rejects_invalid_truncated_wrong_magic_or_compressed_bmp() {
        assert!(matches!(decode_bmp(&[]), Err(Error::Invalid(_))));
        assert!(matches!(decode_bmp(&[0u8; 53]), Err(Error::Invalid(_))));

        let frame = Frame::new(Size::new(2, 2), 8, vec![255; 16]).unwrap();
        let valid = encode_bmp(&frame);

        // Wrong magic
        let mut bad_magic = valid.clone();
        bad_magic[0] = b'P';
        assert!(matches!(decode_bmp(&bad_magic), Err(Error::Invalid(_))));

        // Truncated pixel buffer
        assert!(matches!(
            decode_bmp(&valid[..valid.len() - 1]),
            Err(Error::Invalid(_))
        ));

        // Compressed (BI_RLE8 = 1)
        let mut compressed = valid.clone();
        compressed[30..34].copy_from_slice(&1u32.to_le_bytes());
        assert!(matches!(decode_bmp(&compressed), Err(Error::Invalid(_))));

        // Unsupported bpp (16-bit)
        let mut bpp16 = valid;
        bpp16[28..30].copy_from_slice(&16u16.to_le_bytes());
        assert!(matches!(decode_bmp(&bpp16), Err(Error::Invalid(_))));
    }
}
