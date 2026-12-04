//! Real L2 recording end-to-end stitch test writing an offline DZI viewer to `output/`.
//!
//! Run explicitly:
//! `cargo test -p mapstitch-win --release --test real_strip -- --ignored --nocapture`

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use mapstitch_core::{
    CoreEvent, EventSink, Frame, Link, Manifest, Offset, Point, Size, Stitcher, TileEntry, TileId,
    TileStore, ZoomLevel, fit_perspective_from_frames, frame_difference, measure_offset,
};
use mapstitch_win::{
    CaptureManifest, DiskTileStore, ViewerConfig, ViewerLayer, encode_manifest_json,
    install_viewer, load_recording_frames, local_timestamp_compact,
};

struct NoopEvents;

impl EventSink for NoopEvents {
    fn emit(&self, _event: CoreEvent) {}
}

const SET_NAME: &str = "20261204-153948_L2";
const STILL_DELTA_THRESHOLD: f32 = 1.5;

fn workspace_main_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();
    if repo_root.join("recordings").join(SET_NAME).is_dir() {
        return repo_root;
    }
    let parent = repo_root.parent().expect("parent folder");
    let wt_parent_main = parent
        .parent()
        .map(|p| p.join("DarkWar-map-in-onepohto"))
        .filter(|p| p.join("recordings").join(SET_NAME).is_dir());
    if let Some(main) = wt_parent_main {
        return main;
    }
    repo_root
}

fn dir_size_bytes(path: &Path) -> std::io::Result<u64> {
    let mut total = 0u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            total += dir_size_bytes(&p)?;
        } else {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

#[test]
#[ignore = "stitches the owner's 20261204-153948_L2 recording to output/real-20261204-153948_L2-<date>/"]
fn real_strip() {
    let total_start = Instant::now();
    let main_root = workspace_main_root();
    let rec_dir = main_root.join("recordings").join(SET_NAME);
    assert!(
        rec_dir.is_dir(),
        "recording directory not found: {}",
        rec_dir.display()
    );

    let raw_frames = load_recording_frames(&rec_dir).expect("load recording BMP frames");
    let fit = fit_perspective_from_frames(&raw_frames).expect("fit perspective");
    println!(
        "real_strip perspective ({}x{}): tilt_y={:.6e}, tilt_x={:.6e}, rms={:.3}->{:.3} px, max={:.3}->{:.3} px",
        raw_frames[0].size().width,
        raw_frames[0].size().height,
        fit.perspective.tilt_y,
        fit.perspective.tilt_x,
        fit.rms_before_px,
        fit.rms_after_px,
        fit.max_before_px,
        fit.max_after_px,
    );

    // Pick settled keyframes: first frame + frames that moved > 1.5 mean abs delta.
    let mut keyframes: Vec<Frame> = Vec::new();
    for frame in &raw_frames {
        let keep = match keyframes.last() {
            None => true,
            Some(prev) => {
                frame_difference(prev, frame).expect("frame_difference") > STILL_DELTA_THRESHOLD
            }
        };
        if keep {
            keyframes.push(frame.clone());
        }
    }
    assert!(
        keyframes.len() >= 10,
        "expected >= 10 keyframes, got {}",
        keyframes.len()
    );

    let rectified: Vec<Frame> = keyframes
        .iter()
        .map(|f| fit.perspective.rectify(f).expect("rectify"))
        .collect();
    let rect_size = rectified[0].size();
    let search_step = Size::new(
        (rect_size.width as f32 * 0.95).round() as u32,
        (rect_size.height as f32 * 0.95).round() as u32,
    );
    let search_long = Size::new(rect_size.width / 3, rect_size.height / 3);

    let date = local_timestamp_compact();
    let out_dir = main_root
        .join("output")
        .join(format!("real-{SET_NAME}-{date}"));
    if out_dir.exists() {
        panic!("output folder already exists: {}", out_dir.display());
    }
    fs::create_dir_all(&out_dir).expect("create output dir");
    let mut store = DiskTileStore::new(out_dir.clone());

    let mut tiles = Vec::with_capacity(rectified.len());
    for (i, frame) in rectified.iter().enumerate() {
        let id = TileId {
            row: i as u32,
            col: 0,
        };
        store.write_tile(id, frame).expect("write rectified tile");
        tiles.push(TileEntry {
            id,
            file: DiskTileStore::tile_rel_path(id),
        });
    }

    // Measure consecutive step links and close-neighbor loop links.
    let mut links = Vec::new();
    let mut cum = vec![Point::new(0, 0); rectified.len()];
    for i in 0..(rectified.len() - 1) {
        let m = measure_offset(&rectified[i], &rectified[i + 1], Offset::ZERO, search_step)
            .expect("measure step");
        cum[i + 1] = Point::new(cum[i].x + m.offset.dx, cum[i].y + m.offset.dy);
        links.push(Link {
            a: TileId {
                row: i as u32,
                col: 0,
            },
            b: TileId {
                row: (i + 1) as u32,
                col: 0,
            },
            offset: m.offset,
            score: m.score,
            confident: m.confident,
        });
    }

    let max_dx = (rect_size.width as f32 * 0.65) as i32;
    let max_dy = (rect_size.height as f32 * 0.65) as i32;
    for i in 0..rectified.len() {
        for j in (i + 2)..(i + 6).min(rectified.len()) {
            let exp = Offset::new(cum[j].x - cum[i].x, cum[j].y - cum[i].y);
            if exp.dx.abs() <= max_dx && exp.dy.abs() <= max_dy {
                let m = measure_offset(&rectified[i], &rectified[j], exp, search_long)
                    .expect("measure long");
                if m.confident {
                    links.push(Link {
                        a: TileId {
                            row: i as u32,
                            col: 0,
                        },
                        b: TileId {
                            row: j as u32,
                            col: 0,
                        },
                        offset: m.offset,
                        score: m.score,
                        confident: m.confident,
                    });
                }
            }
        }
    }

    let manifest = Manifest {
        level: ZoomLevel::L2,
        crop_size: rect_size,
        tiles,
    };
    let manifest_json = encode_manifest_json(&CaptureManifest {
        date: Some(date.clone()),
        manifest: manifest.clone(),
        links: links.clone(),
    });
    store
        .write_file("manifest.json", manifest_json.as_bytes())
        .expect("write manifest.json");

    let events = NoopEvents;
    let outcome = Stitcher::new()
        .stitch_detailed(&manifest, &links, &mut store, &events)
        .expect("stitch_detailed");

    let max_res = outcome
        .solve
        .residuals
        .iter()
        .map(|r| r.residual_px)
        .fold(0.0f64, f64::max);
    let rms_res = if outcome.solve.residuals.is_empty() {
        0.0
    } else {
        let sum_sq: f64 = outcome
            .solve
            .residuals
            .iter()
            .map(|r| r.residual_px * r.residual_px)
            .sum();
        (sum_sq / outcome.solve.residuals.len() as f64).sqrt()
    };

    assert!(
        outcome.solve.flagged_links.is_empty(),
        "expected no flagged links, got {:?}",
        outcome.solve.flagged_links
    );
    assert!(
        max_res <= 2.0,
        "expected solve max residual <= 2.0 px, got {max_res:.3} px"
    );

    install_viewer(
        &mut store,
        &ViewerConfig {
            date,
            tile_count: manifest.tiles.len() as u32,
            layers: vec![ViewerLayer {
                level: ZoomLevel::L2,
                tiles_url: "map_files/".into(),
                format: "jpg".into(),
                tile_size: 256,
                overlap: 0,
                width: outcome.pyramid.width,
                height: outcome.pyramid.height,
            }],
        },
    )
    .expect("install_viewer");

    let disk_bytes = dir_size_bytes(&out_dir).expect("dir_size_bytes");
    let elapsed = total_start.elapsed();
    println!(
        "real_strip done: folder={}, keyframes={}, links={}, canvas={}x{}, levels={}, max_res={:.3} px, rms_res={:.3} px, disk_bytes={}, runtime={:.2}s",
        out_dir.display(),
        manifest.tiles.len(),
        links.len(),
        outcome.pyramid.width,
        outcome.pyramid.height,
        outcome.pyramid.levels,
        max_res,
        rms_res,
        disk_bytes,
        elapsed.as_secs_f64()
    );
}
