mod common;

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::{SynthWorld, WorldKind};
use mapstitch_core::{
    Clock, CoreEvent, Drag, EventSink, Frame, FrameSource, Pointer, Rect, Result, Size, SurveyAxis,
    SurveyPassOptions, SurveyStopReason, run_survey_pass,
};

struct FakeRig {
    world: SynthWorld,
    cam_x: Cell<i32>,
    cam_y: Cell<i32>,
    crop: Rect,
    clock_ms: Cell<u64>,
    drags: RefCell<Vec<Drag>>,
    stop_after_drags: Option<usize>,
    stop_flag: Arc<AtomicBool>,
    return_flat_after_drags: Option<usize>,
    flat_world: Option<SynthWorld>,
}

impl FakeRig {
    fn new(world: SynthWorld, start_x: i32, start_y: i32, crop: Rect) -> Self {
        Self {
            world,
            cam_x: Cell::new(start_x),
            cam_y: Cell::new(start_y),
            crop,
            clock_ms: Cell::new(0),
            drags: RefCell::new(Vec::new()),
            stop_after_drags: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            return_flat_after_drags: None,
            flat_world: None,
        }
    }

    fn max_x(&self) -> i32 {
        (self.world.size.width as i32 - self.crop.size.width as i32).max(0)
    }

    fn max_y(&self) -> i32 {
        (self.world.size.height as i32 - self.crop.size.height as i32).max(0)
    }
}

struct RigFrames<'a>(&'a FakeRig);
impl FrameSource for RigFrames<'_> {
    fn grab(&mut self, region: Rect) -> Result<Frame> {
        assert_eq!(region, self.0.crop);
        if let Some(after) = self.0.return_flat_after_drags
            && self.0.drags.borrow().len() >= after
            && let Some(flat) = &self.0.flat_world
        {
            return Ok(flat.cut_view(0, 0, region.size, 8));
        }
        Ok(self.0.world.cut_view(
            self.0.cam_x.get() as u32,
            self.0.cam_y.get() as u32,
            region.size,
            8,
        ))
    }
}

struct RigPointer<'a>(&'a FakeRig);
impl Pointer for RigPointer<'_> {
    fn drag(&mut self, drag: &Drag) -> Result<()> {
        assert!(self.0.crop.contains(drag.from));
        assert!(self.0.crop.contains(drag.to));
        // Dragging mouse from A to B pulls terrain by (B - A), moving camera by (A - B).
        let move_x = drag.from.x - drag.to.x;
        let move_y = drag.from.y - drag.to.y;
        self.0
            .cam_x
            .set((self.0.cam_x.get() + move_x).clamp(0, self.0.max_x()));
        self.0
            .cam_y
            .set((self.0.cam_y.get() + move_y).clamp(0, self.0.max_y()));
        let count = {
            let mut drags = self.0.drags.borrow_mut();
            drags.push(*drag);
            drags.len()
        };
        self.0
            .clock_ms
            .set(self.0.clock_ms.get() + drag.move_ms as u64 + drag.hold_ms as u64);
        if let Some(limit) = self.0.stop_after_drags
            && count >= limit
        {
            self.0.stop_flag.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

impl Clock for FakeRig {
    fn now_ms(&self) -> u64 {
        self.clock_ms.get()
    }

    fn sleep_ms(&self, ms: u64) {
        self.clock_ms.set(self.clock_ms.get() + ms);
    }
}

struct EventRecorder(RefCell<Vec<CoreEvent>>);
impl EventRecorder {
    fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }
}
impl EventSink for EventRecorder {
    fn emit(&self, event: CoreEvent) {
        self.0.borrow_mut().push(event);
    }
}

#[test]
fn fake_9000x6000_world_survey_measures_width_and_height_within_half_percent() {
    let world_size = Size::new(9_000, 6_000);
    let crop = Rect::new(60, 80, 600, 700);
    let world = SynthWorld::new(2026, world_size, WorldKind::Plain);

    let rig_w = FakeRig::new(world, 2_400, 1_800, crop);
    let events_w = EventRecorder::new();
    let opts_w = SurveyPassOptions::new(crop, SurveyAxis::Width);
    let stop_none = || None;
    let res_w = run_survey_pass(
        &mut RigFrames(&rig_w),
        &mut RigPointer(&rig_w),
        &rig_w,
        &events_w,
        &stop_none,
        None,
        &opts_w,
    )
    .expect("width pass");

    let w_err_pct = ((res_w.total_px as f64 - 9000.0).abs() / 9000.0) * 100.0;
    println!(
        "P3A-SURVEY 9000x6000 width: total_px={} (err={w_err_pct:.3}%), strokes={}, partial={}, reason={:?}",
        res_w.total_px, res_w.strokes, res_w.partial, res_w.reason
    );
    assert_eq!(res_w.reason, SurveyStopReason::EdgeReached);
    assert!(!res_w.partial);
    assert!(w_err_pct <= 0.5, "width error {w_err_pct:.3}% > 0.5%");
    assert!(res_w.reference_frame.is_some());

    let world_h = SynthWorld::new(2026, world_size, WorldKind::Plain);
    let rig_h = FakeRig::new(world_h, 1_500, 2_200, crop);
    let events_h = EventRecorder::new();
    let opts_h = SurveyPassOptions::new(crop, SurveyAxis::Height);
    let res_h = run_survey_pass(
        &mut RigFrames(&rig_h),
        &mut RigPointer(&rig_h),
        &rig_h,
        &events_h,
        &stop_none,
        None,
        &opts_h,
    )
    .expect("height pass");

    let h_err_pct = ((res_h.total_px as f64 - 6000.0).abs() / 6000.0) * 100.0;
    println!(
        "P3A-SURVEY 9000x6000 height: total_px={} (err={h_err_pct:.3}%), strokes={}, partial={}, reason={:?}",
        res_h.total_px, res_h.strokes, res_h.partial, res_h.reason
    );
    assert_eq!(res_h.reason, SurveyStopReason::EdgeReached);
    assert!(!res_h.partial);
    assert!(h_err_pct <= 0.5, "height error {h_err_pct:.3}% > 0.5%");
}

#[test]
fn stop_mid_pass_ends_cleanly_as_partial() {
    let crop = Rect::new(60, 80, 600, 700);
    let world = SynthWorld::new(77, Size::new(5_000, 1_000), WorldKind::Plain);
    let mut rig = FakeRig::new(world, 0, 100, crop);
    rig.stop_after_drags = Some(5);
    let stop_flag = Arc::clone(&rig.stop_flag);
    let events = EventRecorder::new();
    let mut opts = SurveyPassOptions::new(crop, SurveyAxis::Width);
    opts.seek_start_edge = false;

    let stop_check = || {
        if stop_flag.load(Ordering::Acquire) {
            Some(SurveyStopReason::Stopped)
        } else {
            None
        }
    };
    let res = run_survey_pass(
        &mut RigFrames(&rig),
        &mut RigPointer(&rig),
        &rig,
        &events,
        &stop_check,
        None,
        &opts,
    )
    .expect("partial pass");

    assert_eq!(res.reason, SurveyStopReason::Stopped);
    assert!(res.partial);
    assert!(res.has_measurement);
    assert_eq!(res.strokes, 4);
    assert!(res.total_px > crop.size.width && res.total_px < 5_000);
}

#[test]
fn unsure_step_does_not_stop_the_pass_and_marks_the_total_estimated() {
    let crop = Rect::new(60, 80, 600, 700);
    let world = SynthWorld::new(88, Size::new(5_000, 1_000), WorldKind::Plain);
    let mut rig = FakeRig::new(world, 0, 100, crop);
    rig.return_flat_after_drags = Some(3);
    rig.flat_world = Some(SynthWorld::new(9, Size::new(800, 800), WorldKind::NearFlat));

    let events = EventRecorder::new();
    let mut opts = SurveyPassOptions::new(crop, SurveyAxis::Width);
    opts.seek_start_edge = false;
    let stop_none = || None;

    let res = run_survey_pass(
        &mut RigFrames(&rig),
        &mut RigPointer(&rig),
        &rig,
        &events,
        &stop_none,
        None,
        &opts,
    )
    .expect("unsure pass");

    // Drag #3 changes the picture but cannot be matched: the pass keeps going, counts it as the
    // last good step (330 px) and marks the total as estimated. Drag #4 leaves the picture
    // unchanged, which is the owner's edge rule.
    assert_eq!(res.reason, SurveyStopReason::EdgeReached);
    assert!(res.partial, "a guessed step marks the total as estimated");
    assert_eq!(res.strokes, 4);
    assert_eq!(res.total_px, 3 * 330 + 600);
}
