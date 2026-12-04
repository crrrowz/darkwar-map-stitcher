//! Pure frame-to-frame motion tracker over an ordered stream of frames.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::Frame;
use crate::geometry::{Offset, Size};
use crate::matching::{DEFAULT_MIN_OVERLAP_FRACTION, measure_offset_with_min_overlap};
use crate::still::frame_difference;

/// Default grayscale difference threshold (`<= 1.5`) below which consecutive frames count as still.
pub const DEFAULT_TRACKER_STILL_THRESHOLD: f32 = 1.5;

/// Configuration for [`Tracker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackerOptions {
    pub search: Size,
    pub still_threshold: f32,
    pub min_overlap_fraction: f32,
}

impl TrackerOptions {
    /// Builds defaults sized for `frame_size` so one full stroke and `0` are always inside search.
    pub fn for_frame_size(frame_size: Size) -> Self {
        Self {
            search: Size::new(
                frame_size.width.saturating_mul(3).max(64),
                frame_size.height.saturating_mul(3).max(64),
            ),
            still_threshold: DEFAULT_TRACKER_STILL_THRESHOLD,
            min_overlap_fraction: DEFAULT_MIN_OVERLAP_FRACTION,
        }
    }
}

/// Outcome of feeding one frame into [`Tracker`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackStep {
    /// Zero-based index of the fed frame.
    pub index: u32,
    /// Measured view offset relative to the previous tracked position.
    pub step: Offset,
    /// Cumulative running position relative to the first frame.
    pub position: Offset,
    /// Match correlation score in `[-1.0, 1.0]` (`1.0` for initial or still frames).
    pub score: f32,
    /// False when neither the anchor nor the fallback anchor yielded a confident match.
    pub confident: bool,
    /// True when the frame differed from the previous frame by `<= still_threshold`.
    pub still: bool,
    /// True when matching against the latest anchor was unconfident and fell back to the prior anchor.
    pub retried: bool,
}

#[derive(Clone)]
struct Anchor {
    frame: Frame,
    position: Offset,
}

/// Tracks view position across an ordered stream of frames.
pub struct Tracker {
    opts: TrackerOptions,
    frame_size: Option<Size>,
    frame_count: u32,
    prev_frame: Option<Frame>,
    prev_was_confident: bool,
    anchor: Option<Anchor>,
    prev_anchor: Option<Anchor>,
    last_motion: Offset,
}

impl Tracker {
    pub fn new(opts: TrackerOptions) -> Result<Self> {
        if opts.search.is_empty() {
            return Err(Error::Invalid(
                "tracker search size must not be empty".into(),
            ));
        }
        if !opts.still_threshold.is_finite() || opts.still_threshold < 0.0 {
            return Err(Error::Invalid(
                "tracker still_threshold must be finite and >= 0".into(),
            ));
        }
        if !opts.min_overlap_fraction.is_finite()
            || opts.min_overlap_fraction <= 0.0
            || opts.min_overlap_fraction > 1.0
        {
            return Err(Error::Invalid(
                "tracker min_overlap_fraction must be in (0.0, 1.0]".into(),
            ));
        }
        Ok(Self {
            opts,
            frame_size: None,
            frame_count: 0,
            prev_frame: None,
            prev_was_confident: false,
            anchor: None,
            prev_anchor: None,
            last_motion: Offset::ZERO,
        })
    }

    pub fn position(&self) -> Offset {
        self.anchor.as_ref().map_or(Offset::ZERO, |a| a.position)
    }

    pub fn last_motion(&self) -> Offset {
        self.last_motion
    }

    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }

    /// Feeds the next frame in order and returns the measured step and running position.
    pub fn feed(&mut self, frame: Frame) -> Result<TrackStep> {
        if frame.size().is_empty() {
            return Err(Error::Invalid("tracked frame must not be empty".into()));
        }
        if let Some(expected_size) = self.frame_size {
            if frame.size() != expected_size {
                return Err(Error::Invalid(format!(
                    "tracker frame size changed from {:?} to {:?}",
                    expected_size,
                    frame.size()
                )));
            }
        } else {
            self.frame_size = Some(frame.size());
        }

        let index = self.frame_count;
        let Some(anchor) = self.anchor.clone() else {
            self.frame_count = 1;
            self.prev_frame = Some(frame.clone());
            self.prev_was_confident = true;
            self.anchor = Some(Anchor {
                frame,
                position: Offset::ZERO,
            });
            return Ok(TrackStep {
                index,
                step: Offset::ZERO,
                position: Offset::ZERO,
                score: 1.0,
                confident: true,
                still: false,
                retried: false,
            });
        };

        if self.prev_was_confident
            && let Some(prev) = &self.prev_frame
            && frame_difference(prev, &frame)? <= self.opts.still_threshold
        {
            self.frame_count += 1;
            self.prev_frame = Some(frame);
            self.prev_was_confident = true;
            return Ok(TrackStep {
                index,
                step: Offset::ZERO,
                position: anchor.position,
                score: 1.0,
                confident: true,
                still: true,
                retried: false,
            });
        }

        let primary = measure_offset_with_min_overlap(
            &anchor.frame,
            &frame,
            self.last_motion,
            self.opts.search,
            self.opts.min_overlap_fraction,
        )?;

        if primary.confident {
            let new_pos = anchor.position + primary.offset;
            if !primary.offset.is_near_zero(0) {
                self.last_motion = primary.offset;
            }
            self.prev_anchor = Some(anchor);
            self.anchor = Some(Anchor {
                frame: frame.clone(),
                position: new_pos,
            });
            self.prev_frame = Some(frame);
            self.prev_was_confident = true;
            self.frame_count += 1;
            return Ok(TrackStep {
                index,
                step: primary.offset,
                position: new_pos,
                score: primary.score,
                confident: true,
                still: false,
                retried: false,
            });
        }

        // Unconfident against last tracked frame: retry once against the frame before.
        let mut retried = false;
        if let Some(before) = self.prev_anchor.clone() {
            retried = true;
            let fsize = frame.size();
            let wide_search = Size::new(
                self.opts.search.width.max(fsize.width.saturating_mul(2)),
                self.opts.search.height.max(fsize.height.saturating_mul(2)),
            );
            let fallback = measure_offset_with_min_overlap(
                &before.frame,
                &frame,
                Offset::ZERO,
                wide_search,
                self.opts.min_overlap_fraction,
            )?;
            if fallback.confident {
                let new_pos = before.position + fallback.offset;
                let step = new_pos - anchor.position;
                if !step.is_near_zero(0) {
                    self.last_motion = step;
                }
                self.anchor = Some(Anchor {
                    frame: frame.clone(),
                    position: new_pos,
                });
                self.prev_frame = Some(frame);
                self.prev_was_confident = true;
                self.frame_count += 1;
                return Ok(TrackStep {
                    index,
                    step,
                    position: new_pos,
                    score: fallback.score,
                    confident: true,
                    still: false,
                    retried: true,
                });
            }
        }

        // Flag and continue without corrupting the anchor or running position with a guess.
        self.prev_frame = Some(frame);
        self.prev_was_confident = false;
        self.frame_count += 1;
        Ok(TrackStep {
            index,
            step: Offset::ZERO,
            position: anchor.position,
            score: primary.score,
            confident: false,
            still: false,
            retried,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker_frame(size: Size) -> Frame {
        let mut px = vec![0u8; size.area() as usize * 4];
        for y in 0..size.height as usize {
            for x in 0..size.width as usize {
                let off = (y * size.width as usize + x) * 4;
                let v = if ((x / 8) + (y / 8)).is_multiple_of(2) {
                    40
                } else {
                    200
                };
                px[off..off + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        Frame::new(size, size.width as usize * 4, px).expect("valid frame")
    }

    #[test]
    fn rejects_invalid_options_and_size_mismatch() {
        assert!(matches!(
            Tracker::new(TrackerOptions {
                search: Size::new(0, 100),
                still_threshold: 1.5,
                min_overlap_fraction: 0.25,
            }),
            Err(Error::Invalid(_))
        ));
        let mut t = Tracker::new(TrackerOptions::for_frame_size(Size::new(64, 64))).unwrap();
        t.feed(checker_frame(Size::new(64, 64))).unwrap();
        assert!(matches!(
            t.feed(checker_frame(Size::new(80, 64))),
            Err(Error::Invalid(_))
        ));
    }
}
