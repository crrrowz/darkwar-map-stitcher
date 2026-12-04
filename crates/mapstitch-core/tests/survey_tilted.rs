//! Survey passes on a tilted (perspective) camera like the real game.
//!
//! The owner's first live survey stopped after 1-3 strokes: raw tilted frames shift by a different
//! amount at the top and the bottom of the crop, so a full stroke never matches confidently and the
//! pass ends as "edge or unsure". The survey must rectify frames with the saved perspective first.

mod common;

use std::cell::{Cell, RefCell};

use common::{SynthWorld, WorldKind};
use mapstitch_core::{
    Clock, CoreEvent, Drag, EventSink, Frame, FrameSource, Perspective, PointF, Pointer, Rect,
    Result, Size, SurveyAxis, SurveyPassOptions, SurveyStopReason, run_survey_pass,
};

/// Real L1 calibration on the owner's PC: crop 869 x 672 at (22, 149), tilt_y ~ 1.8e-4.
const CROP: Rect = Rect::new(22, 149, 869, 672);
const TILT_Y: f64 = 1.8e-4;

/// Fake game whose camera looks at a flat synthetic world through a tilted homography.
/// Camera position is in ground pixels; a drag keeps the ground point under the cursor.
struct TiltRig {
    world: SynthWorld,
    persp: Perspective,
    cam_x: Cell<f64>,
    cam_y: Cell<f64>,
    min_cam: (f64, f64),
    max_cam: (f64, f64),
    clock_ms: Cell<u64>,
    drags: Cell<u32>,
}

impl TiltRig {
    fn new(world: SynthWorld, start: (f64, f64)) -> Self {
        let persp = Perspective::from_params(CROP.size, TILT_Y, 0.0, 0.0).expect("perspective");
        let (w, h) = (CROP.size.width as f64, CROP.size.height as f64);
        let corners = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]
            .map(|(x, y)| persp.to_ground(PointF::new(x, y)));
        let gmin_x = corners.iter().map(|p| p.x).fold(f64::MAX, f64::min);
        let gmax_x = corners.iter().map(|p| p.x).fold(f64::MIN, f64::max);
        let gmin_y = corners.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        let gmax_y = corners.iter().map(|p| p.y).fold(f64::MIN, f64::max);
        let min_cam = (-gmin_x, -gmin_y);
        let max_cam = (
            world.size.width as f64 - gmax_x - 1.0,
            world.size.height as f64 - gmax_y - 1.0,
        );
        let rig = Self {
            world,
            persp,
            cam_x: Cell::new(0.0),
            cam_y: Cell::new(0.0),
            min_cam,
            max_cam,
            clock_ms: Cell::new(0),
            drags: Cell::new(0),
        };
        rig.set_cam(start.0, start.1);
        rig
    }

    fn set_cam(&self, x: f64, y: f64) {
        self.cam_x.set(x.clamp(self.min_cam.0, self.max_cam.0));
        self.cam_y.set(y.clamp(self.min_cam.1, self.max_cam.1));
    }

    fn local(&self, p: mapstitch_core::Point) -> PointF {
        PointF::new(
            (p.x - CROP.origin.x) as f64 + 0.5,
            (p.y - CROP.origin.y) as f64 + 0.5,
        )
    }
}

struct TiltFrames<'a>(&'a TiltRig);
impl FrameSource for TiltFrames<'_> {
    fn grab(&mut self, region: Rect) -> Result<Frame> {
        assert_eq!(region, CROP);
        let rig = self.0;
        let (w, h) = (region.size.width as usize, region.size.height as usize);
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let g = rig
                    .persp
                    .to_ground(PointF::new(x as f64 + 0.5, y as f64 + 0.5));
                let px = rig.world.pixel(
                    (rig.cam_x.get() + g.x).floor() as i64,
                    (rig.cam_y.get() + g.y).floor() as i64,
                );
                let i = (y * w + x) * 4;
                out[i..i + 4].copy_from_slice(&px);
            }
        }
        Frame::new(region.size, w * 4, out)
    }
}

struct TiltPointer<'a>(&'a TiltRig);
impl Pointer for TiltPointer<'_> {
    fn drag(&mut self, drag: &Drag) -> Result<()> {
        let rig = self.0;
        assert!(CROP.contains(drag.from) && CROP.contains(drag.to));
        let a = rig.persp.to_ground(rig.local(drag.from));
        let b = rig.persp.to_ground(rig.local(drag.to));
        rig.set_cam(rig.cam_x.get() + (a.x - b.x), rig.cam_y.get() + (a.y - b.y));
        rig.drags.set(rig.drags.get() + 1);
        rig.clock_ms
            .set(rig.clock_ms.get() + drag.move_ms as u64 + drag.hold_ms as u64);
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

struct NoEvents(RefCell<u32>);
impl EventSink for NoEvents {
    fn emit(&self, _event: CoreEvent) {
        *self.0.borrow_mut() += 1;
    }
}

fn run(
    axis: SurveyAxis,
    world_size: Size,
    start: (f64, f64),
    rectify: bool,
) -> (u32, u32, SurveyStopReason, bool) {
    let rig = TiltRig::new(SynthWorld::new(4242, world_size, WorldKind::Plain), start);
    let mut opts = SurveyPassOptions::new(CROP, axis);
    if rectify {
        opts.perspective = Some(rig.persp);
    }
    let events = NoEvents(RefCell::new(0));
    let stop_none = || None;
    let res = run_survey_pass(
        &mut TiltFrames(&rig),
        &mut TiltPointer(&rig),
        &rig,
        &events,
        &stop_none,
        None,
        &opts,
    )
    .expect("survey pass");
    println!(
        "SURVEY-TILT {axis:?} rectify={rectify}: total_px={} strokes={} reason={:?} partial={}",
        res.total_px, res.strokes, res.reason, res.partial
    );
    (res.total_px, res.strokes, res.reason, res.partial)
}

#[test]
fn tilted_width_pass_reaches_the_far_edge_when_rectified() {
    let world = Size::new(4_200, 1_400);
    let (total, strokes, reason, partial) = run(SurveyAxis::Width, world, (1_500.0, 200.0), true);
    assert_eq!(reason, SurveyStopReason::EdgeReached);
    assert!(!partial);
    assert!(strokes >= 8, "expected a full pass, got {strokes} strokes");
    let err = (total as f64 - world.width as f64).abs() / world.width as f64 * 100.0;
    assert!(
        err <= 1.0,
        "width {total} vs {} (err {err:.2}%)",
        world.width
    );
}

#[test]
fn tilted_height_pass_reaches_the_far_edge_when_rectified() {
    let world = Size::new(1_400, 3_600);
    let (total, strokes, reason, partial) = run(SurveyAxis::Height, world, (200.0, 1_300.0), true);
    assert_eq!(reason, SurveyStopReason::EdgeReached);
    assert!(!partial);
    assert!(strokes >= 6, "expected a full pass, got {strokes} strokes");
    let err = (total as f64 - world.height as f64).abs() / world.height as f64 * 100.0;
    assert!(
        err <= 1.0,
        "height {total} vs {} (err {err:.2}%)",
        world.height
    );
}

/// Without a perspective the owner's bug was a stop after 1-3 strokes. Now the pass must still
/// cross the whole map and stop only where the picture stops changing (total may be estimated).
#[test]
fn tilted_width_pass_without_perspective_still_reaches_the_far_edge() {
    let world = Size::new(4_200, 1_400);
    let (total, strokes, reason, _partial) = run(SurveyAxis::Width, world, (1_500.0, 200.0), false);
    assert_eq!(reason, SurveyStopReason::EdgeReached);
    assert!(strokes >= 8, "expected a full pass, got {strokes} strokes");
    let err = (total as f64 - world.width as f64).abs() / world.width as f64 * 100.0;
    assert!(
        err <= 5.0,
        "width {total} vs {} (err {err:.2}%)",
        world.width
    );
}
