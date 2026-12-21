//! A control's properties set by name, as `crate::props` on Windows: those a program's code calls on Linux.

use crate::os::win::HWND;

/// While it lives, the program is busy: on Windows the mouse shows the wait cursor. A drawn window draws its
/// own pointer and keeps drawing while the program works on its own thread, so nothing changes here; the
/// same guard, so a program's code is the same.
pub struct Busy(());

/// The program is busy until the guard is dropped (`let _busy = phai_ui::props::busy();`).
pub fn busy() -> Busy {
    Busy(())
}

/// Whether a grid's rows copied (Ctrl+C, `copy_rows`) begin with its headings.
pub fn copy_headers(h: HWND, on: bool) {
    crate::os::grid::set_copy_headers(h, on);
}

/// TabStrip: off, a tab control's tabs are not shown when the program runs - it chooses the page itself (an
/// Options window's tree), its pages shown as ever.
pub fn tab_strip(h: HWND, on: bool) {
    crate::os::form::with_ctl(h, |c| c.no_strip = !on);
}

/// FixedPanel of a split container: `panel2`, its second pane keeps its size as the window is sized and the first
/// takes the change (a list of messages under the work, a pane at the right); else the first keeps its own.
pub fn fixed_panel(h: HWND, which: &str) {
    crate::os::ctl::with_split(h, |s| s.keep = (which == "panel2").then_some(0));
    keep_second(h);
}

/// The kept second pane's size from where the bar is in the split as designed.
pub(crate) fn keep_second(h: HWND) {
    let Some((w, ht)) = crate::os::form::with_ctl(h, |c| (c.place.w, c.place.h)) else { return };
    crate::os::ctl::with_split(h, |s| s.move_to(s.distance, if s.vertical { w } else { ht }));
}

/// WordWrap: off, a text area's long lines run on past its edge (cut there) instead of wrapping - a log, a build's
/// output: its lines are found without measuring a letter, so 100,000 of them draw as quickly as ten.
pub fn word_wrap(h: HWND, on: bool) {
    if let Some((_, id)) = crate::os::form::ctl_of(h) {
        crate::os::form::with_live(|l| l.edits.entry(id).or_default().nowrap = !on);
    }
}

/// A combo whose words can be typed in its box as well as chosen from its list (Windows' DropDown; a `.phf` combo's
/// `editable`): letters, Backspace and Ctrl+V change its words, Enter makes them its choice (its `on_change`).
pub fn editable(h: HWND, on: bool) {
    if let Some((_, id)) = crate::os::form::ctl_of(h) {
        crate::os::form::with_live(|l| l.combos.entry(id).or_default().editable = on);
    }
}

/// The hint a text box shows while it is empty (PlaceholderText).
pub fn placeholder(h: HWND, hint: &str) {
    crate::os::form::set_placeholder(h, hint);
}

/// Where a label's words sit (TextAlign): `center`, `right`, else to the left - as on Windows.
pub fn text_align(h: HWND, align: &str) {
    let a = match align {
        "center" => "center",
        "right" => "right",
        _ => "",
    };
    crate::os::form::with_ctl(h, |c| c.align = a);
}

/// The pictures a list's rows or a tree's nodes show (`FOLDER #d9a400, DOCUMENT`), as on Windows: Phai's own icons.
pub fn icons(h: HWND, icons: &str) {
    if crate::os::form::with_ctl(h, |c| c.kind == "tree") == Some(true) {
        crate::os::ctl::TreeView(h).set_icons(icons);
    } else {
        crate::os::ctl::ListView(h).set_icons(icons);
    }
}

/// Each column's words to the left, centre or right, in order (`left, right, left`); the first stays left, as
/// Windows keeps it.
pub fn column_align(h: HWND, aligns: &str) {
    crate::os::grid::column_align(h, aligns);
}

/// A button's icon before its words (Button.Image), by its glyph's name (`NEW`, `DELETE`, `UP`: [`crate::glyph`]): Phai's
/// icon of the same meaning ([`crate::os::menu::icon_of`]); a name Phai has no icon for, or empty, shows its words alone.
pub fn glyph(h: HWND, name: &str) {
    let icon = crate::glyph::by_name(name.trim()).and_then(crate::os::menu::icon_of).unwrap_or("");
    crate::os::form::with_ctl(h, |c| c.image = icon);
}
