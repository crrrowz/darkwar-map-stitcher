mod common;

use std::time::Instant;

use common::{SynthWorld, WorldKind, add_moving_patches};
use mapstitch_core::{
    Error, Frame, Offset, Size, decode_bmp, measure_offset, measure_offset_with_min_overlap,
};

const VIEW: Size = Size::new(1600, 800);
const WORLD: Size = Size::new(4000, 2200);
const ORIGIN_X: u32 = 1200;
const ORIGIN_Y: u32 = 700;

fn plain_cases() -> Vec<(Offset, Offset, Size)> {
    // (true_offset, expected_offset, search_size)
    // Includes right, left, down, up, diagonal, small, and up to 65% of 1600x800 (1040x520).
    let raw = [
        (10, 0, 0, 0),
        (120, 0, 80, 12),
        (400, 0, 340, -20),
        (720, 0, 650, 30),
        (1040, 0, 960, -15),
        (-10, 0, 5, 5),
        (-120, 0, -90, 15),
        (-400, 0, -350, -25),
        (-720, 0, -680, 18),
        (-1040, 0, -980, -12),
        (0, 10, -4, 0),
        (0, 80, 15, 55),
        (0, 260, -20, 210),
        (0, 400, 25, 350),
        (0, 520, -18, 470),
        (0, -10, 6, -2),
        (0, -80, -12, -55),
        (0, -260, 20, -220),
        (0, -400, -16, -340),
        (0, -520, 14, -470),
        (3, -5, 0, 0),
        (-7, 11, 10, -8),
        (250, 140, 200, 100),
        (-250, 140, -200, 110),
        (250, -140, 210, -100),
        (-250, -140, -210, -110),
        (650, 320, 580, 280),
        (-650, 320, -590, 270),
        (650, -320, 590, -275),
        (-650, -320, -600, -280),
        (1040, 520, 980, 480),
        (-1040, -520, -980, -480),
        (1040, -520, 990, -490),
        (-1040, 520, -990, 490),
    ];
    raw.into_iter()
        .map(|(dx, dy, ex, ey)| {
            (
                Offset::new(dx, dy),
                Offset::new(ex, ey),
                Size::new(260, 200),
            )
        })
        .collect()
}

#[test]
fn plain_1600x800_all_offsets_within_1px() {
    let world = SynthWorld::new(0xA11C_E001, WORLD, WorldKind::Plain);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);

    let cases = plain_cases();
    assert!(cases.len() >= 30);

    let mut max_err_x = 0i32;
    let mut max_err_y = 0i32;
    for (idx, (truth, expected, search)) in cases.iter().enumerate() {
        let nx = (ORIGIN_X as i32 + truth.dx) as u32;
        let ny = (ORIGIN_Y as i32 + truth.dy) as u32;
        let next = world.cut_view(nx, ny, VIEW, 64);

        let m = measure_offset(&prev, &next, *expected, *search)
            .unwrap_or_else(|e| panic!("case {idx} ({truth:?}) failed: {e}"));
        assert!(
            m.confident,
            "case {idx} ({truth:?}) should be confident (score={})",
            m.score
        );

        let ex = (m.offset.dx - truth.dx).abs();
        let ey = (m.offset.dy - truth.dy).abs();
        max_err_x = max_err_x.max(ex);
        max_err_y = max_err_y.max(ey);
        assert!(
            ex <= 1 && ey <= 1,
            "case {idx}: truth={truth:?}, got={:?}, score={:.4}",
            m.offset,
            m.score
        );
    }
    println!(
        "plain_max_err=({max_err_x}, {max_err_y}) across {} cases",
        cases.len()
    );
}

#[test]
fn moving_things_5_percent_within_2px() {
    let world = SynthWorld::new(0xB0B0_0002, WORLD, WorldKind::Plain);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);

    let offsets = [
        (120, 0, 80, 15),
        (-360, 0, -310, -20),
        (0, 240, 20, 200),
        (0, -300, -15, -250),
        (420, 210, 380, 180),
        (-500, -260, -450, -220),
        (960, 420, 910, 390),
        (-960, 420, -910, 390),
    ];

    let mut max_err_x = 0i32;
    let mut max_err_y = 0i32;
    for (idx, (dx, dy, ex, ey)) in offsets.into_iter().enumerate() {
        let truth = Offset::new(dx, dy);
        let expected = Offset::new(ex, ey);
        let raw_next = world.cut_view(
            (ORIGIN_X as i32 + dx) as u32,
            (ORIGIN_Y as i32 + dy) as u32,
            VIEW,
            48,
        );
        let next = add_moving_patches(&raw_next, 1000 + idx as u64, 0.05);

        let m = measure_offset(&prev, &next, expected, Size::new(260, 200))
            .expect("moving things match");
        assert!(m.confident, "moving case {idx} should be confident");
        let err_x = (m.offset.dx - truth.dx).abs();
        let err_y = (m.offset.dy - truth.dy).abs();
        max_err_x = max_err_x.max(err_x);
        max_err_y = max_err_y.max(err_y);
        assert!(
            err_x <= 2 && err_y <= 2,
            "moving case {idx}: truth={truth:?}, got={:?}, score={:.4}",
            m.offset,
            m.score
        );
    }
    println!("moving_max_err=({max_err_x}, {max_err_y})");
}

#[test]
fn periodic_64px_with_expected_within_20px_is_within_1px() {
    let world = SynthWorld::new(0xC0C0_0003, WORLD, WorldKind::Periodic64);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);

    let cases = [
        (Offset::new(300, 150), Offset::new(282, 168)),
        (Offset::new(-450, 210), Offset::new(-432, 192)),
        (Offset::new(80, -190), Offset::new(98, -172)),
        (Offset::new(-700, -350), Offset::new(-718, -333)),
    ];

    let mut max_err_x = 0i32;
    let mut max_err_y = 0i32;
    for (idx, (truth, expected)) in cases.into_iter().enumerate() {
        let next = world.cut_view(
            (ORIGIN_X as i32 + truth.dx) as u32,
            (ORIGIN_Y as i32 + truth.dy) as u32,
            VIEW,
            48,
        );
        // Test with search window 56x56 (within one period) and 160x160 (spanning multiple periods).
        for search in [Size::new(56, 56), Size::new(160, 160)] {
            let m = measure_offset(&prev, &next, expected, search).expect("periodic match");
            assert!(m.confident, "periodic case {idx} should be confident");
            let err_x = (m.offset.dx - truth.dx).abs();
            let err_y = (m.offset.dy - truth.dy).abs();
            max_err_x = max_err_x.max(err_x);
            max_err_y = max_err_y.max(err_y);
            assert!(
                err_x <= 1 && err_y <= 1,
                "periodic case {idx} ({search:?}): truth={truth:?}, got={:?}, score={:.4}",
                m.offset,
                m.score
            );
        }
    }
    println!("periodic_max_err=({max_err_x}, {max_err_y})");
}

#[test]
fn zero_move_plain_and_with_moving_noise_is_near_zero() {
    let world = SynthWorld::new(0xD0D0_0004, WORLD, WorldKind::Plain);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);
    let same = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 64);
    let same_noisy = add_moving_patches(&same, 777, 0.05);

    let m1 = measure_offset(&prev, &same, Offset::new(40, -30), Size::new(240, 200))
        .expect("zero move plain");
    assert!(m1.confident);
    assert!(
        m1.offset.is_near_zero(2),
        "plain zero move: {:?}",
        m1.offset
    );

    let m2 = measure_offset(
        &prev,
        &same_noisy,
        Offset::new(-35, 25),
        Size::new(240, 200),
    )
    .expect("zero move noisy");
    assert!(m2.confident);
    assert!(
        m2.offset.is_near_zero(2),
        "noisy zero move: {:?}",
        m2.offset
    );

    println!(
        "zero_move_plain={:?} (score={:.4}), zero_move_noisy={:?} (score={:.4})",
        m1.offset, m1.score, m2.offset, m2.score
    );
}

#[test]
fn near_flat_reports_not_confident() {
    let world = SynthWorld::new(0xE0E0_0005, WORLD, WorldKind::NearFlat);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);
    let next = world.cut_view(ORIGIN_X + 120, ORIGIN_Y + 60, VIEW, 32);

    let m = measure_offset(&prev, &next, Offset::new(100, 50), Size::new(200, 160))
        .expect("near flat returns Ok with confident=false");
    assert!(
        !m.confident,
        "near-flat must report confident=false, got {:?}",
        m
    );
    println!("near_flat_confident={} (score={:.4})", m.confident, m.score);
}

#[test]
fn mostly_flat_ground_with_ambiguous_sparse_features_is_not_confident() {
    let world = SynthWorld::new(0xE0E0_9999, WORLD, WorldKind::NearFlat);
    let mut prev_px = Vec::with_capacity(VIEW.width as usize * VIEW.height as usize * 4);
    let base_prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 0);
    for y in 0..VIEW.height {
        prev_px.extend_from_slice(base_prev.row(y).unwrap());
    }
    let mut next_px = Vec::with_capacity(VIEW.width as usize * VIEW.height as usize * 4);
    let base_next = world.cut_view(ORIGIN_X + 200, ORIGIN_Y, VIEW, 0);
    for y in 0..VIEW.height {
        next_px.extend_from_slice(base_next.row(y).unwrap());
    }

    // Stamp two identical 36x36 features in a flat region so two shifts produce competing peaks
    // while > 90% of the overlap stays flat ground.
    let stamp = |buf: &mut [u8], sx: usize, sy: usize| {
        for dy in 0..36usize {
            for dx in 0..36usize {
                let off = ((sy + dy) * VIEW.width as usize + (sx + dx)) * 4;
                let v = ((dx * 19 + dy * 31) & 0xFF) as u8;
                buf[off] = v;
                buf[off + 1] = 255u8.wrapping_sub(v);
                buf[off + 2] = (dx as u8).wrapping_mul(7);
                buf[off + 3] = 255;
            }
        }
    };
    stamp(&mut prev_px, 600, 380);
    stamp(&mut prev_px, 740, 380);
    stamp(&mut next_px, 400, 380);
    stamp(&mut next_px, 540, 380);

    let stride = VIEW.width as usize * 4;
    let prev = Frame::new(VIEW, stride, prev_px).unwrap();
    let next = Frame::new(VIEW, stride, next_px).unwrap();
    let m = measure_offset(&prev, &next, Offset::new(160, 0), Size::new(400, 120))
        .expect("mostly flat returns Ok");
    assert!(
        !m.confident,
        "mostly flat / ambiguous peaks must be unconfident, got {m:?}"
    );
}

#[test]
fn thin_edge_false_peak_is_rejected_by_25_percent_min_overlap() {
    let world = SynthWorld::new(0x1234_5678, WORLD, WorldKind::Plain);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);

    // True offset has 40% overlap (640x800) with 5% moving noise so score < 1.0.
    let truth = Offset::new(960, 0);
    let raw_next = world.cut_view(ORIGIN_X + truth.dx as u32, ORIGIN_Y, VIEW, 32);
    let noisy_next = add_moving_patches(&raw_next, 9001, 0.05);

    // Plant an identical 180-px (11.25% width) strip on the left edge of `next` matching
    // `prev`'s right edge at dx = 1420 (score = 1.0, above old 10% threshold, below 25%).
    let strip_w = 180usize;
    let src_x = VIEW.width as usize - strip_w;
    let stride = VIEW.width as usize * Frame::BYTES_PER_PIXEL;
    let mut pixels = Vec::with_capacity(stride * VIEW.height as usize);
    for y in 0..VIEW.height {
        let mut row = noisy_next.row(y).expect("next row").to_vec();
        let prev_row = prev.row(y).expect("prev row");
        row[..strip_w * 4].copy_from_slice(&prev_row[src_x * 4..]);
        pixels.extend_from_slice(&row);
    }
    let next = Frame::new(VIEW, stride, pixels).expect("frame with thin false peak");

    let expected = Offset::new(1180, 0);
    let search = Size::new(560, 120);

    let m = measure_offset(&prev, &next, expected, search).expect("match with 25% min overlap");
    assert!(m.confident);
    assert!(
        (m.offset.dx - truth.dx).abs() <= 1 && (m.offset.dy - truth.dy).abs() <= 1,
        "expected true offset {truth:?} (40% overlap), got {:?} (score={:.4})",
        m.offset,
        m.score
    );

    // Invalid min_overlap_fraction must return Error::Invalid.
    assert!(matches!(
        measure_offset_with_min_overlap(&prev, &next, expected, search, 0.0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        measure_offset_with_min_overlap(&prev, &next, expected, search, 1.2),
        Err(Error::Invalid(_))
    ));
}

#[test]
#[ignore = "release speed benchmark; run with cargo test --release -- --ignored --nocapture"]
fn speed_1600x800_search_960x480_under_200ms() {
    let world = SynthWorld::new(0xF0F0_0006, WORLD, WorldKind::Plain);
    let prev = world.cut_view(ORIGIN_X, ORIGIN_Y, VIEW, 32);
    let truth = Offset::new(520, -210);
    let next = world.cut_view(
        (ORIGIN_X as i32 + truth.dx) as u32,
        (ORIGIN_Y as i32 + truth.dy) as u32,
        VIEW,
        32,
    );
    let expected = Offset::new(400, -140);
    let search = Size::new(960, 480);

    // Warm-up call, then measure.
    let _ = measure_offset(&prev, &next, expected, search).expect("warmup");

    let start = Instant::now();
    let m = measure_offset(&prev, &next, expected, search).expect("timed match");
    let elapsed = start.elapsed();
    let ms = elapsed.as_secs_f64() * 1000.0;

    println!(
        "release_match_1600x800_search_960x480_ms={ms:.2} offset={:?} score={:.4} confident={}",
        m.offset, m.score, m.confident
    );
    assert!(m.confident);
    assert!((m.offset.dx - truth.dx).abs() <= 1);
    assert!((m.offset.dy - truth.dy).abs() <= 1);
    assert!(ms <= 200.0, "took {ms:.2} ms, target <= 200 ms");
}

#[test]
fn real_l2_long_pair_fixture_within_1px() {
    let a = decode_bmp(include_bytes!("fixtures/l2_long_a.bmp")).expect("decode l2_long_a");
    let b = decode_bmp(include_bytes!("fixtures/l2_long_b.bmp")).expect("decode l2_long_b");

    let expected = Offset::new(0, 220);
    let search = Size::new(100, 234);
    let m = measure_offset(&a, &b, expected, search).expect("match real L2 long pair fixture");

    assert!(m.confident, "expected confident match, got {m:?}");
    let truth = Offset::new(-6, 230);
    assert!(
        (m.offset.dx - truth.dx).abs() <= 1 && (m.offset.dy - truth.dy).abs() <= 1,
        "measured={:?} score={:.4} vs expected truth={truth:?}",
        m.offset,
        m.score
    );

    let rev = measure_offset(&b, &a, Offset::new(-truth.dx, -truth.dy), search)
        .expect("reverse match real L2 long pair fixture");
    assert!(
        rev.confident,
        "expected confident reverse match, got {rev:?}"
    );
    assert!(
        (rev.offset.dx + m.offset.dx).abs() <= 1 && (rev.offset.dy + m.offset.dy).abs() <= 1,
        "asymmetric forward={:?} reverse={:?}",
        m.offset,
        rev.offset
    );
}

#[test]
fn real_rectified_pair_aligns_at_top_center_and_bottom() {
    use mapstitch_core::Perspective;

    let raw_a = decode_bmp(include_bytes!("fixtures/rect_l2_a.bmp")).expect("decode rect_l2_a");
    let raw_b = decode_bmp(include_bytes!("fixtures/rect_l2_b.bmp")).expect("decode rect_l2_b");

    let full_persp = Perspective::from_params(Size::new(611, 862), 1.822514e-4, -3.097067e-7, 0.0)
        .expect("valid L2 perspective");
    let sub_persp = full_persp.for_subcrop(110, 100);
    let rect_a = sub_persp.rectify(&raw_a).expect("rectify a");
    let rect_b = sub_persp.rectify(&raw_b).expect("rectify b");

    let whole = measure_offset(&rect_a, &rect_b, Offset::new(0, 130), Size::new(60, 80))
        .expect("whole rectified match");
    assert!(
        whole.confident,
        "whole rectified match must be confident: {whole:?}"
    );

    let slice_band = |frame: &Frame, y0: u32, h: u32| -> Frame {
        let w = frame.size().width;
        let stride = w as usize * Frame::BYTES_PER_PIXEL;
        let mut px = Vec::with_capacity(stride * h as usize);
        for y in y0..(y0 + h) {
            px.extend_from_slice(&frame.row(y).expect("band row")[..stride]);
        }
        Frame::new(Size::new(w, h), stride, px).expect("band frame")
    };

    let band_h = 96u32;
    let ov_h = rect_b
        .size()
        .height
        .saturating_sub(whole.offset.dy.max(0) as u32);
    assert!(ov_h >= band_h * 2 + 40, "unexpected small overlap {ov_h}");
    let top_b_y = 0u32;
    let mid_b_y = (ov_h - band_h) / 2;
    let bot_b_y = ov_h - band_h;

    for (label, by) in [("top", top_b_y), ("center", mid_b_y), ("bottom", bot_b_y)] {
        let ay = (by as i32 + whole.offset.dy) as u32;
        let ba = slice_band(&rect_a, ay, band_h);
        let bb = slice_band(&rect_b, by, band_h);
        let m = measure_offset(&ba, &bb, Offset::new(whole.offset.dx, 0), Size::new(40, 40))
            .expect("band match");
        assert!(
            m.confident,
            "{label} band not confident: {m:?} (whole={whole:?})"
        );
        let err_x = (m.offset.dx - whole.offset.dx).abs();
        let err_y = m.offset.dy.abs();
        assert!(
            err_x <= 1 && err_y <= 1,
            "{label} band drifted from whole {:?}: got {:?} (score={:.4})",
            whole.offset,
            m.offset,
            m.score
        );
    }
}
