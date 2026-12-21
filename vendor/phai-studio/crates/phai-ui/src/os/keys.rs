//! Keys, as `crate::keys` on Windows: what a program's code asks on Linux. A drawn window's menu keys are
//! the menu rows' own (`crate::os::menu`), so a command never knows here which control a key was pressed in.

use crate::os::win::HWND;

/// The control the key was pressed in while the command it chose is handled: `None` here (as for a click on
/// the menu or a button on Windows), so a program does what the command does wherever it was chosen.
pub fn from_key() -> Option<HWND> {
    None
}

/// Whether `h` is `control` (a drawn control has no windows inside it).
pub fn is_in(h: HWND, control: HWND) -> bool {
    h == control
}

/// In window `form`, key `also` does what the menu item with key `key` does (`alias(h, "Ctrl+E", "F5")`).
/// Not on Linux yet: false, the item's own key still works.
pub fn alias(_form: HWND, _also: &str, _key: &str) -> bool {
    false
}
