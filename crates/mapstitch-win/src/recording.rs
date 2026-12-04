//! Recording folder resolution and BMP frame loading for perspective fitting.

use std::fs;
use std::path::{Component, Path, PathBuf};

use mapstitch_core::{Error, Frame, Result, decode_bmp};

use crate::disk_store::resolve_inside_root;

/// Resolves `folder` strictly inside `recordings_root` without allowing directory escapes.
///
/// Accepts either a relative folder name (e.g. `"20261204-153948_L2"`) or an absolute path
/// pointing inside `recordings_root`.
pub fn resolve_recording_folder(recordings_root: &Path, folder: &str) -> Result<PathBuf> {
    let trimmed = folder.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid("recording folder must not be empty".into()));
    }
    let raw_path = Path::new(trimmed);
    for comp in raw_path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(Error::Invalid(format!(
                "recording folder escapes root: {trimmed:?}"
            )));
        }
    }

    let resolved = if raw_path.is_absolute() {
        let canon_root = fs::canonicalize(recordings_root).map_err(|e| {
            Error::Invalid(format!(
                "recordings root {} not found: {e}",
                recordings_root.display()
            ))
        })?;
        let canon_target = fs::canonicalize(raw_path)
            .map_err(|e| Error::Invalid(format!("recording folder {trimmed:?} not found: {e}")))?;
        if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
            return Err(Error::Invalid(format!(
                "recording folder escapes recordings directory: {trimmed:?}"
            )));
        }
        canon_target
    } else {
        resolve_inside_root(recordings_root, trimmed)?
    };

    if !resolved.is_dir() {
        return Err(Error::Invalid(format!(
            "recording folder not found: {}",
            resolved.display()
        )));
    }
    Ok(resolved)
}

/// Loads and decodes all `.bmp` frames in `dir` sorted lexicographically by filename.
pub fn load_recording_frames(dir: &Path) -> Result<Vec<Frame>> {
    if !dir.is_dir() {
        return Err(Error::Invalid(format!(
            "recording folder not found: {}",
            dir.display()
        )));
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| Error::Port(format!("read recording folder {}: {e}", dir.display())))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bmp")))
        .collect();
    files.sort();
    if files.len() < 2 {
        return Err(Error::Invalid(format!(
            "recording folder {} needs at least 2 BMP frames, found {}",
            dir.display(),
            files.len()
        )));
    }

    let mut frames = Vec::with_capacity(files.len());
    for file in files {
        let bytes = fs::read(&file)
            .map_err(|e| Error::Port(format!("read frame {}: {e}", file.display())))?;
        frames.push(decode_bmp(&bytes)?);
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mapstitch_core::{Size, encode_bmp};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "mapstitch_rec_test_{prefix}_{}_{}",
                std::process::id(),
                n
            ));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_solid_bmp(path: &Path, shade: u8) {
        let px = vec![shade; 8 * 8 * 4];
        let frame = Frame::new(Size::new(8, 8), 8 * 4, px).unwrap();
        fs::write(path, encode_bmp(&frame)).unwrap();
    }

    #[test]
    fn resolves_relative_and_absolute_folders_inside_root_and_rejects_escapes() {
        let root = TempDir::new("resolve");
        let rec = root.0.join("20261204-153948_L2");
        fs::create_dir_all(&rec).unwrap();
        let outside = TempDir::new("outside");

        assert_eq!(
            fs::canonicalize(resolve_recording_folder(&root.0, "20261204-153948_L2").unwrap())
                .unwrap(),
            fs::canonicalize(&rec).unwrap()
        );
        assert_eq!(
            resolve_recording_folder(&root.0, rec.to_str().unwrap()).unwrap(),
            fs::canonicalize(&rec).unwrap()
        );

        for bad in [
            "",
            ".",
            "..",
            "../outside",
            r"..\outside",
            outside.0.to_str().unwrap(),
            root.0.to_str().unwrap(),
            "missing_folder",
        ] {
            assert!(
                matches!(
                    resolve_recording_folder(&root.0, bad),
                    Err(Error::Invalid(_))
                ),
                "expected Invalid for {bad:?}"
            );
        }
    }

    #[test]
    fn loads_sorted_bmp_frames_and_skips_csv() {
        let dir = TempDir::new("load");
        fs::write(dir.0.join("frames.csv"), "frame,t_ms\n0000,0\n").unwrap();
        write_solid_bmp(&dir.0.join("0001.bmp"), 20);
        write_solid_bmp(&dir.0.join("0000.bmp"), 10);

        let frames = load_recording_frames(&dir.0).expect("load 2 bmps");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].row(0).unwrap()[0], 10);
        assert_eq!(frames[1].row(0).unwrap()[0], 20);
    }
}
