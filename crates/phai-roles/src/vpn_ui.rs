// Made by Phai Studio from vpn.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Vpn",
    title: "ทางเข้าออฟฟิศ · Phai VPN",
    size: [640, 740],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ทางเข้าออฟฟิศจากที่บ้าน", bounds: [24, 16, 440, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [476, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_endpoint", text: "ที่อยู่ให้อุปกรณ์ต่อเข้ามา", bounds: [24, 98, 180, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "endpoint", text: "ชื่อหรือ IP ภายนอกของออฟฟิศ", bounds: [210, 92, 406, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "office_lan", text: "เข้าเครื่องอื่นในออฟฟิศได้ด้วย", bounds: [24, 140, 290, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "totp", text: "ลงชื่อด้วยรหัส 6 หลักจากมือถือด้วย", bounds: [324, 140, 292, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 182, 592, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_devices", text: "อุปกรณ์ที่ต่อเข้ามาได้", bounds: [24, 200, 300, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "remove", text: "ลบอุปกรณ์", bounds: [466, 196, 150, 34], anchor: 6, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::List, id: "devices", text: "ยังไม่มีอุปกรณ์", bounds: [24, 236, 592, 196], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "user", text: "ชื่อผู้ใช้ของคนนั้น", bounds: [24, 444, 200, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "device", text: "ชื่ออุปกรณ์ (ว่างได้)", bounds: [232, 444, 216, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่มอุปกรณ์", bounds: [456, 444, 160, 38], anchor: 12, class: "", image: "add", font_size: 0, bold: false, on_click: "add" },
        Control { kind: Kind::Label, id: "l_file", text: "ไฟล์ของอุปกรณ์ใหม่จะขึ้นที่นี่ครั้งเดียว", bounds: [24, 494, 404, 26], anchor: 9, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Text, id: "file", text: "", bounds: [24, 524, 404, 154], anchor: 9, class: "readonly", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "qr", text: "QR ของไฟล์อุปกรณ์", bounds: [440, 494, 176, 176], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 696, 420, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [466, 690, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add device"),
    ("device.Text", "Device name (may be empty)"),
    ("devices.Text", "No devices yet"),
    ("endpoint.Text", "The office's outside name or IP"),
    ("form.Title", "Phai VPN"),
    ("l_devices.Text", "Devices that may come in"),
    ("l_endpoint.Text", "Address devices dial"),
    ("l_file.Text", "A new device's file shows here, once"),
    ("office_lan.Text", "Reach the office's other machines too"),
    ("qr.Text", "QR code of the device's file"),
    ("remove.Text", "Remove device"),
    ("save.Text", "Save"),
    ("state.Text", "Reading…"),
    ("title.Text", "The way into the office from home"),
    ("toggle.Text", "Turn on"),
    ("totp.Text", "Sign in with a 6-digit phone code too"),
    ("user.Text", "The person's user name"),
];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    match lang {
        "en" => Some(WORDS_EN),
        _ => None,
    }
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
pub const OWN_CSS: &str = "#l_devices { font-weight: bold }\n#l_file { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait VpnEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: VpnEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "remove" => events.remove(c),
        "add" => events.add(c),
        "save" => events.save(c),
        _ => {}
    }
}
