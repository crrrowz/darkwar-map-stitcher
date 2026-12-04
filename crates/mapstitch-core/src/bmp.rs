//! Minimal 24-bit uncompressed BMP encoder for diagnostic frames.

use crate::frame::Frame;

/// Encodes `frame` (BGRA, top-down) into a 24-bit bottom-up Windows BMP byte buffer.
///
/// Source row padding bytes are never read or copied.
pub fn encode_bmp(frame: &Frame) -> Vec<u8> {
    const FILE_HEADER_SIZE: usize = 14;
    const INFO_HEADER_SIZE: usize = 40;
    const HEADER_SIZE: usize = FILE_HEADER_SIZE + INFO_HEADER_SIZE;

    let size = frame.size();
    let w = size.width as usize;
    let h = size.height as usize;
    let unpadded_row = w * 3;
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
    out.extend_from_slice(&24u16.to_le_bytes()); // bits per pixel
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
            out.extend_from_slice(&px[..3]);
        }
        if pad_bytes > 0 {
            out.extend_from_slice(&row_pad[..pad_bytes]);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Size;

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
}
