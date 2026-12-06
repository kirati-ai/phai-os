// Made by Phai Studio from install.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Install",
    title: "แอป Windows",
    size: [560, 300],
    controls: &[
        Control { kind: Kind::Panel, id: "icon", text: "", bounds: [28, 30, 72, 72], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ติดตั้งโปรแกรมนี้ไหม", bounds: [120, 30, 420, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "detail", text: "", bounds: [120, 72, 420, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "file", text: "", bounds: [120, 100, 420, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [28, 140, 504, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "โปรแกรม Windows จะอยู่ในกล่องของตัวเอง แยกจากโปรแกรมอื่น ถอนออกได้ทั้งกล่อง", bounds: [28, 156, 504, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note2", text: "ใช้ได้กับโปรแกรมส่วนใหญ่ ไดรเวอร์และเกมที่มีระบบกันโกงใช้ไม่ได้", bounds: [28, 184, 504, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [28, 240, 120, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::Button, id: "open", text: "เปิดเลย", bounds: [236, 240, 130, 38], anchor: 9, class: "", image: "window", font_size: 0, bold: false, on_click: "open_now" },
        Control { kind: Kind::Button, id: "install", text: "ติดตั้ง", bounds: [382, 240, 150, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install" },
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
pub trait InstallEvents {
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_now(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn install(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: InstallEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "cancel" => events.cancel(c),
        "open_now" => events.open_now(c),
        "install" => events.install(c),
        _ => {}
    }
}
