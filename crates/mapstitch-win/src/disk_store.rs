//! Disk-backed [`TileStore`] for source BMP tiles, JPEG pyramid tiles, and `.dzi`/manifest files.

use std::fs;
use std::path::{Component, Path, PathBuf};

use jpeg_encoder::{ColorType, Encoder};
use mapstitch_core::{Error, Frame, Result, Size, TileId, TileStore, encode_bmp};

/// JPEG quality used for deep-zoom pyramid tiles.
pub const PYRAMID_JPEG_QUALITY: u8 = 90;

/// Writes one capture's tiles and pyramid under `root` (`output/<date>_<level>/`).
#[derive(Debug, Clone)]
pub struct DiskTileStore {
    pub root: PathBuf,
}

impl DiskTileStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn tile_rel_path(id: TileId) -> String {
        format!("tiles/r{:03}_c{:03}.bmp", id.row, id.col)
    }

    pub fn pyramid_tile_rel_path(level: u32, col: u32, row: u32) -> String {
        format!("map_files/{level}/{col}_{row}.jpg")
    }

    pub fn read_file(&self, relative_path: &str) -> Result<Vec<u8>> {
        let path = resolve_inside_root(&self.root, relative_path)?;
        fs::read(&path).map_err(|e| Error::Port(format!("read {}: {e}", path.display())))
    }
}

impl TileStore for DiskTileStore {
    fn write_tile(&mut self, id: TileId, frame: &Frame) -> Result<()> {
        let rel = Self::tile_rel_path(id);
        let bmp = encode_bmp(frame);
        self.write_file(&rel, &bmp)
    }

    fn read_tile(&self, id: TileId) -> Result<Frame> {
        let rel = Self::tile_rel_path(id);
        let bytes = self.read_file(&rel)?;
        decode_bmp(&bytes)
    }

    fn write_pyramid_tile(&mut self, level: u32, col: u32, row: u32, frame: &Frame) -> Result<()> {
        let size = frame.size();
        if size.is_empty() {
            return Err(Error::Invalid("pyramid tile must not be empty".into()));
        }
        let w = u16::try_from(size.width)
            .map_err(|_| Error::Invalid("pyramid tile width exceeds u16".into()))?;
        let h = u16::try_from(size.height)
            .map_err(|_| Error::Invalid("pyramid tile height exceeds u16".into()))?;

        let mut rgb = Vec::with_capacity(size.width as usize * size.height as usize * 3);
        for y in 0..size.height {
            let row_bytes = frame.row(y).expect("y < height");
            for px in row_bytes.as_chunks::<{ Frame::BYTES_PER_PIXEL }>().0 {
                rgb.push(px[2]); // R
                rgb.push(px[1]); // G
                rgb.push(px[0]); // B
            }
        }

        let mut jpg = Vec::new();
        let encoder = Encoder::new(&mut jpg, PYRAMID_JPEG_QUALITY);
        encoder
            .encode(&rgb, w, h, ColorType::Rgb)
            .map_err(|e| Error::Port(format!("encode JPEG pyramid tile failed: {e}")))?;

        let rel = Self::pyramid_tile_rel_path(level, col, row);
        self.write_file(&rel, &jpg)
    }

    fn write_file(&mut self, relative_path: &str, bytes: &[u8]) -> Result<()> {
        let path = resolve_inside_root(&self.root, relative_path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| Error::Port(format!("create dir {}: {e}", parent.display())))?;
        }
        fs::write(&path, bytes).map_err(|e| Error::Port(format!("write {}: {e}", path.display())))
    }
}

/// Validates that `relative_path` stays strictly inside `root` without parent/root escapes.
pub fn resolve_inside_root(root: &Path, relative_path: &str) -> Result<PathBuf> {
    if relative_path.is_empty() || relative_path.starts_with('/') || relative_path.starts_with('\\')
    {
        return Err(Error::Invalid(format!(
            "invalid relative path: {relative_path:?}"
        )));
    }

    let mut clean = PathBuf::new();
    for comp in Path::new(relative_path).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::Invalid(format!(
                    "path escapes store root: {relative_path:?}"
                )));
            }
        }
    }

    if clean.as_os_str().is_empty() {
        return Err(Error::Invalid(format!(
            "relative path has no target file: {relative_path:?}"
        )));
    }

    Ok(root.join(clean))
}

fn decode_bmp(bytes: &[u8]) -> Result<Frame> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err(Error::Invalid("not a valid BMP file".into()));
    }
    let pixel_offset = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    let dib_size = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    if dib_size < 40 {
        return Err(Error::Invalid("unsupported BMP DIB header".into()));
    }
    let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let height = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
    let bpp = u16::from_le_bytes([bytes[28], bytes[29]]);
    let compression = u32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]);

    if width <= 0 || height == 0 {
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
    let src_stride = (w as usize * bytes_per_px + 3) & !3;
    let needed = pixel_offset + src_stride * h as usize;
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
    use mapstitch_core::Size;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "mapstitch_disk_test_{prefix}_{}_{}",
                std::process::id(),
                n
            ));
            std::fs::create_dir_all(&dir).expect("create unique temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn tile_and_file_round_trip() {
        let temp = TempDir::new("roundtrip");
        let mut store = DiskTileStore::new(temp.0.clone());

        // 4x3 frame with padded stride (20 bytes per row vs 16 needed).
        let mut px = vec![0xEEu8; 20 * 3];
        for y in 0..3usize {
            for x in 0..4usize {
                let off = y * 20 + x * 4;
                px[off] = (x * 30 + y * 10) as u8;
                px[off + 1] = (x * 15 + y * 40) as u8;
                px[off + 2] = (x * 50 + y * 20) as u8;
                px[off + 3] = 255;
            }
        }
        let frame = Frame::new(Size::new(4, 3), 20, px).unwrap();
        let id = TileId { row: 1, col: 2 };
        store.write_tile(id, &frame).expect("write bmp tile");

        let read_back = store.read_tile(id).expect("read bmp tile");
        assert_eq!(read_back.size(), Size::new(4, 3));
        for y in 0..3 {
            assert_eq!(read_back.row(y), frame.row(y));
        }

        store
            .write_pyramid_tile(8, 1, 2, &frame)
            .expect("write jpeg pyramid tile");
        let jpg = store
            .read_file("map_files/8/1_2.jpg")
            .expect("read pyramid jpeg");
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF])); // JPEG SOI marker

        store.write_file("map.dzi", b"<Image/>").expect("write dzi");
        assert_eq!(store.read_file("map.dzi").unwrap(), b"<Image/>");
    }

    #[test]
    fn rejects_path_escape() {
        let temp = TempDir::new("escape");
        let mut store = DiskTileStore::new(temp.0.clone());

        for bad in [
            "../outside.txt",
            "sub/../../outside.txt",
            r"..\outside.txt",
            r"C:\Windows\system.ini",
            "/etc/passwd",
            "",
            ".",
        ] {
            let err = store.write_file(bad, b"x");
            assert!(
                matches!(err, Err(Error::Invalid(_))),
                "expected Error::Invalid for {bad:?}, got {err:?}"
            );
            let err_read = store.read_file(bad);
            assert!(
                matches!(err_read, Err(Error::Invalid(_))),
                "expected Error::Invalid on read for {bad:?}, got {err_read:?}"
            );
        }
    }
}
