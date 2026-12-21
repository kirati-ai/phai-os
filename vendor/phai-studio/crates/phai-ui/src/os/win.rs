//! Handles. A control is `Copy` on Windows (a window handle); here it is its number among the
//! form's controls, so a program's code copies controls the same way.

/// A control or a window - Windows' HWND, as the code Studio writes and the program's code pass
/// it around. 0 is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HWND(pub u32);

impl HWND {
    /// No control.
    pub fn is_invalid(self) -> bool {
        self.0 == 0
    }
}

/// Shows a message with OK - WinForms' MessageBox.Show.
pub fn message(text: &str) {
    crate::os::form::message_box(HWND(0), text, "", crate::os::form::MessageBoxButtons::Ok, crate::os::form::MessageBoxIcon::Information);
}

/// A control shown or hidden (Visible), as `crate::win::show` on Windows.
pub fn show(h: impl Into<HWND>, on: bool) {
    crate::os::form::set_visible(h.into(), on)
}

/// A control usable or greyed (Enabled), as `crate::win::enable` on Windows.
pub fn enable(h: impl Into<HWND>, on: bool) {
    let Some((_, id)) = crate::os::form::ctl_of(h.into()) else { return };
    crate::os::form::with_live(|l| {
        if on {
            l.off.remove(&id);
        } else {
            l.off.insert(id);
        }
    });
}

/// A program photographed (`PHAI_SHOT`, `PHAI_PICTURE`) or driven by a test (`PHAI_QUIET`): it asks nothing
/// of the person at the computer and reaches no server of its own accord (an update check).
pub fn quiet() -> bool {
    ["PHAI_SHOT", "PHAI_QUIET", "PHAI_PICTURE"].iter().any(|v| std::env::var_os(v).is_some())
}

/// After the theme changed: the window drawn again. A drawn window draws every control from the theme each
/// time, so there is nothing to make again.
pub fn retheme(_top: HWND) {}

/// [`retheme`] for every window.
pub fn retheme_all() {}

/// A control's own look in CSS declarations (`background: #00758f; color: #ffffff`), as Windows'
/// `set_own_style`: drawn over the theme's as `#id { ... }` (the form's BackColor and ForeColor of a badge).
pub fn set_own_style(h: HWND, decls: &str) -> Result<(), String> {
    crate::os::form::set_own(h, decls);
    Ok(())
}

/// The font families a person may choose from: the one Phai draws its words with on Linux (it travels with
/// the program, so Thai is drawn right on any machine).
pub fn font_names() -> Vec<String> {
    vec!["Phai".to_string()]
}

