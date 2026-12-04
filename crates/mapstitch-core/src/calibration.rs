use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::geometry::{Rect, Size};
use crate::settings::{CaptureSettings, ZoomLevel};

/// Saved clean map region for one game window size and zoom level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calibration {
    pub client_size: Size,
    pub level: ZoomLevel,
    pub crop: Rect,
}

impl Calibration {
    /// Checks that `crop` has sides >= `MIN_CROP_SIDE` and lies within `(0, 0)..client_size`.
    pub fn validate(&self) -> Result<()> {
        let s = self.crop.size;
        let min = CaptureSettings::MIN_CROP_SIDE;
        if s.width < min || s.height < min {
            return Err(Error::Invalid(format!(
                "crop {}x{} is smaller than {min}x{min}",
                s.width, s.height
            )));
        }
        let fits_x = self.crop.origin.x >= 0
            && (self.crop.origin.x as u64 + s.width as u64) <= self.client_size.width as u64;
        let fits_y = self.crop.origin.y >= 0
            && (self.crop.origin.y as u64 + s.height as u64) <= self.client_size.height as u64;
        if !fits_x || !fits_y {
            return Err(Error::Invalid(format!(
                "crop ({}, {}, {}x{}) is outside client area ({}x{})",
                self.crop.origin.x,
                self.crop.origin.y,
                s.width,
                s.height,
                self.client_size.width,
                self.client_size.height
            )));
        }
        Ok(())
    }

    /// True when the game window still has the same client size this calibration was made for.
    pub fn fits(&self, client_size: Size) -> bool {
        self.client_size == client_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::CaptureSettings;

    fn cal(client_w: u32, client_h: u32, crop: Rect) -> Calibration {
        Calibration {
            client_size: Size::new(client_w, client_h),
            level: ZoomLevel::L2,
            crop,
        }
    }

    #[test]
    fn accepts_crop_inside_and_touching_edges() {
        let m = CaptureSettings::MIN_CROP_SIDE;
        assert_eq!(
            cal(900, 979, Rect::new(60, 80, 760, 800)).validate(),
            Ok(())
        );
        assert_eq!(cal(900, 979, Rect::new(0, 0, 900, 979)).validate(), Ok(()));
        assert_eq!(
            cal(900, 979, Rect::new(900 - m as i32, 979 - m as i32, m, m)).validate(),
            Ok(())
        );
    }

    #[test]
    fn rejects_crop_past_any_edge() {
        let bad = [
            Rect::new(-1, 10, 100, 100),
            Rect::new(10, -1, 100, 100),
            Rect::new(801, 10, 100, 100),
            Rect::new(10, 880, 100, 100),
        ];
        for crop in bad {
            assert!(
                matches!(cal(900, 979, crop).validate(), Err(Error::Invalid(_))),
                "crop {crop:?} past edge should be rejected"
            );
        }
    }

    #[test]
    fn rejects_too_small_or_empty_crop() {
        let min = CaptureSettings::MIN_CROP_SIDE;
        let bad = [
            Rect::new(0, 0, min - 1, 100),
            Rect::new(0, 0, 100, min - 1),
            Rect::new(0, 0, 0, 100),
            Rect::new(0, 0, 100, 0),
        ];
        for crop in bad {
            assert!(
                matches!(cal(900, 979, crop).validate(), Err(Error::Invalid(_))),
                "small/empty crop {crop:?} should be rejected"
            );
        }
        assert!(matches!(
            cal(0, 0, Rect::new(0, 0, min, min)).validate(),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn fits_matches_only_identical_client_size() {
        let c = cal(900, 979, Rect::new(60, 80, 760, 800));
        assert!(c.fits(Size::new(900, 979)));
        assert!(!c.fits(Size::new(901, 979)));
        assert!(!c.fits(Size::new(900, 978)));
        assert!(!c.fits(Size::new(490, 1000)));
    }
}
