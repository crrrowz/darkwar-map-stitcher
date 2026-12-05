use mapstitch_core::{
    DEFAULT_DRAG_MARGIN_PX, DEFAULT_DRAG_STEP_MS, Drag, Point, Rect, clamp_drag_inside_crop,
    generate_drag_steps, inner_crop_bounds,
};

#[test]
fn step_generator_produces_monotone_path_ending_at_target_with_exact_timing() {
    let drag = Drag {
        from: Point::new(520, 410),
        to: Point::new(120, 415),
        move_ms: 400,
        hold_ms: 150,
    };
    let steps = generate_drag_steps(&drag, DEFAULT_DRAG_STEP_MS).expect("steps");
    let expected_count = drag.move_ms.div_ceil(DEFAULT_DRAG_STEP_MS) as usize;
    assert_eq!(steps.len(), expected_count);
    assert_eq!(steps.last().expect("last").point, drag.to);

    let total_wait: u32 = steps.iter().map(|s| s.wait_ms).sum();
    assert_eq!(total_wait, drag.move_ms);

    let mut prev = drag.from;
    for s in &steps {
        assert!(
            s.point.x <= prev.x && s.point.x >= drag.to.x,
            "x must move monotonically from {} to {}, got {} after {}",
            drag.from.x,
            drag.to.x,
            s.point.x,
            prev.x
        );
        assert!(
            s.point.y >= prev.y && s.point.y <= drag.to.y,
            "y must move monotonically from {} to {}, got {} after {}",
            drag.from.y,
            drag.to.y,
            s.point.y,
            prev.y
        );
        prev = s.point;
    }
}

#[test]
fn clamp_drag_keeps_every_step_inside_crop_minus_margin() {
    let crop = Rect::new(60, 80, 611, 862);
    let safe = inner_crop_bounds(crop, DEFAULT_DRAG_MARGIN_PX).expect("safe bounds");
    let raw = Drag {
        from: Point::new(0, 0),
        to: Point::new(900, 1000),
        move_ms: 350,
        hold_ms: 150,
    };
    let clamped = clamp_drag_inside_crop(&raw, crop, DEFAULT_DRAG_MARGIN_PX).expect("clamped");
    assert!(safe.contains(clamped.from));
    assert!(safe.contains(clamped.to));

    let steps = generate_drag_steps(&clamped, DEFAULT_DRAG_STEP_MS).expect("steps");
    for s in &steps {
        assert!(
            safe.contains(s.point),
            "step point {:?} left safe crop bounds {:?}",
            s.point,
            safe
        );
    }
}
