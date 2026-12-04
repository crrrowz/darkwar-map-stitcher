//! Pure drag-path generation and safe crop-margin clamping.

use crate::error::{Error, Result};
use crate::geometry::{Point, Rect, Size};
use crate::ports::Drag;

/// Default inset from the calibrated crop edges so mouse presses never touch HUD borders.
pub const DEFAULT_DRAG_MARGIN_PX: u32 = 24;

/// Default interval between synthetic mouse-move steps (`~60 Hz`).
pub const DEFAULT_DRAG_STEP_MS: u32 = 16;

/// One intermediate move step generated from a [`Drag`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragStep {
    pub point: Point,
    pub wait_ms: u32,
}

/// Shrinks `crop` by `margin` on all four sides, clamping the effective margin if the crop is small.
pub fn inner_crop_bounds(crop: Rect, margin: u32) -> Result<Rect> {
    if crop.is_empty() {
        return Err(Error::Invalid("drag crop must not be empty".into()));
    }
    let max_margin_x = (crop.size.width.saturating_sub(2)) / 2;
    let max_margin_y = (crop.size.height.saturating_sub(2)) / 2;
    let mx = margin.min(max_margin_x);
    let my = margin.min(max_margin_y);
    Ok(Rect::new(
        crop.origin.x + mx as i32,
        crop.origin.y + my as i32,
        crop.size.width - mx * 2,
        crop.size.height - my * 2,
    ))
}

/// Clamps a point so it lies inside the half-open rectangle `bounds`.
pub fn clamp_point_to_rect(p: Point, bounds: Rect) -> Result<Point> {
    if bounds.is_empty() {
        return Err(Error::Invalid("bounds must not be empty".into()));
    }
    Ok(Point::new(
        p.x.clamp(bounds.left(), bounds.right() - 1),
        p.y.clamp(bounds.top(), bounds.bottom() - 1),
    ))
}

/// Clamps both endpoints of `drag` inside `crop` minus `margin`.
pub fn clamp_drag_inside_crop(drag: &Drag, crop: Rect, margin: u32) -> Result<Drag> {
    let safe = inner_crop_bounds(crop, margin)?;
    Ok(Drag {
        from: clamp_point_to_rect(drag.from, safe)?,
        to: clamp_point_to_rect(drag.to, safe)?,
        move_ms: drag.move_ms,
        hold_ms: drag.hold_ms,
    })
}

/// Generates a monotone sequence of points from `drag.from` to `drag.to` whose timings sum to
/// `drag.move_ms` and whose final point equals `drag.to`.
pub fn generate_drag_steps(drag: &Drag, step_interval_ms: u32) -> Result<Vec<DragStep>> {
    if step_interval_ms == 0 {
        return Err(Error::Invalid("drag step_interval_ms must be > 0".into()));
    }
    if drag.move_ms == 0 {
        return Ok(vec![DragStep {
            point: drag.to,
            wait_ms: 0,
        }]);
    }

    let count = drag.move_ms.div_ceil(step_interval_ms).max(1);
    let base_wait = drag.move_ms / count;
    let rem_wait = drag.move_ms % count;
    let dx = (drag.to.x - drag.from.x) as i64;
    let dy = (drag.to.y - drag.from.y) as i64;
    let n = count as i64;

    let mut steps = Vec::with_capacity(count as usize);
    for i in 1..=count {
        let px = if i == count {
            drag.to.x
        } else {
            drag.from.x + ((dx * i as i64) / n) as i32
        };
        let py = if i == count {
            drag.to.y
        } else {
            drag.from.y + ((dy * i as i64) / n) as i32
        };
        let wait_ms = base_wait + u32::from((i - 1) < rem_wait);
        steps.push(DragStep {
            point: Point::new(px, py),
            wait_ms,
        });
    }
    Ok(steps)
}

/// Validates that `crop` is large enough for safe dragging (`>= Size::new(4, 4)`).
pub fn validate_drag_crop(crop: Rect) -> Result<Size> {
    if crop.size.width < 4 || crop.size.height < 4 {
        return Err(Error::Invalid("drag crop too small".into()));
    }
    Ok(crop.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_move_ms_returns_single_step_at_target() {
        let drag = Drag {
            from: Point::new(10, 20),
            to: Point::new(50, 60),
            move_ms: 0,
            hold_ms: 100,
        };
        let steps = generate_drag_steps(&drag, DEFAULT_DRAG_STEP_MS).unwrap();
        assert_eq!(
            steps,
            vec![DragStep {
                point: Point::new(50, 60),
                wait_ms: 0
            }]
        );
    }

    #[test]
    fn rejects_zero_step_interval_and_empty_bounds() {
        let drag = Drag {
            from: Point::new(0, 0),
            to: Point::new(10, 10),
            move_ms: 100,
            hold_ms: 0,
        };
        assert!(matches!(
            generate_drag_steps(&drag, 0),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            inner_crop_bounds(Rect::new(0, 0, 0, 100), 10),
            Err(Error::Invalid(_))
        ));
    }
}
