use mapstitch_core::Point;
use mapstitch_win::{
    MAX_CURSOR_DEVIATION_PX, SafetyStopReason, cursor_deviated, evaluate_safety,
    is_foreground_valid,
};

#[test]
fn cursor_deviation_triggers_only_beyond_30_px() {
    assert_eq!(MAX_CURSOR_DEVIATION_PX, 30);
    assert!(!cursor_deviated(
        None,
        Point::new(500, 500),
        MAX_CURSOR_DEVIATION_PX
    ));
    let expected = Some(Point::new(400, 300));
    assert!(!cursor_deviated(
        expected,
        Point::new(430, 300),
        MAX_CURSOR_DEVIATION_PX
    ));
    assert!(!cursor_deviated(
        expected,
        Point::new(421, 321),
        MAX_CURSOR_DEVIATION_PX
    ));
    assert!(cursor_deviated(
        expected,
        Point::new(431, 300),
        MAX_CURSOR_DEVIATION_PX
    ));
    assert!(cursor_deviated(
        expected,
        Point::new(422, 322),
        MAX_CURSOR_DEVIATION_PX
    ));
}

#[test]
fn foreground_and_safety_decision_priority() {
    assert!(is_foreground_valid(0x1234, 0x1234));
    assert!(!is_foreground_valid(0x9999, 0x1234));
    assert!(!is_foreground_valid(0, 0));

    assert_eq!(evaluate_safety(false, false, true, false), None);
    assert_eq!(
        evaluate_safety(true, true, false, true),
        Some(SafetyStopReason::UserRequested)
    );
    assert_eq!(
        evaluate_safety(false, true, false, true),
        Some(SafetyStopReason::Hotkey)
    );
    assert_eq!(
        evaluate_safety(false, false, false, true),
        Some(SafetyStopReason::FocusLost)
    );
    assert_eq!(
        evaluate_safety(false, false, true, true),
        Some(SafetyStopReason::CursorMoved)
    );
}
