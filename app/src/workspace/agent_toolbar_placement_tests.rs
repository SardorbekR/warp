use warpui::WindowId;

use super::{is_in_session_header, set_in_session_header};

#[test]
fn a_window_keeps_its_toolbar_under_the_agent_until_told_otherwise() {
    assert!(!is_in_session_header(WindowId::new()));
}

#[test]
fn setting_the_placement_reports_only_real_changes() {
    let window_id = WindowId::new();

    assert!(set_in_session_header(window_id, true));
    assert!(is_in_session_header(window_id));
    assert!(!set_in_session_header(window_id, true));

    assert!(set_in_session_header(window_id, false));
    assert!(!is_in_session_header(window_id));
    assert!(!set_in_session_header(window_id, false));
}

#[test]
fn each_window_has_its_own_placement() {
    let in_header = WindowId::new();
    let under_agent = WindowId::new();

    set_in_session_header(in_header, true);

    assert!(is_in_session_header(in_header));
    assert!(!is_in_session_header(under_agent));
}
