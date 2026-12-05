use mapstitch_core::Point;
use mapstitch_win::{
    CURSOR_PERSIST_MS, CursorMoveGuard, MAX_CURSOR_DEVIATION_PX, SafetyStopReason, cursor_deviated,
    evaluate_safety, is_foreground_valid,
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

#[test]
fn cursor_move_requires_two_reads_100ms_apart_and_resets_on_return() {
    const {
        assert!(MAX_CURSOR_DEVIATION_PX >= 8);
        assert!(CURSOR_PERSIST_MS >= 100);
    }
    let mut guard = CursorMoveGuard::default();
    let expected = Some(Point::new(500, 400));

    // Single transient jump (e.g. SendInput queue lag or OS tooltip) must NOT stop.
    assert_eq!(
        guard.update(expected, Point::new(700, 400), 1000, 30, CURSOR_PERSIST_MS),
        None
    );
    // Still under 100 ms: still waits.
    assert_eq!(
        guard.update(expected, Point::new(700, 400), 1060, 30, CURSOR_PERSIST_MS),
        None
    );
    // Returns within tolerance: resets persistence timer.
    assert_eq!(
        guard.update(expected, Point::new(504, 402), 1090, 30, CURSOR_PERSIST_MS),
        None
    );

    // Genuine persistent user move across >= 100 ms triggers with distance + elapsed.
    assert_eq!(
        guard.update(expected, Point::new(620, 400), 2000, 30, CURSOR_PERSIST_MS),
        None
    );
    assert_eq!(
        guard.update(expected, Point::new(620, 400), 2105, 30, CURSOR_PERSIST_MS),
        Some((120, 105))
    );
}
