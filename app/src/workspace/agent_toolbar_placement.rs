//! Fork: where a window's coding agent toolbar sits.
//!
//! A window without a top bar has the session header (see `view::frameless`), and the coding
//! agent toolbar's controls move into it, so the terminals of that window leave the toolbar out
//! under the agent and give its row back to the agent. The workspace of each window records here
//! whether its toolbar sits in the header and tells its terminals when that changes; the
//! terminals read it when they decide where the toolbar goes.
//!
//! It is kept per thread, outside any view or model. Terminals decide while the workspace that
//! owns the answer may be in the middle of an update, and reading a view that is being updated
//! panics (a circular view reference). A new singleton model would have to be registered in
//! every test app that makes a terminal. The UI runs on one thread, and each test app runs on a
//! thread of its own, so nothing is shared between apps.

use std::cell::RefCell;
use std::collections::HashSet;

use warpui::WindowId;

thread_local! {
    static WINDOWS_WITH_TOOLBAR_IN_SESSION_HEADER: RefCell<HashSet<WindowId>> =
        RefCell::new(HashSet::new());
}

/// Whether the coding agent toolbar of `window_id` sits in its session header.
pub(crate) fn is_in_session_header(window_id: WindowId) -> bool {
    WINDOWS_WITH_TOOLBAR_IN_SESSION_HEADER.with(|windows| windows.borrow().contains(&window_id))
}

/// Records whether the coding agent toolbar of `window_id` sits in its session header, and
/// returns whether that changed.
pub(crate) fn set_in_session_header(window_id: WindowId, in_header: bool) -> bool {
    WINDOWS_WITH_TOOLBAR_IN_SESSION_HEADER.with(|windows| {
        let mut windows = windows.borrow_mut();
        if in_header {
            windows.insert(window_id)
        } else {
            windows.remove(&window_id)
        }
    })
}

#[cfg(test)]
#[path = "agent_toolbar_placement_tests.rs"]
mod tests;
