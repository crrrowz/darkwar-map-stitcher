mod common;

use std::collections::HashMap;

use common::{SynthWorld, WorldKind};
use mapstitch_core::pyramid::{
    MAX_CACHED_SOURCE_TILES, PYRAMID_TILE_SIZE, dzi_level_count, write_pyramid,
};
use mapstitch_core::{
    CoreEvent, Error, EventSink, Frame, Manifest, Point, Result, Size, TileEntry, TileId,
    TileStore, ZoomLevel,
};

struct FakeStore {
    source: HashMap<TileId, Frame>,
    pyramid: HashMap<(u32, u32, u32), Frame>,
    files: HashMap<String, Vec<u8>>,
}

impl FakeStore {
    fn new() -> Self {
        Self {
            source: HashMap::new(),
            pyramid: HashMap::new(),
            files: HashMap::new(),
        }
    }
}

impl TileStore for FakeStore {
    fn write_tile(&mut self, id: TileId, frame: &Frame) -> Result<()> {
        self.source.insert(id, frame.clone());
        Ok(())
    }

    fn read_tile(&self, id: TileId) -> Result<Frame> {
        self.source
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::Port(format!("missing tile {id:?}")))
    }

    fn write_pyramid_tile(&mut self, level: u32, col: u32, row: u32, frame: &Frame) -> Result<()> {
        self.pyramid.insert((level, col, row), frame.clone());
        Ok(())
    }

    fn write_file(&mut self, relative_path: &str, bytes: &[u8]) -> Result<()> {
        self.files.insert(relative_path.to_string(), bytes.to_vec());
        Ok(())
    }
}

struct RecordingEvents(std::sync::Mutex<Vec<CoreEvent>>);

impl EventSink for RecordingEvents {
    fn emit(&self, event: CoreEvent) {
        self.0.lock().expect("lock").push(event);
    }
}

fn expected_total_tiles(w: u32, h: u32) -> u32 {
    let levels = dzi_level_count(w, h);
    let mut total = 0u32;
    let mut lw = w;
    let mut lh = h;
    for _ in (0..levels).rev() {
        total += lw.div_ceil(PYRAMID_TILE_SIZE) * lh.div_ceil(PYRAMID_TILE_SIZE);
        lw = lw.div_ceil(2);
        lh = lh.div_ceil(2);
    }
    total
}

#[test]
fn pyramid_6x8_grid_matches_synth_world_pixel_for_pixel() {
    let rows = 6u32;
    let cols = 8u32;
    let tile_w = 200u32;
    let tile_h = 150u32;
    // 35% overlap -> step ~65% of tile size
    let step_x = 130u32;
    let step_y = 98u32;
    let world_w = (cols - 1) * step_x + tile_w; // 1110
    let world_h = (rows - 1) * step_y + tile_h; // 640
    let world = SynthWorld::new(42, Size::new(world_w, world_h), WorldKind::Plain);

    let mut store = FakeStore::new();
    let mut entries = Vec::new();
    let mut positions = HashMap::new();
    for r in 0..rows {
        for c in 0..cols {
            let id = TileId { row: r, col: c };
            let x = c * step_x;
            let y = r * step_y;
            let frame = world.cut_view(x, y, Size::new(tile_w, tile_h), 16);
            store.write_tile(id, &frame).expect("write source");
            entries.push(TileEntry {
                id,
                file: format!("tiles/r{r:03}_c{c:03}.bmp"),
            });
            positions.insert(id, Point::new(x as i32, y as i32));
        }
    }

    let manifest = Manifest {
        level: ZoomLevel::L1,
        crop_size: Size::new(tile_w, tile_h),
        tiles: entries,
    };
    let events = RecordingEvents(std::sync::Mutex::new(Vec::new()));
    let report = write_pyramid(&manifest, &positions, &mut store, &events).expect("write pyramid");

    let expected_levels = dzi_level_count(world_w, world_h);
    let expected_tiles = expected_total_tiles(world_w, world_h);
    eprintln!(
        "pyramid 6x8 ({world_w}x{world_h}): levels={}, tiles={}, peak_source_tiles={}/{}",
        report.levels,
        report.tiles_written,
        report.peak_source_tiles_cached,
        MAX_CACHED_SOURCE_TILES
    );
    assert_eq!(report.width, world_w);
    assert_eq!(report.height, world_h);
    assert_eq!(report.levels, expected_levels);
    assert_eq!(report.tiles_written, expected_tiles);
    assert_eq!(store.pyramid.len(), expected_tiles as usize);
    assert!(report.peak_source_tiles_cached <= MAX_CACHED_SOURCE_TILES);
    assert!(store.files.contains_key("map.dzi"));

    // Verify top level matches the world pixel-for-pixel across every pixel.
    let top_level = expected_levels - 1;
    let top_cols = world_w.div_ceil(PYRAMID_TILE_SIZE);
    let top_rows = world_h.div_ceil(PYRAMID_TILE_SIZE);
    let full_world = world.cut_view(0, 0, Size::new(world_w, world_h), 0);

    for ty in 0..top_rows {
        for tx in 0..top_cols {
            let tile = store
                .pyramid
                .get(&(top_level, tx, ty))
                .expect("top level tile exists");
            let x0 = tx * PYRAMID_TILE_SIZE;
            let y0 = ty * PYRAMID_TILE_SIZE;
            let ew = (world_w - x0).min(PYRAMID_TILE_SIZE);
            let eh = (world_h - y0).min(PYRAMID_TILE_SIZE);
            assert_eq!(tile.size(), Size::new(ew, eh));
            for ly in 0..eh {
                let actual_row = tile.row(ly).expect("tile row");
                let world_row = full_world.row(y0 + ly).expect("world row");
                let expected_slice = &world_row[(x0 * 4) as usize..((x0 + ew) * 4) as usize];
                assert_eq!(
                    actual_row, expected_slice,
                    "mismatch at ({tx},{ty}) row {ly}"
                );
            }
        }
    }

    let emitted = events.0.lock().expect("lock");
    assert!(!emitted.is_empty());
    assert_eq!(
        emitted.last(),
        Some(&CoreEvent::StitchProgress {
            done: expected_tiles,
            total: expected_tiles
        })
    );
}

#[test]
fn newest_tile_wins_and_lower_level_is_2x_box_downscale() {
    let mut store = FakeStore::new();
    let solid = |b: u8, g: u8, r: u8| -> Frame {
        let mut px = vec![0u8; 256 * 256 * 4];
        for c in px.as_chunks_mut::<4>().0 {
            c.copy_from_slice(&[b, g, r, 255]);
        }
        Frame::new(Size::new(256, 256), 256 * 4, px).expect("frame")
    };

    // 4 quadrants forming a 512x512 canvas, plus an overlapping newer tile on (0,0)
    // that paints [100, 120, 140, 255] over the entire (0,0) quadrant.
    let ids = [
        (TileId { row: 0, col: 0 }, Point::new(0, 0), [10, 20, 30]),
        (TileId { row: 0, col: 1 }, Point::new(256, 0), [40, 60, 80]),
        (TileId { row: 1, col: 0 }, Point::new(0, 256), [20, 40, 60]),
        (
            TileId { row: 1, col: 1 },
            Point::new(256, 256),
            [80, 100, 120],
        ),
        (TileId { row: 2, col: 0 }, Point::new(0, 0), [100, 120, 140]),
    ];

    let mut entries = Vec::new();
    let mut positions = HashMap::new();
    for (idx, (id, pos, bgr)) in ids.into_iter().enumerate() {
        store
            .write_tile(id, &solid(bgr[0], bgr[1], bgr[2]))
            .unwrap();
        entries.push(TileEntry {
            id,
            file: format!("tiles/t{idx}.bmp"),
        });
        positions.insert(id, pos);
    }

    let manifest = Manifest {
        level: ZoomLevel::L1,
        crop_size: Size::new(256, 256),
        tiles: entries,
    };
    let events = RecordingEvents(std::sync::Mutex::new(Vec::new()));
    let report = write_pyramid(&manifest, &positions, &mut store, &events).unwrap();
    assert_eq!(report.levels, 10); // ceil(log2(512)) + 1 = 9 + 1

    // Top level (9) quadrant (0,0) must have the newer tile's color [100, 120, 140, 255].
    let top_00 = store.pyramid.get(&(9, 0, 0)).unwrap();
    assert_eq!(&top_00.row(0).unwrap()[0..4], &[100, 120, 140, 255]);

    // Level 8 tile (0,0) is 256x256; its top-left quadrant (0..128, 0..128) comes from (0,0),
    // top-right from (1,0), bottom-left from (0,1), bottom-right from (1,1).
    let lvl8 = store.pyramid.get(&(8, 0, 0)).unwrap();
    assert_eq!(lvl8.size(), Size::new(256, 256));
    assert_eq!(&lvl8.row(0).unwrap()[0..4], &[100, 120, 140, 255]);
    assert_eq!(
        &lvl8.row(0).unwrap()[128 * 4..128 * 4 + 4],
        &[40, 60, 80, 255]
    );
    assert_eq!(&lvl8.row(128).unwrap()[0..4], &[20, 40, 60, 255]);
    assert_eq!(
        &lvl8.row(128).unwrap()[128 * 4..128 * 4 + 4],
        &[80, 100, 120, 255]
    );
}

#[test]
fn nearest_tile_center_places_seam_on_midline_and_skips_transparent_corners() {
    let mut store = FakeStore::new();
    let solid_a = [10u8, 20, 30, 255].repeat(128 * 128);
    let tile_a = Frame::new(Size::new(128, 128), 128 * 4, solid_a).unwrap();

    // Tile B has a transparent corner patch at x=56..64, y=0..8 (closer to B's centre than A's),
    // which must fall back to opaque tile A rather than writing black alpha=0.
    let mut px_b = [200u8, 100, 50, 255].repeat(128 * 128);
    for y in 0..8usize {
        for x in 56..64usize {
            let off = (y * 128 + x) * 4;
            px_b[off] = 0;
            px_b[off + 1] = 0;
            px_b[off + 2] = 0;
            px_b[off + 3] = 0;
        }
    }
    let tile_b = Frame::new(Size::new(128, 128), 128 * 4, px_b).unwrap();

    let id_a = TileId { row: 0, col: 0 };
    let id_b = TileId { row: 0, col: 1 };
    store.write_tile(id_a, &tile_a).unwrap();
    store.write_tile(id_b, &tile_b).unwrap();

    let mut positions = HashMap::new();
    positions.insert(id_a, Point::new(0, 0));
    positions.insert(id_b, Point::new(64, 0));
    let manifest = Manifest {
        level: ZoomLevel::L1,
        crop_size: Size::new(128, 128),
        tiles: vec![
            TileEntry {
                id: id_a,
                file: "tiles/a.bmp".into(),
            },
            TileEntry {
                id: id_b,
                file: "tiles/b.bmp".into(),
            },
        ],
    };

    let events = RecordingEvents(std::sync::Mutex::new(Vec::new()));
    let report = write_pyramid(&manifest, &positions, &mut store, &events).unwrap();
    let top_level = report.levels - 1; // 192x128 canvas -> 1 top tile (0,0) of 192x128
    let out = store.pyramid.get(&(top_level, 0, 0)).unwrap();

    // Centres are x=64 (A) and x=128 (B); midline is x=96.
    // Overlap starts at x=64. Along y=64, pixels left of 95 must come from A, right of 97 from B.
    let row64 = out.row(64).unwrap();
    assert_eq!(
        &row64[80 * 4..80 * 4 + 4],
        &[10, 20, 30, 255],
        "x=80 is closer to A's centre (64) than B's (128)"
    );
    assert_eq!(
        &row64[110 * 4..110 * 4 + 4],
        &[200, 100, 50, 255],
        "x=110 is closer to B's centre (128) than A's (64)"
    );

    // At global x=120, y=4, B is closer but has alpha=0 -> must preserve A's colour.
    let row4 = out.row(4).unwrap();
    assert_eq!(
        &row4[120 * 4..120 * 4 + 4],
        &[10, 20, 30, 255],
        "transparent pixel in B must not overwrite opaque tile A"
    );
}
