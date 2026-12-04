//! Basic geometry in pixels. Screen-space values (crop rects, drag points) are in the
//! game window's client pixels; map-space values (tile positions) are in map pixels.

use serde::{Deserialize, Serialize};
use std::ops::{Add, Neg, Sub};

/// A position in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A width and height in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub const fn area(self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

/// How far the map (or a point) moved: `dx` to the right, `dy` down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Offset {
    pub dx: i32,
    pub dy: i32,
}

impl Offset {
    pub const ZERO: Offset = Offset { dx: 0, dy: 0 };

    pub const fn new(dx: i32, dy: i32) -> Self {
        Self { dx, dy }
    }

    /// True when both components are within `tolerance` pixels of zero.
    /// Used for edge detection (D10): a drag that moves the map ≈0 hit a border.
    pub const fn is_near_zero(self, tolerance: u32) -> bool {
        self.dx.unsigned_abs() <= tolerance && self.dy.unsigned_abs() <= tolerance
    }
}

impl Add for Offset {
    type Output = Offset;
    fn add(self, rhs: Offset) -> Offset {
        Offset::new(self.dx + rhs.dx, self.dy + rhs.dy)
    }
}

impl Sub for Offset {
    type Output = Offset;
    fn sub(self, rhs: Offset) -> Offset {
        Offset::new(self.dx - rhs.dx, self.dy - rhs.dy)
    }
}

impl Neg for Offset {
    type Output = Offset;
    fn neg(self) -> Offset {
        Offset::new(-self.dx, -self.dy)
    }
}

impl Add<Offset> for Point {
    type Output = Point;
    fn add(self, rhs: Offset) -> Point {
        Point::new(self.x + rhs.dx, self.y + rhs.dy)
    }
}

impl Sub for Point {
    type Output = Offset;
    /// The offset that moves `rhs` onto `self`.
    fn sub(self, rhs: Point) -> Offset {
        Offset::new(self.x - rhs.x, self.y - rhs.y)
    }
}

/// An axis-aligned rectangle: `origin` is the top-left corner; `right`/`bottom` are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            origin: Point::new(x, y),
            size: Size::new(width, height),
        }
    }

    pub const fn left(self) -> i32 {
        self.origin.x
    }

    pub const fn top(self) -> i32 {
        self.origin.y
    }

    /// Exclusive right edge.
    pub const fn right(self) -> i32 {
        self.origin.x + self.size.width as i32
    }

    /// Exclusive bottom edge.
    pub const fn bottom(self) -> i32 {
        self.origin.y + self.size.height as i32
    }

    pub const fn is_empty(self) -> bool {
        self.size.is_empty()
    }

    pub const fn center(self) -> Point {
        Point::new(
            self.origin.x + (self.size.width / 2) as i32,
            self.origin.y + (self.size.height / 2) as i32,
        )
    }

    pub const fn contains(self, p: Point) -> bool {
        p.x >= self.left() && p.x < self.right() && p.y >= self.top() && p.y < self.bottom()
    }

    /// True when `other` lies fully inside `self` (an empty `other` never does).
    pub const fn contains_rect(self, other: Rect) -> bool {
        !other.is_empty()
            && other.left() >= self.left()
            && other.top() >= self.top()
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    pub fn translate(self, by: Offset) -> Rect {
        Rect {
            origin: self.origin + by,
            size: self.size,
        }
    }

    /// The shared area, or `None` when the rects do not overlap (touching edges do not overlap).
    pub fn intersect(self, other: Rect) -> Option<Rect> {
        let left = self.left().max(other.left());
        let top = self.top().max(other.top());
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > left && bottom > top)
            .then(|| Rect::new(left, top, (right - left) as u32, (bottom - top) as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_empty_and_area() {
        assert!(Size::new(0, 10).is_empty());
        assert!(Size::new(10, 0).is_empty());
        assert!(!Size::new(1, 1).is_empty());
        assert_eq!(Size::new(1920, 1080).area(), 2_073_600);
        assert_eq!(Size::new(u32::MAX, 2).area(), u32::MAX as u64 * 2);
    }

    #[test]
    fn offset_arithmetic() {
        let a = Offset::new(3, -4);
        let b = Offset::new(1, 2);
        assert_eq!(a + b, Offset::new(4, -2));
        assert_eq!(a - b, Offset::new(2, -6));
        assert_eq!(-a, Offset::new(-3, 4));
        assert_eq!(a + Offset::ZERO, a);
    }

    #[test]
    fn offset_near_zero_uses_tolerance_on_both_axes() {
        assert!(Offset::ZERO.is_near_zero(0));
        assert!(Offset::new(2, -2).is_near_zero(2));
        assert!(!Offset::new(3, 0).is_near_zero(2));
        assert!(!Offset::new(0, -3).is_near_zero(2));
        assert!(Offset::new(i32::MIN, 0).is_near_zero(u32::MAX));
    }

    #[test]
    fn point_plus_offset_and_point_difference() {
        let p = Point::new(10, 20);
        let q = p + Offset::new(-5, 7);
        assert_eq!(q, Point::new(5, 27));
        assert_eq!(q - p, Offset::new(-5, 7));
        assert_eq!(p - q, Offset::new(5, -7));
    }

    #[test]
    fn rect_edges_and_center() {
        let r = Rect::new(10, 20, 100, 50);
        assert_eq!(
            (r.left(), r.top(), r.right(), r.bottom()),
            (10, 20, 110, 70)
        );
        assert_eq!(r.center(), Point::new(60, 45));
        assert!(Rect::new(0, 0, 0, 5).is_empty());
    }

    #[test]
    fn rect_contains_point_is_half_open() {
        let r = Rect::new(0, 0, 10, 10);
        assert!(r.contains(Point::new(0, 0)));
        assert!(r.contains(Point::new(9, 9)));
        assert!(!r.contains(Point::new(10, 5)));
        assert!(!r.contains(Point::new(5, 10)));
        assert!(!r.contains(Point::new(-1, 5)));
    }

    #[test]
    fn rect_contains_rect() {
        let outer = Rect::new(0, 0, 100, 100);
        assert!(outer.contains_rect(Rect::new(0, 0, 100, 100)));
        assert!(outer.contains_rect(Rect::new(10, 10, 20, 20)));
        assert!(!outer.contains_rect(Rect::new(90, 90, 20, 20)));
        assert!(!outer.contains_rect(Rect::new(10, 10, 0, 0)));
    }

    #[test]
    fn rect_translate_keeps_size() {
        let r = Rect::new(1, 2, 3, 4).translate(Offset::new(10, -2));
        assert_eq!(r, Rect::new(11, 0, 3, 4));
    }

    #[test]
    fn rect_intersect() {
        let a = Rect::new(0, 0, 100, 100);
        let b = Rect::new(65, -10, 100, 50);
        assert_eq!(a.intersect(b), Some(Rect::new(65, 0, 35, 40)));
        assert_eq!(b.intersect(a), a.intersect(b));
        // Touching edges share no pixels.
        assert_eq!(a.intersect(Rect::new(100, 0, 10, 10)), None);
        assert_eq!(a.intersect(Rect::new(200, 200, 10, 10)), None);
    }
}
