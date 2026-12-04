use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::Rect;
use crate::ports::{Clock, FrameSource};

/// Tuning for [`wait_for_still`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StillOptions {
    pub interval_ms: u64,
    pub threshold: f32,
    pub max_wait_ms: u64,
}

impl Default for StillOptions {
    fn default() -> Self {
        Self {
            interval_ms: 100,
            threshold: 1.5,
            max_wait_ms: 3000,
        }
    }
}

/// Output of [`wait_for_still`]: the settled frame and how long the clock waited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillFrame {
    pub frame: Frame,
    pub waited_ms: u64,
}

/// Mean absolute grayscale difference in `[0, 255]` on 4x-downscaled copies of `a` and `b`.
pub fn frame_difference(a: &Frame, b: &Frame) -> Result<f32> {
    if a.size() != b.size() {
        return Err(Error::Invalid(format!(
            "frame sizes differ: {:?} vs {:?}",
            a.size(),
            b.size()
        )));
    }
    if a.size().is_empty() {
        return Err(Error::Invalid("frames must not be empty".into()));
    }
    let ga = a.to_grayscale().downscale(4)?;
    let gb = b.to_grayscale().downscale(4)?;
    let sum: u64 = ga
        .pixels()
        .iter()
        .zip(gb.pixels().iter())
        .map(|(&pa, &pb)| pa.abs_diff(pb) as u64)
        .sum();
    Ok(sum as f32 / ga.pixels().len() as f32)
}

/// Grabs frames every `opts.interval_ms` until two consecutive grabs differ by `<= opts.threshold`.
pub fn wait_for_still(
    src: &mut dyn FrameSource,
    region: Rect,
    clock: &dyn Clock,
    opts: StillOptions,
) -> Result<StillFrame> {
    if opts.interval_ms == 0 {
        return Err(Error::Invalid("still check interval must be > 0".into()));
    }
    if !opts.threshold.is_finite() || opts.threshold < 0.0 {
        return Err(Error::Invalid(
            "still check threshold must be finite and >= 0".into(),
        ));
    }

    let start = clock.now_ms();
    let mut prev = src.grab(region)?;

    loop {
        let elapsed = clock.now_ms().saturating_sub(start);
        if elapsed >= opts.max_wait_ms {
            return Err(Error::Port(format!(
                "view did not become still within {} ms",
                opts.max_wait_ms
            )));
        }
        clock.sleep_ms(opts.interval_ms);
        let next = src.grab(region)?;
        if frame_difference(&prev, &next)? <= opts.threshold {
            return Ok(StillFrame {
                frame: next,
                waited_ms: clock.now_ms().saturating_sub(start),
            });
        }
        prev = next;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::geometry::Size;

    fn solid_frame(w: u32, h: u32, luma: u8) -> Frame {
        let px = vec![luma; w as usize * h as usize * 4];
        Frame::new(Size::new(w, h), w as usize * 4, px).expect("valid frame")
    }

    fn shifted_checker_frame(w: u32, h: u32, shift_x: i32) -> Frame {
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let sx = x + shift_x;
                let v = if ((sx / 8) + (y / 8)) % 2 == 0 {
                    40u8
                } else {
                    200u8
                };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        Frame::new(Size::new(w, h), w as usize * 4, px).expect("valid frame")
    }

    struct FakeSource {
        frames: Vec<Frame>,
        idx: usize,
    }

    impl FrameSource for FakeSource {
        fn grab(&mut self, _region: Rect) -> Result<Frame> {
            let i = self.idx.min(self.frames.len() - 1);
            self.idx += 1;
            Ok(self.frames[i].clone())
        }
    }

    struct FakeClock {
        now: Cell<u64>,
    }

    impl FakeClock {
        fn new() -> Self {
            Self { now: Cell::new(0) }
        }
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.now.get()
        }

        fn sleep_ms(&self, ms: u64) {
            self.now.set(self.now.get() + ms);
        }
    }

    #[test]
    fn identical_frames_have_zero_difference_and_different_sizes_are_invalid() {
        let a = shifted_checker_frame(64, 64, 0);
        let b = shifted_checker_frame(64, 64, 0);
        assert_eq!(frame_difference(&a, &b), Ok(0.0));

        let c = shifted_checker_frame(64, 64, 2);
        let diff = frame_difference(&a, &c).expect("diff");
        assert!(
            diff > 1.5,
            "expected noticeable difference for 2px shift, got {diff}"
        );

        let wrong = solid_frame(68, 64, 100);
        assert!(matches!(
            frame_difference(&a, &wrong),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn wait_for_still_returns_after_first_still_pair() {
        let f0 = solid_frame(64, 64, 10);
        let f1 = solid_frame(64, 64, 80);
        let f2 = solid_frame(64, 64, 150);
        let f3 = solid_frame(64, 64, 151); // differs from f2 by ~1 <= 1.5
        let mut src = FakeSource {
            frames: vec![f0, f1, f2, f3.clone()],
            idx: 0,
        };
        let clock = FakeClock::new();
        let region = Rect::new(0, 0, 64, 64);

        let res = wait_for_still(&mut src, region, &clock, StillOptions::default())
            .expect("should settle");
        assert_eq!(res.frame, f3);
        assert_eq!(res.waited_ms, 300);
        assert_eq!(clock.now_ms(), 300);
    }

    #[test]
    fn wait_for_still_times_out_at_max_wait_with_port_error() {
        let mut frames = Vec::new();
        for i in 0..10 {
            frames.push(solid_frame(64, 64, if i % 2 == 0 { 0 } else { 200 }));
        }
        let mut src = FakeSource { frames, idx: 0 };
        let clock = FakeClock::new();
        let opts = StillOptions {
            interval_ms: 100,
            threshold: 1.5,
            max_wait_ms: 300,
        };
        let err = wait_for_still(&mut src, Rect::new(0, 0, 64, 64), &clock, opts)
            .expect_err("never still should time out");
        assert!(matches!(err, Error::Port(_)));
        assert_eq!(clock.now_ms(), 300);
    }
}
