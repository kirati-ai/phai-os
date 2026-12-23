// Made by Phai Studio from ssh.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Ssh",
    title: "การเข้าดูแลเครื่องทาง SSH",
    size: [600, 1026],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "การเข้าดูแลเครื่องทาง SSH", bounds: [16, 12, 568, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [16, 56, 568, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "ปิดอยู่", bounds: [16, 92, 568, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "host", text: "ลายนิ้วมือของเครื่อง:", bounds: [16, 128, 568, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_you", text: "ใส่รหัสผ่านของคุณก่อน", bounds: [16, 178, 568, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "รหัสผ่านของคุณ", bounds: [16, 210, 280, 36], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "confirm", text: "ยืนยันรหัสผ่าน", bounds: [16, 254, 220, 40], anchor: 3, class: "", image: "ok", font_size: 0, bold: false, on_click: "confirm" },
        Control { kind: Kind::Label, id: "sec_add", text: "เพิ่มกุญแจของผู้ช่วย", bounds: [16, 316, 568, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Text, id: "pub_text", text: "วางบรรทัด ssh-ed25519 ... จากไฟล์ .pub ของผู้ช่วย", bounds: [16, 348, 568, 80], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่มกุญแจ", bounds: [16, 436, 180, 40], anchor: 3, class: "", image: "add", font_size: 0, bold: false, on_click: "add" },
        Control { kind: Kind::Label, id: "sec_keys", text: "กุญแจที่เข้าเครื่องได้", bounds: [16, 498, 568, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "keys", text: "ยังไม่มีกุญแจ", bounds: [16, 530, 568, 150], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove", text: "เอากุญแจออก", bounds: [16, 688, 180, 40], anchor: 3, class: "danger", image: "close", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Label, id: "sec_switch", text: "เปิดหรือปิดทางเข้า", bounds: [16, 750, 568, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "turn_on", text: "เปิดการเข้าทาง SSH", bounds: [16, 782, 220, 40], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "turn_on" },
        Control { kind: Kind::Button, id: "turn_off", text: "ปิดการเข้าทาง SSH", bounds: [248, 782, 220, 40], anchor: 3, class: "", image: "close", font_size: 0, bold: false, on_click: "turn_off" },
        Control { kind: Kind::Label, id: "sec_make", text: "ไม่บังคับ: สร้างกุญแจใหม่ลง USB", bounds: [16, 844, 568, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "drive", text: "ไม่พบ USB", bounds: [16, 876, 568, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "phrase", text: "รหัสผ่านของกุญแจ 8 ตัวขึ้นไป", bounds: [16, 918, 280, 36], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "phrase2", text: "รหัสผ่านของกุญแจอีกครั้ง", bounds: [304, 918, 280, 36], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "make", text: "สร้างกุญแจ", bounds: [16, 962, 180, 40], anchor: 3, class: "", image: "add", font_size: 0, bold: false, on_click: "make" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &[];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    let _ = lang;
    None
}

/// Shows the form in `lang` (`en`; empty, or one it has no words in: its own, Thai): every
/// word changes at once, on the next drawing.
pub fn set_language(live: &mut phai_surface::Live, lang: &str) {
    live.set_words(lang, words(lang));
}

/// The form's title in the language of `table` (`live.words`).
pub fn title_in(table: Option<phai_surface::words::Table>) -> &'static str {
    phai_surface::words::word(table, "form.Title", FORM.title)
}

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
pub trait SshEvents {
    fn confirm(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn turn_on(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn turn_off(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn make(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SshEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "confirm" => events.confirm(c),
        "add" => events.add(c),
        "remove" => events.remove(c),
        "turn_on" => events.turn_on(c),
        "turn_off" => events.turn_off(c),
        "make" => events.make(c),
        _ => {}
    }
}
