#[path = "../../mapstitch-core/tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::{SynthWorld, WorldKind};
use mapstitch_core::{
    CoreEvent, EventSink, Link, Manifest, Offset, Point, Size, Stitcher, TileEntry, TileId,
    TileStore, ZoomLevel, measure_offset,
};
use mapstitch_win::{
    CaptureManifest, DiskTileStore, ViewerConfig, ViewerLayer, encode_manifest_json,
    install_viewer, local_timestamp_compact,
};

struct NoopEvents;

impl EventSink for NoopEvents {
    fn emit(&self, _: CoreEvent) {}
}

fn dir_size_bytes(dir: &Path) -> std::io::Result<u64> {
    let mut total = 0u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            total += dir_size_bytes(&entry.path())?;
        } else {
            total += meta.len();
        }
    }
    Ok(total)
}

#[test]
#[ignore = "writes ~6000x4000 synthetic map pyramid to output/ for manual Chrome check; run with --release -- --ignored --nocapture"]
fn synthetic_end_to_end() {
    let start = Instant::now();

    let world_w = 6000u32;
    let world_h = 4000u32;
    let crop_w = 800u32;
    let crop_h = 562u32;
    let step_x = 520u32; // 35% horizontal overlap
    let step_y = 382u32; // ~32% vertical overlap
    let cols = 11u32; // (11 - 1) * 520 + 800 = 6000
    let rows = 10u32; // (10 - 1) * 382 + 562 = 4000

    let world = SynthWorld::new(20261204, Size::new(world_w, world_h), WorldKind::Plain);
    let date = local_timestamp_compact();
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let repo_root = std::fs::canonicalize(&repo_root).unwrap_or(repo_root);
    let out_dir = repo_root.join("output").join(format!("synthetic-{date}"));
    if out_dir.exists() {
        let _ = std::fs::remove_dir_all(&out_dir);
    }

    let mut store = DiskTileStore::new(out_dir.clone());
    let mut tiles = Vec::with_capacity((rows * cols) as usize);
    let mut true_pos = HashMap::new();

    for r in 0..rows {
        let col_iter: Vec<u32> = if r % 2 == 1 {
            (0..cols).rev().collect()
        } else {
            (0..cols).collect()
        };
        for c in col_iter {
            let id = TileId { row: r, col: c };
            let x = c * step_x;
            let y = r * step_y;
            let frame = world.cut_view(x, y, Size::new(crop_w, crop_h), 16);
            store.write_tile(id, &frame).expect("write source bmp");
            tiles.push(TileEntry {
                id,
                file: DiskTileStore::tile_rel_path(id),
            });
            true_pos.insert(id, Point::new(x as i32, y as i32));
        }
    }

    let manifest = Manifest {
        level: ZoomLevel::L1,
        crop_size: Size::new(crop_w, crop_h),
        tiles,
    };

    let pairs = manifest.neighbor_pairs();
    let mut links = Vec::with_capacity(pairs.len());
    for (a, b) in pairs {
        let fa = store.read_tile(a).expect("read tile a");
        let fb = store.read_tile(b).expect("read tile b");
        let expected = if a.row == b.row {
            Offset::new(step_x as i32, 0)
        } else {
            Offset::new(0, step_y as i32)
        };
        let m = measure_offset(&fa, &fb, expected, Size::new(64, 64)).expect("measure offset");
        links.push(Link {
            a,
            b,
            offset: m.offset,
            score: m.score,
            confident: m.confident,
        });
    }

    let report = Stitcher::new()
        .stitch_detailed(&manifest, &links, &mut store, &NoopEvents)
        .expect("stitch end-to-end");

    let manifest_json = encode_manifest_json(&CaptureManifest {
        date: Some(date.clone()),
        manifest: manifest.clone(),
        links: links.clone(),
    });
    store
        .write_file("manifest.json", manifest_json.as_bytes())
        .expect("write manifest.json");

    install_viewer(
        &mut store,
        &ViewerConfig {
            date: date.clone(),
            tile_count: manifest.tiles.len() as u32,
            layers: vec![ViewerLayer {
                level: ZoomLevel::L1,
                tiles_url: "map_files/".into(),
                format: "jpg".into(),
                tile_size: 256,
                overlap: 0,
                width: report.summary.width,
                height: report.summary.height,
            }],
        },
    )
    .expect("install viewer");

    let elapsed = start.elapsed();
    let total_bytes = dir_size_bytes(&out_dir).expect("measure output folder size");

    let max_err = report
        .solve
        .positions
        .iter()
        .map(|(id, p)| {
            let t = true_pos[id];
            (p.x - t.x).abs().max((p.y - t.y).abs())
        })
        .max()
        .unwrap_or(0);

    let clean_path = out_dir
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .unwrap_or_else(|| out_dir.to_str().unwrap_or(""));
    eprintln!(
        "synthetic_end_to_end: path={clean_path}, dims={}x{}, levels={}, pyramid_tiles={}, peak_source_tiles={}, max_solve_err={}px, flagged_links={}, size={} bytes ({:.2} MiB), time={:.2?}",
        report.summary.width,
        report.summary.height,
        report.summary.pyramid_levels,
        report.pyramid.tiles_written,
        report.pyramid.peak_source_tiles_cached,
        max_err,
        report.solve.flagged_links.len(),
        total_bytes,
        total_bytes as f64 / (1024.0 * 1024.0),
        elapsed
    );

    assert_eq!(report.summary.width, world_w);
    assert_eq!(report.summary.height, world_h);
    assert_eq!(report.summary.pyramid_levels, 14);
    assert_eq!(max_err, 0);
    assert!(report.solve.flagged_links.is_empty());
    for file in [
        "index.html",
        "viewer.js",
        "openseadragon.min.js",
        "viewer.json",
        "viewer-config.js",
        "map.dzi",
    ] {
        assert!(out_dir.join(file).is_file(), "missing {file}");
    }
}
