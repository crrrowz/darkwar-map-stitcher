//! Pure survey record, grid planner estimate, and client-size validity rules.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::geometry::{Rect, Size};
use crate::settings::{CaptureSettings, ZoomLevel};

/// Default overlap fraction used by the survey grid estimator (`0.35`).
pub const DEFAULT_SURVEY_OVERLAP: f32 = 0.35;

/// Fallback stroke duration when no measured stroke duration is available yet.
pub const DEFAULT_ESTIMATE_STROKE_MS: u64 = 1_000;

/// Why an existing [`SurveyRecord`] is no longer valid for the current game window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurveyInvalidReason {
    ClientSizeChanged,
}

/// Persistent survey record stored next to `calibration.json` in the config directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyRecord {
    pub window_title: String,
    pub level: ZoomLevel,
    pub client_size: Size,
    pub crop: Rect,
    pub width_px: Option<u32>,
    pub height_px: Option<u32>,
    pub strokes: u32,
    pub width_strokes: u32,
    pub height_strokes: u32,
    pub width_duration_ms: u64,
    pub height_duration_ms: u64,
    pub width_partial: bool,
    pub height_partial: bool,
    pub reference_frame_file: Option<String>,
    pub date: String,
}

impl SurveyRecord {
    /// Average milliseconds per measured survey stroke, or `DEFAULT_ESTIMATE_STROKE_MS` if zero.
    pub fn avg_stroke_ms(&self) -> u64 {
        let total_ms = self
            .width_duration_ms
            .saturating_add(self.height_duration_ms);
        let total_strokes = self.width_strokes.saturating_add(self.height_strokes);
        if total_strokes == 0 || total_ms == 0 {
            DEFAULT_ESTIMATE_STROKE_MS
        } else {
            (total_ms / total_strokes as u64).max(1)
        }
    }
}

/// Estimated full-capture grid derived from measured map dimensions and current crop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridEstimate {
    pub columns: u32,
    pub rows: u32,
    pub keyframes: u32,
    pub expected_minutes: f32,
    pub estimated_mb: f32,
}

/// Validity evaluation of a [`SurveyRecord`] against the current window and crop.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveyEvaluation {
    pub valid: bool,
    pub invalid_reason: Option<SurveyInvalidReason>,
    pub grid: Option<GridEstimate>,
}

/// Estimates columns, rows, keyframes, expected duration in minutes, and disk size in MiB.
pub fn estimate_grid(
    map_width_px: u32,
    map_height_px: u32,
    crop: Rect,
    overlap: f32,
    avg_stroke_ms: u64,
) -> Result<GridEstimate> {
    if map_width_px == 0 || map_height_px == 0 {
        return Err(Error::Invalid("survey map dimensions must be > 0".into()));
    }
    if crop.size.width < CaptureSettings::MIN_CROP_SIDE
        || crop.size.height < CaptureSettings::MIN_CROP_SIDE
    {
        return Err(Error::Invalid("crop is smaller than MIN_CROP_SIDE".into()));
    }
    if !overlap.is_finite()
        || !(CaptureSettings::MIN_OVERLAP..=CaptureSettings::MAX_OVERLAP).contains(&overlap)
    {
        return Err(Error::Invalid(format!(
            "overlap {overlap} outside {}..={}",
            CaptureSettings::MIN_OVERLAP,
            CaptureSettings::MAX_OVERLAP
        )));
    }

    let cw = crop.size.width;
    let ch = crop.size.height;
    let step_x = ((cw as f64) * (1.0 - overlap as f64)).floor().max(1.0) as u32;
    let step_y = ((ch as f64) * (1.0 - overlap as f64)).floor().max(1.0) as u32;

    let columns = if map_width_px <= cw {
        1
    } else {
        1 + (map_width_px - cw).div_ceil(step_x)
    };
    let rows = if map_height_px <= ch {
        1
    } else {
        1 + (map_height_px - ch).div_ceil(step_y)
    };
    let keyframes = columns.saturating_mul(rows);

    let stroke_ms = if avg_stroke_ms > 0 {
        avg_stroke_ms
    } else {
        DEFAULT_ESTIMATE_STROKE_MS
    };
    let expected_minutes = (keyframes as f64 * stroke_ms as f64 / 60_000.0) as f32;

    // 24-bit BMP per keyframe (matching `encode_bmp`) + ~0.2 B/px JPEG pyramid overhead.
    let bmp_row_stride = (cw as u64 * 3 + 3) & !3;
    let bmp_bytes = 54u64 + bmp_row_stride.saturating_mul(ch as u64);
    let source_bytes = (keyframes as u64).saturating_mul(bmp_bytes);
    let pyramid_bytes = (map_width_px as u64).saturating_mul(map_height_px as u64) / 5;
    let estimated_mb =
        ((source_bytes.saturating_add(pyramid_bytes)) as f64 / (1024.0 * 1024.0)) as f32;

    Ok(GridEstimate {
        columns,
        rows,
        keyframes,
        expected_minutes,
        estimated_mb,
    })
}

/// Checks whether `survey` is still valid for `current_client_size` and computes the grid estimate
/// using `current_crop` (reusing the survey when only the crop changed on the same client size).
pub fn validate_survey_for_window(
    survey: &SurveyRecord,
    current_client_size: Size,
    current_crop: Rect,
    overlap: f32,
) -> Result<SurveyEvaluation> {
    if survey.client_size != current_client_size {
        return Ok(SurveyEvaluation {
            valid: false,
            invalid_reason: Some(SurveyInvalidReason::ClientSizeChanged),
            grid: None,
        });
    }
    let grid = match (survey.width_px, survey.height_px) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some(estimate_grid(
            w,
            h,
            current_crop,
            overlap,
            survey.avg_stroke_ms(),
        )?),
        _ => None,
    };
    Ok(SurveyEvaluation {
        valid: true,
        invalid_reason: None,
        grid,
    })
}

/// True when saving a calibration with `new_client_size` invalidates an existing survey.
pub fn calibration_invalidates_survey(
    existing_survey: Option<&SurveyRecord>,
    new_client_size: Size,
) -> bool {
    existing_survey.is_some_and(|s| s.client_size != new_client_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_grid_inputs() {
        let crop = Rect::new(0, 0, 600, 700);
        assert!(matches!(
            estimate_grid(0, 1000, crop, 0.35, 1000),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            estimate_grid(1000, 1000, Rect::new(0, 0, 32, 700), 0.35, 1000),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            estimate_grid(1000, 1000, crop, 0.95, 1000),
            Err(Error::Invalid(_))
        ));
    }
}
