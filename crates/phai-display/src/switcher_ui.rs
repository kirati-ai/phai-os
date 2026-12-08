// Made by Phai Studio from switcher.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Switcher",
    title: "สลับหน้าต่าง",
    size: [744, 246],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 744, 246], anchor: 15, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "cards", text: "", bounds: [15, 16, 714, 200], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The controls' words in English, by id: `live.english = Some(ENGLISH)` shows the form in English.
pub static ENGLISH: &[(&str, &str)] = &[
];

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = include_str!("desktop.css");
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SwitcherEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SwitcherEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
