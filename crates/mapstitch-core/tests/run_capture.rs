//! P3B end-to-end: one Run on a fake tilted game -> keyframes -> links -> stitched pyramid.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use common::{SynthWorld, WorldKind};
use mapstitch_core::{
    Clock, CoreEvent, Drag, Error, EventSink, Frame, FrameSource, Link, MASKED_ALPHA, Manifest,
    Perspective, PointF, Pointer, Rect, Result, RunOptions, Size, Stitcher, SurveyStopReason,
    TileId, TileStore, ZoomLevel, run_capture,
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
    let mut checkpoint = |m: &Manifest, _l: &[Link]| -> Result<()> {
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
    assert_eq!(out.checkpoints, r.rows);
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
