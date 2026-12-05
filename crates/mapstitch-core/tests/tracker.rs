mod common;

use common::{SynthWorld, WorldKind};
use mapstitch_core::{Frame, Offset, Size, Tracker, TrackerOptions};

fn stamp_static_banner(frame: &Frame, banner_h: u32) -> Frame {
    let size = frame.size();
    let stride = frame.stride();
    let row_bytes = size.width as usize * Frame::BYTES_PER_PIXEL;
    let total = if size.height == 0 {
        0
    } else {
        stride * (size.height as usize - 1) + row_bytes
    };
    let mut px = vec![0u8; total];
    for y in 0..size.height {
        let dst = y as usize * stride;
        px[dst..dst + row_bytes].copy_from_slice(frame.row(y).expect("row"));
    }
    // High-contrast fixed UI banner at top of every frame.
    for y in 0..banner_h.min(size.height) {
        let dst = y as usize * stride;
        for x in 0..size.width {
            let off = dst + x as usize * 4;
            let checker = (((x / 8) + (y / 8)) % 2) == 0;
            let v = if checker { 235u8 } else { 30u8 };
            px[off] = v;
            px[off + 1] = if (x / 16).is_multiple_of(2) { 210 } else { 60 };
            px[off + 2] = 255 - v;
            px[off + 3] = 255;
        }
    }
    Frame::new(size, stride, px).expect("banner frame")
}

#[test]
fn tracks_50_strokes_with_fling_within_3px_and_handles_zero_step() {
    // 14_000 x 1_000 world, 600 x 700 view, 50 strokes of ~220 px + +/-3 px fling.
    let world = SynthWorld::new(42, Size::new(14_000, 1_000), WorldKind::Plain);
    let view = Size::new(600, 700);
    let mut tracker = Tracker::new(TrackerOptions::for_frame_size(view)).expect("tracker");

    let mut cam_x = 100u32;
    let mut cam_y = 150u32;
    let start = (cam_x as i32, cam_y as i32);

    let f0 = world.cut_view(cam_x, cam_y, view, 16);
    let s0 = tracker.feed(f0).expect("feed initial");
    assert_eq!(s0.step, Offset::ZERO);
    assert_eq!(s0.position, Offset::ZERO);
    assert!(s0.confident);

    let flings = [-3i32, 2, -1, 3, 0, -2, 1, -3, 3, 2];
    for stroke in 0..50usize {
        let fling = flings[stroke % flings.len()];
        let dy_wobble = if stroke % 3 == 0 {
            1
        } else if stroke % 3 == 1 {
            -1
        } else {
            0
        };
        let dx = 220 + fling;
        cam_x = (cam_x as i32 + dx) as u32;
        cam_y = (cam_y as i32 + dy_wobble) as u32;

        let frame = world.cut_view(cam_x, cam_y, view, 16);
        let step = tracker.feed(frame).expect("feed stroke");
        assert!(step.confident, "stroke {stroke} should be confident");
        assert!(!step.still, "stroke {stroke} moved so must not be still");
    }

    let true_pos = Offset::new(cam_x as i32 - start.0, cam_y as i32 - start.1);
    let err_x = (tracker.position().dx - true_pos.dx).abs();
    let err_y = (tracker.position().dy - true_pos.dy).abs();
    println!(
        "P3A-TRACK 50-stroke result: got={:?}, true={:?}, err=({err_x}, {err_y})",
        tracker.position(),
        true_pos
    );
    assert!(
        err_x <= 3 && err_y <= 3,
        "50-stroke error too large: got {:?}, expected {:?} (err=({err_x}, {err_y}))",
        tracker.position(),
        true_pos
    );

    // Zero-movement stroke (hit edge): must report step (0, 0) and keep position.
    let same = world.cut_view(cam_x, cam_y, view, 16);
    let s_zero = tracker.feed(same).expect("feed zero step");
    assert_eq!(s_zero.step, Offset::ZERO);
    assert!(s_zero.still);
    assert!(s_zero.confident);
    assert_eq!(tracker.position(), true_pos);
}

#[test]
fn static_top_banner_does_not_pull_steps_to_zero() {
    let world = SynthWorld::new(7, Size::new(4_000, 900), WorldKind::Plain);
    let view = Size::new(600, 700);
    let mut tracker = Tracker::new(TrackerOptions::for_frame_size(view)).expect("tracker");

    let mut cam_x = 100u32;
    let f0 = stamp_static_banner(&world.cut_view(cam_x, 80, view, 8), 64);
    tracker.feed(f0).expect("initial");

    for stroke in 0..8 {
        cam_x += 240;
        let f = stamp_static_banner(&world.cut_view(cam_x, 80, view, 8), 64);
        let step = tracker.feed(f).expect("feed bannered frame");
        assert!(step.confident, "stroke {stroke} should be confident");
        assert!(
            (step.step.dx - 240).abs() <= 2,
            "banner pulled step {stroke} away from 240: got {:?}",
            step.step
        );
    }
}

#[test]
fn unconfident_step_retries_against_previous_frame_then_flags_and_continues() {
    let world = SynthWorld::new(99, Size::new(2_000, 1_000), WorldKind::Plain);
    let flat_world = SynthWorld::new(100, Size::new(1_000, 1_000), WorldKind::NearFlat);
    let view = Size::new(400, 400);
    let mut tracker = Tracker::new(TrackerOptions::for_frame_size(view)).expect("tracker");

    // Frame 0 at (100, 100)
    tracker.feed(world.cut_view(100, 100, view, 0)).expect("f0");
    // Frame 1 at (260, 100) -> step +160
    let s1 = tracker.feed(world.cut_view(260, 100, view, 0)).expect("f1");
    assert!(s1.confident);
    assert_eq!(tracker.position(), Offset::new(160, 0));

    // Frame 2 is near-flat (unconfident): should retry against f0 and fail, flag confident=false,
    // and NOT add a bogus guessed offset to position.
    let s2 = tracker
        .feed(flat_world.cut_view(0, 0, view, 0))
        .expect("f2 flat");
    assert!(!s2.confident, "near-flat frame must be unconfident");
    assert!(s2.retried, "should have retried against frame before");
    assert_eq!(s2.step, Offset::ZERO);
    assert_eq!(tracker.position(), Offset::new(160, 0));

    // Frame 3 back on real world at (380, 100) -> recovers against last confident frame (f1 at 260)!
    let s3 = tracker
        .feed(world.cut_view(380, 100, view, 0))
        .expect("f3 recover");
    assert!(s3.confident);
    assert_eq!(s3.step, Offset::new(120, 0));
    assert_eq!(tracker.position(), Offset::new(280, 0));
}

#[test]
fn retry_against_previous_anchor_recovers_when_latest_anchor_does_not_overlap() {
    let world = SynthWorld::new(55, Size::new(2_000, 1_000), WorldKind::Plain);
    let view = Size::new(300, 300);
    let mut tracker = Tracker::new(TrackerOptions::for_frame_size(view)).expect("tracker");

    // f0 at (300, 100), f1 at (480, 100) -> +180 (40% overlap >= 25%).
    tracker.feed(world.cut_view(300, 100, view, 0)).expect("f0");
    let s1 = tracker.feed(world.cut_view(480, 100, view, 0)).expect("f1");
    assert!(s1.confident);
    assert_eq!(tracker.position(), Offset::new(180, 0));

    // f2 at (200, 100): overlaps f1 by only 20 px (< 25%), so primary fails and fallback
    // against f0 (overlap 200 px = 67%, dx = -100) succeeds!
    let s2 = tracker.feed(world.cut_view(200, 100, view, 0)).expect("f2");
    assert!(s2.confident);
    assert!(s2.retried);
    assert_eq!(tracker.position(), Offset::new(-100, 0));
}
