// Made by Phai Studio from center.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Center",
    title: "ศูนย์โปรแกรม",
    size: [760, 520],
    controls: &[
        Control { kind: Kind::Button, id: "installed", text: "โปรแกรมในเครื่อง", bounds: [10, 16, 210, 38], anchor: 3, class: "nav", image: "ok", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Button, id: "updates", text: "อัปเดต", bounds: [10, 60, 210, 38], anchor: 3, class: "nav", image: "update", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Button, id: "windows", text: "โปรแกรม Windows", bounds: [10, 104, 210, 38], anchor: 3, class: "nav", image: "window", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [230, 10, 1, 500], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "", bounds: [248, 17, 496, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "page", text: "", bounds: [248, 66, 496, 390], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "find", text: "หาอัปเดต", bounds: [248, 468, 150, 38], anchor: 9, class: "", image: "search", font_size: 0, bold: false, on_click: "find" },
        Control { kind: Kind::Button, id: "install", text: "ติดตั้งอัปเดต", bounds: [408, 468, 180, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install" },
        Control { kind: Kind::Button, id: "remove", text: "ถอนออก", bounds: [248, 468, 150, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::List, id: "winlist", text: "ยังไม่มีโปรแกรมของ Windows", bounds: [248, 66, 496, 350], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The controls' words in English, by id: `live.english = Some(ENGLISH)` shows the form in English.
pub static ENGLISH: &[(&str, &str)] = &[
];

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CenterEvents {
    fn page(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn find(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn install(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CenterEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page" => events.page(c),
        "find" => events.find(c),
        "install" => events.install(c),
        "remove" => events.remove(c),
        _ => {}
    }
}
