use settings::Setting as _;

use super::ZoomLevel;

#[test]
fn zoom_levels_rise_and_hold_the_default() {
    assert!(
        ZoomLevel::VALUES.windows(2).all(|pair| pair[0] < pair[1]),
        "zoom levels should be listed lowest first, without repeats",
    );
    assert!(ZoomLevel::VALUES.contains(&ZoomLevel::default_value()));
}

/// Fork: the zoom keys move 5% at a time up to 150%, then by the larger steps.
#[test]
fn zoom_steps_by_five_percent_up_to_150() {
    assert_eq!(ZoomLevel::adjacent(100, true), 105);
    assert_eq!(ZoomLevel::adjacent(105, true), 110);
    assert_eq!(ZoomLevel::adjacent(110, true), 115);
    assert_eq!(ZoomLevel::adjacent(100, false), 95);
    assert_eq!(ZoomLevel::adjacent(145, true), 150);
    assert_eq!(ZoomLevel::adjacent(150, true), 175);
    assert_eq!(ZoomLevel::adjacent(175, false), 150);
}

#[test]
fn zoom_stays_at_either_end() {
    assert_eq!(ZoomLevel::adjacent(350, true), 350);
    assert_eq!(ZoomLevel::adjacent(50, false), 50);
}

/// A level typed into the settings file steps to the nearest listed level, rather than not at all.
#[test]
fn zoom_steps_from_an_unlisted_level() {
    assert_eq!(ZoomLevel::adjacent(117, true), 120);
    assert_eq!(ZoomLevel::adjacent(117, false), 115);
    assert_eq!(ZoomLevel::adjacent(400, false), 350);
    assert_eq!(ZoomLevel::adjacent(400, true), 400);
    assert_eq!(ZoomLevel::adjacent(20, true), 50);
}
