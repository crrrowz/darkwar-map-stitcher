use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::geometry::Rect;

/// Which map is captured (D8). L3 is skipped on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZoomLevel {
    /// Zoomed out fully: the whole world, landmarks only.
    L1,
    /// Zoomed in until loot shows: the main target.
    L2,
}

/// What one capture run needs. One capture = one zoom level (D8).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSettings {
    /// Clean map area in the game window's client pixels (no top bar, buttons, chat).
    pub crop: Rect,
    pub level: ZoomLevel,
    /// Share of the crop that neighbouring tiles overlap, e.g. 0.35.
    pub overlap: f32,
}

impl CaptureSettings {
    pub const MIN_OVERLAP: f32 = 0.10;
    pub const MAX_OVERLAP: f32 = 0.90;
    /// Smallest crop side; offset matching needs some picture to work with.
    pub const MIN_CROP_SIDE: u32 = 64;

    pub fn validate(&self) -> Result<()> {
        let s = self.crop.size;
        if s.width < Self::MIN_CROP_SIDE || s.height < Self::MIN_CROP_SIDE {
            return Err(Error::Invalid(format!(
                "crop {}x{} is smaller than {m}x{m}",
                s.width,
                s.height,
                m = Self::MIN_CROP_SIDE
            )));
        }
        if !(Self::MIN_OVERLAP..=Self::MAX_OVERLAP).contains(&self.overlap) {
            return Err(Error::Invalid(format!(
                "overlap {} outside {}..={}",
                self.overlap,
                Self::MIN_OVERLAP,
                Self::MAX_OVERLAP
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(w: u32, h: u32, overlap: f32) -> CaptureSettings {
        CaptureSettings {
            crop: Rect::new(0, 80, w, h),
            level: ZoomLevel::L2,
            overlap,
        }
    }

    #[test]
    fn accepts_typical_settings() {
        assert_eq!(settings(1600, 800, 0.35).validate(), Ok(()));
        assert_eq!(settings(64, 64, 0.10).validate(), Ok(()));
        assert_eq!(settings(64, 64, 0.90).validate(), Ok(()));
    }

    #[test]
    fn rejects_small_crop() {
        assert!(matches!(
            settings(63, 800, 0.35).validate(),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            settings(800, 0, 0.35).validate(),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn rejects_overlap_out_of_range() {
        for bad in [0.0, 0.09, 0.91, 1.0, f32::NAN] {
            assert!(
                matches!(settings(800, 800, bad).validate(), Err(Error::Invalid(_))),
                "overlap {bad} should be rejected"
            );
        }
    }
}
