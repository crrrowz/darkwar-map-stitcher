mod common;

use common::{SynthWorld, WorldKind, add_moving_patches};
use mapstitch_core::{Size, frame_difference};

#[test]
fn same_seed_produces_byte_identical_frames() {
    let world_size = Size::new(1024, 1024);
    let view_size = Size::new(320, 240);

    for kind in [WorldKind::Plain, WorldKind::Periodic64, WorldKind::NearFlat] {
        let a = SynthWorld::new(42, world_size, kind).cut_view(100, 120, view_size, 24);
        let b = SynthWorld::new(42, world_size, kind).cut_view(100, 120, view_size, 24);
        assert_eq!(
            a, b,
            "same seed must yield byte-identical frames for {kind:?}"
        );

        let c = SynthWorld::new(99, world_size, kind).cut_view(100, 120, view_size, 24);
        assert_ne!(a, c, "different seeds should differ for {kind:?}");
    }

    let base = SynthWorld::new(7, world_size, WorldKind::Plain).cut_view(50, 60, view_size, 16);
    let m1 = add_moving_patches(&base, 123, 0.05);
    let m2 = add_moving_patches(&base, 123, 0.05);
    assert_eq!(m1, m2);
    assert_ne!(base, m1);
}

#[test]
fn cut_view_uses_padded_stride() {
    let world = SynthWorld::new(1, Size::new(512, 512), WorldKind::Plain);
    let view = world.cut_view(10, 20, Size::new(200, 100), 32);
    assert_eq!(view.size(), Size::new(200, 100));
    assert_eq!(view.stride(), 200 * 4 + 32);
}

#[test]
fn moving_patches_change_about_five_percent() {
    let world = SynthWorld::new(11, Size::new(1024, 1024), WorldKind::Plain);
    let base = world.cut_view(100, 100, Size::new(400, 300), 16);
    let moved = add_moving_patches(&base, 22, 0.05);

    let mut changed = 0usize;
    let total = (base.size().width * base.size().height) as usize;
    for y in 0..base.size().height {
        let r0 = base.row(y).expect("row");
        let r1 = moved.row(y).expect("row");
        for (p0, p1) in r0
            .as_chunks::<4>()
            .0
            .iter()
            .zip(r1.as_chunks::<4>().0.iter())
        {
            if p0 != p1 {
                changed += 1;
            }
        }
    }
    let ratio = changed as f64 / total as f64;
    assert!(
        (0.04..=0.065).contains(&ratio),
        "expected ~5% changed pixels, got {:.2}%",
        ratio * 100.0
    );
}

#[test]
fn periodic_world_repeats_every_64_px() {
    let world = SynthWorld::new(5, Size::new(512, 512), WorldKind::Periodic64);
    let v1 = world.cut_view(32, 48, Size::new(256, 256), 16);
    let v2 = world.cut_view(32 + 64, 48 + 64, Size::new(256, 256), 16);
    assert_eq!(v1, v2);
}

#[test]
fn near_flat_has_very_low_contrast() {
    let world = SynthWorld::new(9, Size::new(512, 512), WorldKind::NearFlat);
    let view = world.cut_view(10, 10, Size::new(256, 256), 16);
    let gray = view.to_grayscale();
    let min = *gray.pixels().iter().min().expect("non-empty");
    let max = *gray.pixels().iter().max().expect("non-empty");
    assert!(
        max - min <= 8,
        "expected near-flat contrast <= 8, got {}..{} (range {})",
        min,
        max,
        max - min
    );
}

#[test]
fn frame_difference_on_identical_and_2px_shifted_synth_frames() {
    let world = SynthWorld::new(42, Size::new(512, 512), WorldKind::Plain);
    let a = world.cut_view(100, 100, Size::new(320, 240), 16);
    let b = world.cut_view(100, 100, Size::new(320, 240), 16);
    let shifted = world.cut_view(102, 100, Size::new(320, 240), 16);

    let same_diff = frame_difference(&a, &b).expect("identical diff");
    let shifted_diff = frame_difference(&a, &shifted).expect("shifted diff");
    println!("synth_identical_diff={same_diff:.6} synth_2px_shifted_diff={shifted_diff:.6}");
    assert_eq!(same_diff, 0.0);
    assert!(shifted_diff > 1.5, "expected > 1.5, got {shifted_diff}");
}
