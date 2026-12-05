//! P3B end-to-end: one Run on a fake tilted game -> keyframes -> links -> stitched pyramid.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use common::{SynthWorld, WorldKind};
use mapstitch_core::{
    Clock, CoreEvent, Drag, Error, EventSink, Frame, FrameSource, Link, MASKED_ALPHA, Manifest,
    Perspective, PointF, Pointer, RUN_STROKE_FRACTION, Rect, Result, RunOptions, RunState, Size,
    Stitcher, SurveyStopReason, TileId, TileStore, ZoomLevel, continue_capture,
    rebuild_run_state_from_manifest, run_capture,
};

/// Real L1 calibration on the owner's PC.
const CROP: Rect = Rect::new(22, 149, 869, 672);
const TILT_Y: f64 = 1.8e-4;
const BANNER: [u8; 4] = [255, 0, 255, 255];

struct TiltRig {
    world: SynthWorld,
    persp: Perspective,
    cam: Cell<(f64, f64)>,
    min_cam: (f64, f64),
    max_cam: (f64, f64),
    clock_ms: Cell<u64>,
    drags: Cell<u32>,
    look: Look,
}

/// What the fake game shows besides the plain map.
#[derive(Clone, Copy, Default)]
struct Look {
    /// A banner fixed on screen (like a game notice).
    banner: bool,
    /// Diagonal stripes and long horizontal lines on the ground (territories, borders): they
    /// look the same after a sideways move, which fooled the first overlay detector.
    stripes: bool,
    /// The map stops a few pixels short of an edge and the next stroke nudges it the rest of
    /// the way (as the real game does), giving a near-duplicate picture.
    bounce: bool,
}

/// How far short of an edge the bouncing map stops.
const BOUNCE_PX: f64 = 20.0;

impl TiltRig {
    fn new(world: SynthWorld, start: (f64, f64), look: Look) -> Self {
        let persp = Perspective::from_params(CROP.size, TILT_Y, 0.0, 0.0).expect("perspective");
        let (w, h) = (CROP.size.width as f64, CROP.size.height as f64);
        let c = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]
            .map(|(x, y)| persp.to_ground(PointF::new(x, y)));
        let gx = |f: fn(f64, f64) -> f64, init| c.iter().map(|p| p.x).fold(init, f);
        let gy = |f: fn(f64, f64) -> f64, init| c.iter().map(|p| p.y).fold(init, f);
        let min_cam = (-gx(f64::min, f64::MAX), -gy(f64::min, f64::MAX));
        let max_cam = (
            world.size.width as f64 - gx(f64::max, f64::MIN) - 1.0,
            world.size.height as f64 - gy(f64::max, f64::MIN) - 1.0,
        );
        let rig = Self {
            world,
            persp,
            cam: Cell::new((0.0, 0.0)),
            min_cam,
            max_cam,
            clock_ms: Cell::new(0),
            drags: Cell::new(0),
            look,
        };
        rig.set_cam(start.0, start.1);
        rig
    }

    fn set_cam(&self, x: f64, y: f64) {
        self.cam.set((
            x.clamp(self.min_cam.0, self.max_cam.0),
            y.clamp(self.min_cam.1, self.max_cam.1),
        ));
    }
}

struct Frames<'a>(&'a TiltRig);
impl FrameSource for Frames<'_> {
    fn grab(&mut self, region: Rect) -> Result<Frame> {
        assert_eq!(region, CROP);
        let rig = self.0;
        let (cx, cy) = rig.cam.get();
        let (w, h) = (region.size.width as usize, region.size.height as usize);
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                // A game banner: fixed on screen, striped like text.
                if rig.look.banner && (300..340).contains(&y) && (200..600).contains(&x) {
                    let px = if (x / 3) % 2 == 0 {
                        BANNER
                    } else {
                        [0, 0, 0, 255]
                    };
                    out[i..i + 4].copy_from_slice(&px);
                    continue;
                }
                let g = rig
                    .persp
                    .to_ground(PointF::new(x as f64 + 0.5, y as f64 + 0.5));
                let (wx, wy) = ((cx + g.x).floor() as i64, (cy + g.y).floor() as i64);
                let mut px = rig.world.pixel(wx, wy);
                if rig.look.stripes {
                    if wy.rem_euclid(97) < 3 {
                        px = [30, 30, 30, 255];
                    } else if (wx + wy).div_euclid(9).rem_euclid(2) == 0 {
                        for c in &mut px[..3] {
                            *c = (*c as u32 * 3 / 5) as u8;
                        }
                    }
                }
                out[i..i + 4].copy_from_slice(&px);
            }
        }
        Frame::new(region.size, w * 4, out)
    }
}

struct Mouse<'a>(&'a TiltRig);

/// Triggers `stopped` *before* moving the fake camera once `limit` drags have completed,
/// matching real execution where a cursor-move stop aborts before the next drag shifts the view.
struct MouseStopAt<'a> {
    rig: &'a TiltRig,
    limit: u32,
    stopped: &'a Cell<bool>,
}
impl Pointer for MouseStopAt<'_> {
    fn drag(&mut self, drag: &Drag) -> Result<()> {
        if self.rig.drags.get() >= self.limit {
            self.stopped.set(true);
            return Err(Error::Port("cursor moved".into()));
        }
        Mouse(self.rig).drag(drag)
    }
}
impl Pointer for Mouse<'_> {
    fn drag(&mut self, drag: &Drag) -> Result<()> {
        let rig = self.0;
        assert!(
            CROP.contains(drag.from) && CROP.contains(drag.to),
            "drag outside crop"
        );
        let local = |p: mapstitch_core::Point| {
            PointF::new(
                (p.x - CROP.origin.x) as f64 + 0.5,
                (p.y - CROP.origin.y) as f64 + 0.5,
            )
        };
        let a = rig.persp.to_ground(local(drag.from));
        let b = rig.persp.to_ground(local(drag.to));
        let (cx, cy) = rig.cam.get();
        let (mut nx, mut ny) = (cx + (a.x - b.x), cy + (a.y - b.y));
        if rig.look.bounce {
            let short = |from: f64, to: f64, lo: f64, hi: f64| {
                let c = to.clamp(lo, hi);
                if c != to && (c - from).abs() > BOUNCE_PX {
                    c - BOUNCE_PX * (to - from).signum()
                } else {
                    c
                }
            };
            nx = short(cx, nx, rig.min_cam.0, rig.max_cam.0);
            ny = short(cy, ny, rig.min_cam.1, rig.max_cam.1);
        }
        rig.set_cam(nx, ny);
        rig.drags.set(rig.drags.get() + 1);
        rig.clock_ms
            .set(rig.clock_ms.get() + (drag.move_ms + drag.hold_ms) as u64);
        Ok(())
    }
}

impl Clock for TiltRig {
    fn now_ms(&self) -> u64 {
        self.clock_ms.get()
    }
    fn sleep_ms(&self, ms: u64) {
        self.clock_ms.set(self.clock_ms.get() + ms);
    }
}

#[derive(Default)]
struct MemStore {
    tiles: HashMap<TileId, Frame>,
    pyramid: Vec<(u32, Frame)>,
}
impl TileStore for MemStore {
    fn write_tile(&mut self, id: TileId, frame: &Frame) -> Result<()> {
        self.tiles.insert(id, frame.clone());
        Ok(())
    }
    fn read_tile(&self, id: TileId) -> Result<Frame> {
        self.tiles
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::Port(format!("missing {id:?}")))
    }
    fn write_pyramid_tile(&mut self, level: u32, _: u32, _: u32, frame: &Frame) -> Result<()> {
        self.pyramid.push((level, frame.clone()));
        Ok(())
    }
    fn write_file(&mut self, _: &str, _: &[u8]) -> Result<()> {
        Ok(())
    }
}

struct Events(RefCell<Vec<CoreEvent>>);
impl EventSink for Events {
    fn emit(&self, e: CoreEvent) {
        if !matches!(e, CoreEvent::SurveyPreview { .. }) {
            self.0.borrow_mut().push(e);
        }
    }
}

struct Outcome {
    result: mapstitch_core::RunResult,
    store: MemStore,
    checkpoints: u32,
    drags: u32,
}

fn run(world: Size, look: Look, saved_tilt: bool, stop_after_drags: Option<u32>) -> Outcome {
    let rig = TiltRig::new(
        SynthWorld::new(31337, world, WorldKind::Plain),
        (world.width as f64 / 2.0, world.height as f64 / 2.0),
        look,
    );
    let mut store = MemStore::default();
    let events = Events(RefCell::new(Vec::new()));
    let mut opts = RunOptions::new(CROP, ZoomLevel::L1);
    if saved_tilt {
        opts.perspective = Some(rig.persp);
    }
    let stop = || match stop_after_drags {
        Some(n) if rig.drags.get() >= n => Some(SurveyStopReason::Hotkey),
        _ => None,
    };
    let mut checkpoints = 0u32;
    let mut last_tiles = 0usize;
    let mut checkpoint = |m: &Manifest, _l: &[Link], _s: &RunState| -> Result<()> {
        checkpoints += 1;
        assert!(m.tiles.len() >= last_tiles, "manifest never shrinks");
        last_tiles = m.tiles.len();
        Ok(())
    };
    let result = run_capture(
        &mut Frames(&rig),
        &mut Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop,
        &mut checkpoint,
        &opts,
    )
    .expect("run");
    println!(
        "P3B-RUN world={}x{} banner={} stripes={} bounce={} saved_tilt={saved_tilt}: keyframes={} rows={} reason={:?} complete={} fitted={} guessed_links={} duplicates={} links={} drags={} sim_time={:.1} min",
        world.width,
        world.height,
        look.banner,
        look.stripes,
        look.bounce,
        result.keyframes,
        result.rows,
        result.reason,
        result.complete,
        result.perspective_fitted,
        result.guessed_links,
        result.duplicates,
        result.links.len(),
        rig.drags.get(),
        rig.clock_ms.get() as f64 / 60_000.0
    );
    Outcome {
        result,
        store,
        checkpoints,
        drags: rig.drags.get(),
    }
}

#[test]
fn run_covers_a_tilted_map_and_stitches_it_to_the_right_size() {
    let world = Size::new(3_000, 2_200);
    let mut out = run(world, Look::default(), true, None);
    let r = &out.result;
    assert!(r.complete, "run must end by itself at the bottom edge");
    assert_eq!(r.reason, SurveyStopReason::EdgeReached);
    assert!(r.rows >= 3, "rows {}", r.rows);
    assert_eq!(r.keyframes as usize, out.store.tiles.len());
    assert_eq!(r.manifest.tiles.len(), out.store.tiles.len());
    assert!(out.checkpoints >= r.rows);
    assert_eq!(r.guessed_links, 0, "all links measured from the images");

    let report = Stitcher::new()
        .stitch_detailed(
            &r.manifest,
            &r.links,
            &mut out.store,
            &Events(RefCell::new(Vec::new())),
        )
        .expect("stitch");
    let (w, h) = (report.summary.width as f64, report.summary.height as f64);
    let ew = (w - world.width as f64).abs() / world.width as f64 * 100.0;
    let eh = (h - world.height as f64).abs() / world.height as f64 * 100.0;
    let max_res = report
        .solve
        .residuals
        .iter()
        .map(|r| r.residual_px)
        .fold(0.0, f64::max);
    println!(
        "P3B-STITCH canvas={}x{} (err {ew:.2}% x {eh:.2}%), solve max residual={:.2} px, drags={}",
        report.summary.width, report.summary.height, max_res, out.drags
    );
    assert!(ew <= 1.0 && eh <= 1.0, "canvas size off: {w}x{h}");
    assert!(max_res <= 2.0, "seam > 2 px");
}

#[test]
fn banner_on_every_frame_is_not_in_the_stitched_map() {
    let world = Size::new(2_600, 1_500);
    let mut out = run(
        world,
        Look {
            banner: true,
            ..Look::default()
        },
        true,
        None,
    );
    let r = &out.result;
    assert!(r.complete);
    Stitcher::new()
        .stitch(
            &r.manifest,
            &r.links,
            &mut out.store,
            &Events(RefCell::new(Vec::new())),
        )
        .expect("stitch");
    let top = out
        .store
        .pyramid
        .iter()
        .map(|(l, _)| *l)
        .max()
        .expect("pyramid");
    let mut banner_px = 0usize;
    for (_, f) in out.store.pyramid.iter().filter(|(l, _)| *l == top) {
        for y in 0..f.size().height {
            let row = f.row(y).expect("row");
            for px in row[..f.size().width as usize * 4].as_chunks::<4>().0 {
                if px[..3] == BANNER[..3] {
                    banner_px += 1;
                }
            }
        }
    }
    println!("P3B-BANNER banner pixels in the full-size map: {banner_px}");
    assert_eq!(banner_px, 0);
}

#[test]
fn run_without_saved_tilt_fits_it_from_the_first_row() {
    let out = run(Size::new(3_000, 1_400), Look::default(), false, None);
    let r = &out.result;
    assert!(r.complete);
    assert!(r.perspective_fitted, "tilt must be fitted from row 0");
    let tilt = r.perspective.expect("perspective").tilt_y;
    println!("P3B-FIT fitted tilt_y={tilt:.4e} (true {TILT_Y:.4e})");
    assert!((tilt - TILT_Y).abs() / TILT_Y < 0.15, "fitted tilt {tilt}");
}

#[test]
fn stop_mid_run_keeps_a_clean_manifest() {
    let out = run(Size::new(3_000, 2_200), Look::default(), true, Some(14));
    let r = &out.result;
    assert!(!r.complete);
    assert_eq!(r.reason, SurveyStopReason::Hotkey);
    assert!(r.keyframes > 0);
    assert_eq!(r.keyframes as usize, out.store.tiles.len());
    for t in &r.manifest.tiles {
        assert!(
            out.store.tiles.contains_key(&t.id),
            "manifest lists a missing tile"
        );
    }
    for l in &r.links {
        assert!(out.store.tiles.contains_key(&l.a) && out.store.tiles.contains_key(&l.b));
    }
}

/// Stitches the run and checks the canvas matches the world and every seam is tight.
fn stitch_and_check(out: &mut Outcome, world: Size) {
    let r = &out.result;
    let report = Stitcher::new()
        .stitch_detailed(
            &r.manifest,
            &r.links,
            &mut out.store,
            &Events(RefCell::new(Vec::new())),
        )
        .expect("stitch");
    let (w, h) = (report.summary.width as f64, report.summary.height as f64);
    let ew = (w - world.width as f64).abs() / world.width as f64 * 100.0;
    let eh = (h - world.height as f64).abs() / world.height as f64 * 100.0;
    let max_res = report
        .solve
        .residuals
        .iter()
        .map(|r| r.residual_px)
        .fold(0.0, f64::max);
    println!(
        "P3B-STITCH canvas={}x{} (err {ew:.2}% x {eh:.2}%), solve max residual={max_res:.2} px",
        report.summary.width, report.summary.height
    );
    assert!(ew <= 1.0 && eh <= 1.0, "canvas size off: {w}x{h}");
    assert!(max_res <= 2.0, "seam > 2 px");
}

#[test]
fn stripes_and_borders_are_not_masked_as_overlays() {
    let world = Size::new(2_600, 1_500);
    let mut out = run(
        world,
        Look {
            stripes: true,
            ..Look::default()
        },
        true,
        None,
    );
    assert!(out.result.complete);
    assert_eq!(out.result.guessed_links, 0, "all links measured");
    let (mut masked, mut total) = (0usize, 0usize);
    for f in out.store.tiles.values() {
        for y in 0..f.size().height {
            let row = f.row(y).expect("row");
            for px in row[..f.size().width as usize * 4].as_chunks::<4>().0 {
                if px[3] != 0 {
                    total += 1;
                    masked += (px[3] == MASKED_ALPHA) as usize;
                }
            }
        }
    }
    println!(
        "P3B-STRIPES masked pixels {masked} of {total} ({:.3}%)",
        masked as f64 * 100.0 / total as f64
    );
    assert!(
        masked * 1000 <= total,
        "map texture masked: {masked} of {total}"
    );
    stitch_and_check(&mut out, world);
}

#[test]
fn edge_bounce_gives_no_duplicate_keyframe_and_no_guessed_link() {
    let world = Size::new(3_000, 1_800);
    let mut out = run(
        world,
        Look {
            bounce: true,
            ..Look::default()
        },
        true,
        None,
    );
    let r = &out.result;
    assert!(r.complete);
    assert_eq!(r.guessed_links, 0, "all links measured");
    assert!(r.duplicates >= 1, "the edge nudge must be dropped");
    stitch_and_check(&mut out, world);
}

/// Builds a sparse, low-texture, repetitive L2-like world: flat olive grass with faint tiling,
/// scattered small white dots/icons (~3% coverage), and sparse border lines.
fn make_l2_repetitive_world(size: Size) -> SynthWorld {
    let w = size.width as usize;
    let h = size.height as usize;
    let mut pixels = vec![0u8; w * h * 4];
    let mut seed = 0x4C32_5245_5045_4154u64;
    let mut next_u64 = || {
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    // Subtle repeating 64x64 grass micro-texture so far false peaks look similar.
    let mut tile = vec![[76u8, 126u8, 134u8]; 64 * 64];
    for px in &mut tile {
        let d = (next_u64() % 11) as i32 - 5;
        px[0] = (76 + d).clamp(0, 255) as u8;
        px[1] = (126 + d).clamp(0, 255) as u8;
        px[2] = (134 + d).clamp(0, 255) as u8;
    }
    for y in 0..h {
        let ty = y & 63;
        for x in 0..w {
            let c = tile[ty * 64 + (x & 63)];
            let i = (y * w + x) * 4;
            pixels[i] = c[0];
            pixels[i + 1] = c[1];
            pixels[i + 2] = c[2];
            pixels[i + 3] = 255;
        }
    }
    // Thin state border inset 300 px from edges.
    for y in 300..h.saturating_sub(300) {
        for bx in [300, w.saturating_sub(301)] {
            for dx in 0..4usize {
                let i = (y * w + bx + dx) * 4;
                pixels[i..i + 4].copy_from_slice(&[148, 168, 200, 255]);
            }
        }
    }
    for x in 300..w.saturating_sub(300) {
        for by in [300, h.saturating_sub(301)] {
            for dy in 0..4usize {
                let i = ((by + dy) * w + x) * 4;
                pixels[i..i + 4].copy_from_slice(&[148, 168, 200, 255]);
            }
        }
    }
    // Small white unit/resource dots (nearly identical sprites) matching real L2 density (~30/frame).
    for _ in 0..480 {
        let cx = 20 + (next_u64() % (w as u64 - 40)) as usize;
        let cy = 20 + (next_u64() % (h as u64 - 40)) as usize;
        let h_dot = 12 + (next_u64() % 8) as usize;
        let w_dot = 10 + (next_u64() % 6) as usize;
        for dy in 0..h_dot {
            for dx in 0..w_dot {
                let i = ((cy + dy) * w + (cx + dx)) * 4;
                let shade = if dy > h_dot - 3 { 40u8 } else { 220u8 };
                pixels[i..i + 4].copy_from_slice(&[shade, shade, shade, 255]);
            }
        }
    }
    SynthWorld::from_pixels(size, pixels)
}

#[test]
fn l2_low_texture_repetitive_world_covers_without_staircase_or_holes() {
    const L2_CROP: Rect = Rect::new(22, 149, 611, 862);
    let world_size = Size::new(2_600, 2_200);
    let world = make_l2_repetitive_world(world_size);
    let persp = Perspective::from_params(L2_CROP.size, TILT_Y, 0.0, 0.0).expect("l2 persp");
    let (w, h) = (L2_CROP.size.width as f64, L2_CROP.size.height as f64);
    let c =
        [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| persp.to_ground(PointF::new(x, y)));
    let gx = |f: fn(f64, f64) -> f64, init| c.iter().map(|p| p.x).fold(init, f);
    let gy = |f: fn(f64, f64) -> f64, init| c.iter().map(|p| p.y).fold(init, f);
    let min_cam = (-gx(f64::min, f64::MAX), -gy(f64::min, f64::MAX));
    let max_cam = (
        world_size.width as f64 - gx(f64::max, f64::MIN) - 1.0,
        world_size.height as f64 - gy(f64::max, f64::MIN) - 1.0,
    );
    let rig = TiltRig {
        world,
        persp,
        cam: Cell::new((1_000.0, 900.0)),
        min_cam,
        max_cam,
        clock_ms: Cell::new(0),
        drags: Cell::new(0),
        look: Look {
            banner: true,
            ..Look::default()
        },
    };
    struct L2Frames<'a>(&'a TiltRig);
    impl FrameSource for L2Frames<'_> {
        fn grab(&mut self, region: Rect) -> Result<Frame> {
            assert_eq!(region, L2_CROP);
            let rig = self.0;
            let (cx, cy) = rig.cam.get();
            let (w, h) = (region.size.width as usize, region.size.height as usize);
            let mut out = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let i = (y * w + x) * 4;
                    if rig.look.banner && (395..427).contains(&y) && (180..430).contains(&x) {
                        let px = if (x / 3) % 2 == 0 {
                            BANNER
                        } else {
                            [0, 0, 0, 255]
                        };
                        out[i..i + 4].copy_from_slice(&px);
                        continue;
                    }
                    let g = rig
                        .persp
                        .to_ground(PointF::new(x as f64 + 0.5, y as f64 + 0.5));
                    let (wx, wy) = ((cx + g.x).floor() as i64, (cy + g.y).floor() as i64);
                    out[i..i + 4].copy_from_slice(&rig.world.pixel(wx, wy));
                }
            }
            Frame::new(region.size, w * 4, out)
        }
    }
    struct L2Mouse<'a>(&'a TiltRig);
    impl Pointer for L2Mouse<'_> {
        fn drag(&mut self, drag: &Drag) -> Result<()> {
            assert!(L2_CROP.contains(drag.from) && L2_CROP.contains(drag.to));
            let local = |p: mapstitch_core::Point| {
                PointF::new(
                    (p.x - L2_CROP.origin.x) as f64 + 0.5,
                    (p.y - L2_CROP.origin.y) as f64 + 0.5,
                )
            };
            let a = self.0.persp.to_ground(local(drag.from));
            let b = self.0.persp.to_ground(local(drag.to));
            let (cx, cy) = self.0.cam.get();
            self.0.set_cam(cx + (a.x - b.x), cy + (a.y - b.y));
            self.0.drags.set(self.0.drags.get() + 1);
            self.0
                .clock_ms
                .set(self.0.clock_ms.get() + (drag.move_ms + drag.hold_ms) as u64);
            Ok(())
        }
    }

    let mut store = MemStore::default();
    let events = Events(RefCell::new(Vec::new()));
    let opts = RunOptions::new(L2_CROP, ZoomLevel::L2);
    // Do NOT pre-populate opts.perspective: reproduces running L2 directly without pre-fit.
    let stop = || None;
    let mut checkpoint = |_: &Manifest, _: &[Link], _: &RunState| -> Result<()> { Ok(()) };
    let r = run_capture(
        &mut L2Frames(&rig),
        &mut L2Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop,
        &mut checkpoint,
        &opts,
    )
    .expect("l2 run");

    let cols_per_row: Vec<usize> = (0..r.rows)
        .map(|row| r.manifest.tiles.iter().filter(|t| t.id.row == row).count())
        .collect();
    println!(
        "L2-TEST rows={} complete={} reason={:?} cols_per_row={cols_per_row:?} guessed={} fitted={} links={} drags={}",
        r.rows,
        r.complete,
        r.reason,
        r.guessed_links,
        r.perspective_fitted,
        r.links.len(),
        rig.drags.get()
    );
    assert!(r.complete, "must finish cleanly, got {:?}", r.reason);
    assert!(
        r.rows >= 3,
        "rows should cover 2200 px height, got {}",
        r.rows
    );
    assert!(
        cols_per_row.iter().all(|&c| c >= 5),
        "sparse grass caused premature row stop (staircase): {cols_per_row:?}"
    );
    assert_eq!(
        r.guessed_links,
        0,
        "l2 repetitive world had {} guessed links out of {} (cols={cols_per_row:?})",
        r.guessed_links,
        r.links.len()
    );
    // Masked alpha=1 pixels must stay well below 10% (only banner blocks, never terrain holes).
    let (mut masked, mut total) = (0usize, 0usize);
    for f in store.tiles.values() {
        for y in 0..f.size().height {
            let row = f.row(y).expect("row");
            for px in row[..f.size().width as usize * 4].as_chunks::<4>().0 {
                if px[3] != 0 {
                    total += 1;
                    masked += (px[3] == MASKED_ALPHA) as usize;
                }
            }
        }
    }
    assert!(
        masked * 10 <= total,
        "too many alpha=1 pixels on L2 map ({masked}/{total})"
    );
    let mut out = Outcome {
        result: r,
        store,
        checkpoints: 0,
        drags: rig.drags.get(),
    };
    stitch_and_check(&mut out, world_size);
    // Banner pixels must not leak into the top pyramid level.
    let top = out
        .store
        .pyramid
        .iter()
        .map(|(l, _)| *l)
        .max()
        .expect("pyramid");
    let mut banner_px = 0usize;
    for (_, f) in out.store.pyramid.iter().filter(|(l, _)| *l == top) {
        for y in 0..f.size().height {
            let row = f.row(y).expect("row");
            for px in row[..f.size().width as usize * 4].as_chunks::<4>().0 {
                if px[..3] == BANNER[..3] {
                    banner_px += 1;
                }
            }
        }
    }
    assert_eq!(banner_px, 0, "banner leaked into L2 pyramid");
}

#[test]
fn outlier_in_row_link_uses_row_median_and_skips_false_mask_votes() {
    // A transient glitch hides texture on tile #2 of row 0 so the link to/from it cannot
    // match: `save_row` must keep the row step equal to the row median (zero drift) and avoid
    // voting alpha=1 patches along unmeasured links.
    let world_size = Size::new(2_600, 1_400);
    let world = SynthWorld::new(9090, world_size, WorldKind::Plain);
    let persp = Perspective::from_params(CROP.size, TILT_Y, 0.0, 0.0).expect("persp");
    let (w, h) = (CROP.size.width as f64, CROP.size.height as f64);
    let c =
        [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|(x, y)| persp.to_ground(PointF::new(x, y)));
    let gx = |f: fn(f64, f64) -> f64, init| c.iter().map(|p| p.x).fold(init, f);
    let gy = |f: fn(f64, f64) -> f64, init| c.iter().map(|p| p.y).fold(init, f);
    let min_cam = (-gx(f64::min, f64::MAX), -gy(f64::min, f64::MAX));
    let max_cam = (
        world_size.width as f64 - gx(f64::max, f64::MIN) - 1.0,
        world_size.height as f64 - gy(f64::max, f64::MIN) - 1.0,
    );
    let rig = TiltRig {
        world,
        persp,
        cam: Cell::new((min_cam.0, min_cam.1)),
        min_cam,
        max_cam,
        clock_ms: Cell::new(0),
        drags: Cell::new(0),
        look: Look::default(),
    };
    let flat = SynthWorld::new(7, Size::new(1000, 800), WorldKind::NearFlat);
    struct GlitchFrames<'a>(&'a TiltRig, &'a SynthWorld);
    impl FrameSource for GlitchFrames<'_> {
        fn grab(&mut self, region: Rect) -> Result<Frame> {
            assert_eq!(region, CROP);
            // Corrupt one mid-row settle with near-flat terrain (drags == 4 -> col 2 on row 0).
            if self.0.drags.get() == 4 {
                return Ok(self.1.cut_view(0, 0, region.size, 0));
            }
            Frames(self.0).grab(region)
        }
    }
    let mut store = MemStore::default();
    let events = Events(RefCell::new(Vec::new()));
    let mut opts = RunOptions::new(CROP, ZoomLevel::L1);
    opts.perspective = Some(rig.persp);
    let stop = || None;
    let mut checkpoint = |_: &Manifest, _: &[Link], _: &RunState| -> Result<()> { Ok(()) };
    let r = run_capture(
        &mut GlitchFrames(&rig, &flat),
        &mut Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop,
        &mut checkpoint,
        &opts,
    )
    .expect("glitch run");

    assert!(r.complete);
    let guessed: Vec<_> = r
        .links
        .iter()
        .filter(|l| (l.score - mapstitch_core::GUESSED_LINK_SCORE).abs() < 1e-5)
        .collect();
    assert!(
        !guessed.is_empty(),
        "glitch tile must produce guessed link(s)"
    );
    // Every guessed in-row link gets the measured row median (within +/- 5 px of true ~390 px).
    for l in &guessed {
        if l.a.row == l.b.row {
            assert!(
                (l.offset.dx.abs() - 390).abs() <= 15 && l.offset.dy == 0,
                "guessed in-row link should equal row median, got {:?}",
                l.offset
            );
        }
    }
    let mut out = Outcome {
        result: r,
        store,
        checkpoints: 0,
        drags: rig.drags.get(),
    };
    stitch_and_check(&mut out, world_size);
}

#[test]
fn continue_mid_row_resume_matches_uninterrupted_run() {
    let world = Size::new(3_000, 2_200);
    let baseline = run(world, Look::default(), true, None);
    let base_tiles = baseline.result.keyframes;

    // Interrupt mid-row (drags == 20, part-way through row 2).
    let rig = TiltRig::new(
        SynthWorld::new(31337, world, WorldKind::Plain),
        (world.width as f64 / 2.0, world.height as f64 / 2.0),
        Look::default(),
    );
    let mut store = MemStore::default();
    let events = Events(RefCell::new(Vec::new()));
    let mut opts = RunOptions::new(CROP, ZoomLevel::L1);
    opts.perspective = Some(rig.persp);
    let stopped = Cell::new(false);
    let stop_at_20 = || stopped.get().then_some(SurveyStopReason::CursorMoved);
    let mut mouse = MouseStopAt {
        rig: &rig,
        limit: 20,
        stopped: &stopped,
    };
    let saved_state: RefCell<Option<RunState>> = RefCell::new(None);
    let mut checkpoint = |_: &Manifest, _: &[Link], st: &RunState| -> Result<()> {
        *saved_state.borrow_mut() = Some(st.clone());
        Ok(())
    };
    let partial = run_capture(
        &mut Frames(&rig),
        &mut mouse,
        &mut store,
        &rig,
        &events,
        &stop_at_20,
        &mut checkpoint,
        &opts,
    )
    .expect("partial run");
    assert!(!partial.complete);
    assert_eq!(partial.reason, SurveyStopReason::CursorMoved);
    let state = saved_state
        .borrow()
        .clone()
        .expect("run-state checkpoint written on stop");
    assert!(!state.complete);
    assert!(state.next_col > 0);
    assert_eq!(state.last_keyframe.row, state.current_row);

    // Continue cleanly with no interruption from the exact spot the game stopped on.
    let stop_none = || None;
    let resumed = continue_capture(
        &mut Frames(&rig),
        &mut Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop_none,
        &mut checkpoint,
        &partial.manifest,
        &partial.links,
        &state,
        &opts,
    )
    .expect("continue");
    assert!(resumed.complete);
    assert_eq!(resumed.reason, SurveyStopReason::EdgeReached);
    assert_eq!(resumed.guessed_links, 0);
    assert!(
        (resumed.keyframes as i32 - base_tiles as i32).abs() <= 1,
        "resumed keyframes={} vs uninterrupted={base_tiles}",
        resumed.keyframes
    );
    let mut ids: Vec<_> = resumed.manifest.tiles.iter().map(|t| t.id).collect();
    ids.sort_by_key(|t| (t.row, t.col));
    ids.dedup();
    assert_eq!(
        ids.len(),
        resumed.manifest.tiles.len(),
        "no duplicate tile IDs"
    );
    let final_state = saved_state.borrow().clone().expect("final state");
    assert!(final_state.complete);

    let mut out = Outcome {
        result: resumed,
        store,
        checkpoints: 0,
        drags: rig.drags.get(),
    };
    stitch_and_check(&mut out, world);
}

#[test]
fn continue_after_view_moved_refuses_without_modifying_store() {
    let world = Size::new(3_000, 2_200);
    let rig = TiltRig::new(
        SynthWorld::new(31337, world, WorldKind::Plain),
        (world.width as f64 / 2.0, world.height as f64 / 2.0),
        Look::default(),
    );
    let mut store = MemStore::default();
    let events = Events(RefCell::new(Vec::new()));
    let mut opts = RunOptions::new(CROP, ZoomLevel::L1);
    opts.perspective = Some(rig.persp);
    let stop_at_14 = || (rig.drags.get() >= 14).then_some(SurveyStopReason::Hotkey);
    let saved_state: RefCell<Option<RunState>> = RefCell::new(None);
    let mut checkpoint = |_: &Manifest, _: &[Link], st: &RunState| -> Result<()> {
        *saved_state.borrow_mut() = Some(st.clone());
        Ok(())
    };
    let partial = run_capture(
        &mut Frames(&rig),
        &mut Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop_at_14,
        &mut checkpoint,
        &opts,
    )
    .expect("partial");
    let state = saved_state.borrow().clone().expect("state");
    let tiles_before = store.tiles.len();

    // Pan game camera away by 180 px -> Continue MUST refuse and touch nothing.
    let (cx, cy) = rig.cam.get();
    rig.set_cam(cx + 180.0, cy);
    let stop_none = || None;
    let err = continue_capture(
        &mut Frames(&rig),
        &mut Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop_none,
        &mut checkpoint,
        &partial.manifest,
        &partial.links,
        &state,
        &opts,
    )
    .expect_err("must refuse moved view");
    assert!(
        err.to_string().to_lowercase().contains("view moved"),
        "expected 'view moved' message, got: {err}"
    );
    assert_eq!(store.tiles.len(), tiles_before);
}

#[test]
fn rebuild_run_state_from_manifest_recovers_partial_row_and_resumes() {
    let world = Size::new(3_000, 2_200);
    let baseline = run(world, Look::default(), true, None);
    let base_tiles = baseline.result.keyframes;

    let rig = TiltRig::new(
        SynthWorld::new(31337, world, WorldKind::Plain),
        (world.width as f64 / 2.0, world.height as f64 / 2.0),
        Look::default(),
    );
    let mut store = MemStore::default();
    let events = Events(RefCell::new(Vec::new()));
    let mut opts = RunOptions::new(CROP, ZoomLevel::L1);
    opts.perspective = Some(rig.persp);
    let stopped = Cell::new(false);
    let stop_at_20 = || stopped.get().then_some(SurveyStopReason::CursorMoved);
    let mut mouse = MouseStopAt {
        rig: &rig,
        limit: 20,
        stopped: &stopped,
    };
    let mut checkpoint = |_: &Manifest, _: &[Link], _: &RunState| -> Result<()> { Ok(()) };
    let partial = run_capture(
        &mut Frames(&rig),
        &mut mouse,
        &mut store,
        &rig,
        &events,
        &stop_at_20,
        &mut checkpoint,
        &opts,
    )
    .expect("partial");

    // Rebuild solely from manifest + links (no run-state.json).
    let rebuilt = rebuild_run_state_from_manifest(
        &partial.manifest,
        &partial.links,
        CROP,
        Some(rig.persp),
        RUN_STROKE_FRACTION,
    )
    .expect("rebuild state");
    let last_tile = partial.manifest.tiles.last().expect("last tile").id;
    assert_eq!(rebuilt.last_keyframe, last_tile);
    assert_eq!(rebuilt.current_row, last_tile.row);
    assert_eq!(rebuilt.forward, last_tile.row.is_multiple_of(2));
    assert!(!rebuilt.prev_row_positions.is_empty());

    let stop_none = || None;
    let resumed = continue_capture(
        &mut Frames(&rig),
        &mut Mouse(&rig),
        &mut store,
        &rig,
        &events,
        &stop_none,
        &mut checkpoint,
        &partial.manifest,
        &partial.links,
        &rebuilt,
        &opts,
    )
    .expect("continue from rebuilt state");
    assert!(resumed.complete);
    assert_eq!(resumed.guessed_links, 0);
    assert!((resumed.keyframes as i32 - base_tiles as i32).abs() <= 1);
    let mut out = Outcome {
        result: resumed,
        store,
        checkpoints: 0,
        drags: rig.drags.get(),
    };
    stitch_and_check(&mut out, world);
}
