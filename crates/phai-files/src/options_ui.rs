// Made by Phai Studio from options.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Options",
    title: "ตัวเลือก",
    size: [460, 440],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ตัวเลือกของไฟล์", bounds: [22, 16, 416, 32], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "s_open", text: "การเปิด", bounds: [22, 58, 416, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "single_click", text: "คลิกครั้งเดียวเพื่อเปิด (เหมือนลิงก์)", bounds: [22, 82, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "pane", text: "เปิดบานรายละเอียดเมื่อเปิดหน้าต่าง", bounds: [22, 112, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "s_show", text: "การแสดง", bounds: [22, 150, 416, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "icons_only", text: "แสดงไอคอนเสมอ ไม่แสดงรูปย่อ", bounds: [22, 174, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "hidden", text: "แสดงไฟล์และโฟลเดอร์ที่ซ่อนอยู่", bounds: [22, 204, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "full_path", text: "แสดงที่อยู่เต็มในแถบชื่อเรื่อง", bounds: [22, 234, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "s_delete", text: "การลบ", bounds: [22, 272, 416, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "ask_trash", text: "ถามก่อนย้ายไปถังขยะ", bounds: [22, 296, 416, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "restore", text: "คืนค่าเริ่มต้น", bounds: [22, 342, 150, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "restore" },
        Control { kind: Kind::Button, id: "ok", text: "ตกลง", bounds: [126, 394, 100, 32], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "ok" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [232, 394, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::Button, id: "apply", text: "นำไปใช้", bounds: [338, 394, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "apply" },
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
pub trait OptionsEvents {
    fn restore(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ok(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn apply(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: OptionsEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "restore" => events.restore(c),
        "ok" => events.ok(c),
        "cancel" => events.cancel(c),
        "apply" => events.apply(c),
        _ => {}
    }
}
