use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::geometry::{Rect, Size};
use crate::perspective::Perspective;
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

pub const DEFAULT_GAME_PROCESS: &str = "DarkWar.exe";

fn default_game_process() -> String {
    DEFAULT_GAME_PROCESS.to_string()
}

/// One saved calibration entry keyed by window title and zoom level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCalibration {
    pub window_title: String,
    pub calibration: Calibration,
}

/// Saved camera perspective for one zoom level and game window client size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPerspective {
    pub level: ZoomLevel,
    pub client_size: Size,
    pub crop_size: Size,
    pub perspective: Perspective,
    pub measured_at: String,
    pub recording_folder: String,
    pub rms_after_px: f64,
    pub max_after_px: f64,
}

/// Persistent app configuration and per-window/level calibrations stored in `calibration.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_game_process")]
    pub game_process_name: String,
    #[serde(default)]
    pub test_frame_level: Option<ZoomLevel>,
    #[serde(default)]
    pub calibrations: Vec<SavedCalibration>,
    #[serde(default)]
    pub perspectives: Vec<SavedPerspective>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            game_process_name: default_game_process(),
            test_frame_level: None,
            calibrations: Vec::new(),
            perspectives: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Validates and saves (or replaces) a calibration for `(window_title, calibration.level)`.
    /// Also sets `test_frame_level` to the newly calibrated level as the latest default.
    pub fn upsert_calibration(
        &mut self,
        window_title: String,
        calibration: Calibration,
    ) -> Result<()> {
        calibration.validate()?;
        self.calibrations.retain(|c| {
            !(c.window_title == window_title && c.calibration.level == calibration.level)
        });
        self.calibrations.push(SavedCalibration {
            window_title,
            calibration,
        });
        self.test_frame_level = Some(calibration.level);
        Ok(())
    }

    /// Finds the saved calibration for `(window_title, level)`, if any.
    pub fn find_calibration(&self, window_title: &str, level: ZoomLevel) -> Option<Calibration> {
        self.calibrations
            .iter()
            .find(|c| c.window_title == window_title && c.calibration.level == level)
            .map(|c| c.calibration)
    }

    /// Finds the saved calibration for `(window_title, level)` only if it still fits `client_size`.
    pub fn find_fitting_calibration(
        &self,
        window_title: &str,
        level: ZoomLevel,
        client_size: Size,
    ) -> Option<Calibration> {
        self.find_calibration(window_title, level)
            .filter(|c| c.fits(client_size))
    }

    /// Returns the level to use for `save_test_frame` (remembered choice, else last calibrated
    /// level for `window_title`, else `L2`).
    pub fn effective_test_frame_level(&self, window_title: Option<&str>) -> ZoomLevel {
        if let Some(level) = self.test_frame_level {
            return level;
        }
        if let Some(title) = window_title
            && let Some(last) = self
                .calibrations
                .iter()
                .rev()
                .find(|c| c.window_title == title)
        {
            return last.calibration.level;
        }
        ZoomLevel::L2
    }

    /// Looks up ONLY the requested `level`'s fitting calibration (never falls back to another level).
    pub fn calibration_for_test_frame(
        &self,
        window_title: &str,
        level: ZoomLevel,
        client_size: Size,
    ) -> Option<Calibration> {
        self.find_fitting_calibration(window_title, level, client_size)
    }

    /// Validates and saves (or replaces) the measured perspective for `(level, client_size)`.
    pub fn upsert_perspective(&mut self, entry: SavedPerspective) -> Result<()> {
        entry.perspective.validate_for_size(entry.crop_size)?;
        self.perspectives
            .retain(|p| !(p.level == entry.level && p.client_size == entry.client_size));
        self.perspectives.push(entry);
        Ok(())
    }

    /// Finds the saved perspective for `level` and optional `client_size` (falls back to the
    /// latest entry for `level` when `client_size` is `None`).
    pub fn find_perspective(
        &self,
        level: ZoomLevel,
        client_size: Option<Size>,
    ) -> Option<&SavedPerspective> {
        match client_size {
            Some(size) => self
                .perspectives
                .iter()
                .rev()
                .find(|p| p.level == level && p.client_size == size),
            None => self.perspectives.iter().rev().find(|p| p.level == level),
        }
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

    #[test]
    fn app_config_round_trip_and_upsert_replaces_same_key() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.game_process_name, "DarkWar.exe");

        let c1 = cal(900, 979, Rect::new(60, 80, 760, 800));
        let c2 = cal(900, 979, Rect::new(40, 60, 800, 820));
        cfg.upsert_calibration("DarkWar".into(), c1)
            .expect("upsert c1");
        cfg.upsert_calibration("DarkWar".into(), c2)
            .expect("upsert replaces c1");

        let l1 = Calibration {
            client_size: Size::new(900, 979),
            level: ZoomLevel::L1,
            crop: Rect::new(20, 40, 820, 840),
        };
        cfg.upsert_calibration("DarkWar".into(), l1)
            .expect("upsert L1");
        assert_eq!(cfg.calibrations.len(), 2);

        // Invalid calibration must be rejected.
        let bad = cal(900, 979, Rect::new(0, 0, 10, 10));
        assert!(matches!(
            cfg.upsert_calibration("DarkWar".into(), bad),
            Err(Error::Invalid(_))
        ));

        let json = serde_json::to_string_pretty(&cfg).expect("serialize");
        let loaded: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(loaded, cfg);

        assert_eq!(loaded.find_calibration("DarkWar", ZoomLevel::L2), Some(c2));
        assert_eq!(
            loaded.find_fitting_calibration("DarkWar", ZoomLevel::L2, Size::new(900, 979)),
            Some(c2)
        );
        assert_eq!(
            loaded.find_fitting_calibration("DarkWar", ZoomLevel::L2, Size::new(490, 1000)),
            None
        );
    }

    #[test]
    fn test_frame_lookup_checks_only_requested_level_and_defaults_to_last_calibrated() {
        let mut cfg = AppConfig::default();
        let size = Size::new(900, 979);
        let l1 = Calibration {
            client_size: size,
            level: ZoomLevel::L1,
            crop: Rect::new(20, 40, 820, 840),
        };
        let l2 = Calibration {
            client_size: size,
            level: ZoomLevel::L2,
            crop: Rect::new(60, 80, 760, 800),
        };

        // Only L1 calibrated -> effective level is L1; L2 lookup must return None (no fallback).
        cfg.upsert_calibration("DarkWar".into(), l1).unwrap();
        assert_eq!(
            cfg.effective_test_frame_level(Some("DarkWar")),
            ZoomLevel::L1
        );
        assert_eq!(
            cfg.calibration_for_test_frame("DarkWar", ZoomLevel::L1, size),
            Some(l1)
        );
        assert_eq!(
            cfg.calibration_for_test_frame("DarkWar", ZoomLevel::L2, size),
            None
        );

        // Now L2 calibrated -> last calibrated for this window becomes L2; both lookups stay distinct.
        cfg.upsert_calibration("DarkWar".into(), l2).unwrap();
        assert_eq!(
            cfg.effective_test_frame_level(Some("DarkWar")),
            ZoomLevel::L2
        );
        assert_eq!(
            cfg.calibration_for_test_frame("DarkWar", ZoomLevel::L1, size),
            Some(l1)
        );
        assert_eq!(
            cfg.calibration_for_test_frame("DarkWar", ZoomLevel::L2, size),
            Some(l2)
        );
    }

    #[test]
    fn app_config_perspective_round_trip_and_upsert_by_level_and_client_size() {
        let mut cfg = AppConfig::default();
        let client = Size::new(900, 979);
        let crop = Size::new(611, 862);
        let p1 = Perspective::from_params(crop, 1.8e-4, 0.0, 0.0).unwrap();
        let p2 = Perspective::from_params(crop, 1.9e-4, -1.0e-6, 0.0).unwrap();

        cfg.upsert_perspective(SavedPerspective {
            level: ZoomLevel::L2,
            client_size: client,
            crop_size: crop,
            perspective: p1,
            measured_at: "20261204-153948".into(),
            recording_folder: "20261204-153948_L2".into(),
            rms_after_px: 0.48,
            max_after_px: 1.47,
        })
        .expect("insert L2");
        cfg.upsert_perspective(SavedPerspective {
            level: ZoomLevel::L2,
            client_size: client,
            crop_size: crop,
            perspective: p2,
            measured_at: "20261204-154000".into(),
            recording_folder: "20261204-154000_L2".into(),
            rms_after_px: 0.45,
            max_after_px: 1.40,
        })
        .expect("replace same level + client_size");
        assert_eq!(cfg.perspectives.len(), 1);

        let json = serde_json::to_string_pretty(&cfg).expect("serialize");
        let loaded: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(loaded, cfg);
        assert_eq!(
            loaded
                .find_perspective(ZoomLevel::L2, Some(client))
                .map(|s| s.perspective),
            Some(p2)
        );
        assert_eq!(loaded.find_perspective(ZoomLevel::L1, Some(client)), None);
        assert_eq!(
            loaded.find_perspective(ZoomLevel::L2, Some(Size::new(800, 900))),
            None
        );
    }
}
