use crate::base64::encode_base64;
use crate::bmp::encode_bmp;
use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::Size;

pub const MAX_PREVIEW_WIDTH: u32 = 1280;
pub const MAX_LIVE_PREVIEW_WIDTH: u32 = 480;

/// Encoded preview image ready for `<img src="...">` in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewImage {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub client_size: Size,
}

/// Downscales `frame` by an integer factor so width <= `MAX_PREVIEW_WIDTH` and encodes a BMP data URL.
pub fn encode_preview(frame: &Frame) -> Result<PreviewImage> {
    encode_preview_max_width(frame, MAX_PREVIEW_WIDTH)
}

/// Downscales `frame` by an integer factor so width <= `max_width` and encodes a BMP data URL.
pub fn encode_preview_max_width(frame: &Frame, max_width: u32) -> Result<PreviewImage> {
    let client_size = frame.size();
    if client_size.is_empty() {
        return Err(Error::Invalid(
            "cannot build preview of an empty frame".into(),
        ));
    }
    let cap = max_width.max(1);
    let scale = client_size.width.div_ceil(cap).max(1);
    let scaled = frame.downscale(scale)?;
    let bmp = encode_bmp(&scaled);
    let data_url = format!("data:image/bmp;base64,{}", encode_base64(&bmp));
    Ok(PreviewImage {
        data_url,
        width: scaled.size().width,
        height: scaled.size().height,
        scale,
        client_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_1920x1080_to_960x540_with_scale_2() {
        let client = Size::new(1920, 1080);
        let px = vec![128u8; client.width as usize * client.height as usize * 4];
        let frame = Frame::new(client, client.width as usize * 4, px).expect("frame");
        let preview = encode_preview(&frame).expect("preview");
        assert_eq!(preview.scale, 2);
        assert_eq!(preview.width, 960);
        assert_eq!(preview.height, 540);
        assert_eq!(preview.client_size, client);
        assert!(preview.data_url.starts_with("data:image/bmp;base64,"));
    }

    #[test]
    fn keeps_900x979_at_scale_1() {
        let client = Size::new(900, 979);
        let px = vec![64u8; client.width as usize * client.height as usize * 4];
        let frame = Frame::new(client, client.width as usize * 4, px).expect("frame");
        let preview = encode_preview(&frame).expect("preview");
        assert_eq!(preview.scale, 1);
        assert_eq!(preview.width, 900);
        assert_eq!(preview.height, 979);
        assert_eq!(preview.client_size, client);
    }
}
