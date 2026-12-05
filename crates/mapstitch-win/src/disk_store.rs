//! Disk-backed [`TileStore`] for source BMP tiles, JPEG pyramid tiles, and `.dzi`/manifest files.

use std::fs;
use std::path::{Component, Path, PathBuf};

use jpeg_encoder::{ColorType, Encoder};
use mapstitch_core::{Error, Frame, Result, TileId, TileStore, decode_bmp, encode_bmp};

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
