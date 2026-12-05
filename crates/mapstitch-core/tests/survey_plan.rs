use mapstitch_core::{
    DEFAULT_SURVEY_OVERLAP, Rect, Size, SurveyInvalidReason, SurveyRecord, ZoomLevel,
    calibration_invalidates_survey, estimate_grid, validate_survey_for_window,
};

#[test]
fn estimates_15000_square_at_611x862_crop_with_35_percent_overlap() {
    let crop = Rect::new(60, 80, 611, 862);
    let est =
        estimate_grid(15_000, 15_000, crop, DEFAULT_SURVEY_OVERLAP, 1_200).expect("grid estimate");
    println!("P3A-PLAN 15000x15000 @ 611x862: {est:?}");
    assert_eq!(est.columns, 38);
    assert_eq!(est.rows, 27);
    assert_eq!(est.keyframes, 1026);
    assert!(
        (est.expected_minutes - (1026.0 * 1.2 / 60.0)).abs() < 0.01,
        "unexpected minutes: {}",
        est.expected_minutes
    );
    assert!(est.estimated_mb > 1000.0 && est.estimated_mb < 2500.0);
}

#[test]
fn new_crop_on_same_client_size_reuses_survey_and_different_client_size_invalidates_it() {
    let survey = SurveyRecord {
        window_title: "DarkWar".into(),
        level: ZoomLevel::L2,
        client_size: Size::new(900, 979),
        crop: Rect::new(60, 80, 611, 862),
        width_px: Some(15_000),
        height_px: Some(15_000),
        strokes: 60,
        width_strokes: 35,
        height_strokes: 25,
        width_duration_ms: 42_000,
        height_duration_ms: 30_000,
        width_partial: false,
        height_partial: false,
        reference_frame_file: Some("survey_L2_ref.bmp".into()),
        date: "20261204-200000".into(),
    };

    // Same client size, wider new crop -> reused and grid recomputed.
    let new_crop = Rect::new(40, 60, 760, 800);
    let reused = validate_survey_for_window(
        &survey,
        Size::new(900, 979),
        new_crop,
        DEFAULT_SURVEY_OVERLAP,
    )
    .expect("eval reused");
    assert!(reused.valid);
    assert_eq!(reused.invalid_reason, None);
    let grid = reused.grid.expect("grid");
    assert_eq!(grid.columns, 30);
    assert_eq!(grid.rows, 29);
    assert!(!calibration_invalidates_survey(
        Some(&survey),
        Size::new(900, 979)
    ));

    // Different client size -> invalid!
    let invalid = validate_survey_for_window(
        &survey,
        Size::new(1280, 720),
        Rect::new(60, 80, 800, 560),
        DEFAULT_SURVEY_OVERLAP,
    )
    .expect("eval invalid");
    assert!(!invalid.valid);
    assert_eq!(
        invalid.invalid_reason,
        Some(SurveyInvalidReason::ClientSizeChanged)
    );
    assert_eq!(invalid.grid, None);
    assert!(calibration_invalidates_survey(
        Some(&survey),
        Size::new(1280, 720)
    ));
}
