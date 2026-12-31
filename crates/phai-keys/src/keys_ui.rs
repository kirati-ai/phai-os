// Made by Phai Studio from keys.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Keys",
    title: "กุญแจ SSH ไผ่ · Phai SSH Keys",
    size: [720, 560],
    controls: &[
        Control { kind: Kind::Label, id: "mine_title", text: "กุญแจของฉัน", bounds: [24, 16, 672, 34], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "mine_note", text: "ใช้เข้าเครื่องอื่นทาง SSH โดยไม่ต้องพิมพ์รหัสผ่าน ส่งกุญแจสาธารณะให้เจ้าของเครื่องนั้น ส่วนกุญแจส่วนตัวอยู่ในเครื่องนี้เท่านั้น", bounds: [24, 52, 672, 44], anchor: 7, class: "dim wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_mine", text: "ลายนิ้วมือ", bounds: [24, 104, 110, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_mine", text: "", bounds: [140, 104, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_public", text: "", bounds: [24, 134, 516, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "make", text: "สร้างกุญแจ", bounds: [24, 168, 170, 38], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "make" },
        Control { kind: Kind::Button, id: "copy", text: "คัดลอกกุญแจสาธารณะ", bounds: [24, 168, 230, 38], anchor: 3, class: "", image: "copy", font_size: 0, bold: false, on_click: "copy" },
        Control { kind: Kind::Picture, id: "qr", text: "", bounds: [561, 100, 135, 135], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line1", text: "", bounds: [24, 240, 672, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "allowed_title", text: "กุญแจที่เข้าเครื่องนี้ได้", bounds: [24, 254, 672, 34], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "allowed_note", text: "", bounds: [24, 290, 672, 44], anchor: 7, class: "dim wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "allowed", text: "ยังไม่มีกุญแจที่เข้าเครื่องนี้ได้", bounds: [24, 338, 672, 152], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่มกุญแจ", bounds: [24, 502, 150, 38], anchor: 9, class: "", image: "add", font_size: 0, bold: false, on_click: "add" },
        Control { kind: Kind::Button, id: "remove", text: "เอาออก", bounds: [184, 502, 130, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add a key"),
    ("allowed.Text", "No key can log in here yet"),
    ("allowed_title.Text", "Keys that can log in here"),
    ("copy.Text", "Copy the public key"),
    ("form.Title", "Phai SSH Keys"),
    ("k_mine.Text", "Fingerprint"),
    ("make.Text", "Make a key"),
    ("mine_note.Text", "Log in to other computers by SSH without typing a password. Give the public key to the other computer's owner; the private key stays on this computer only."),
    ("mine_title.Text", "My key"),
    ("remove.Text", "Remove"),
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait KeysEvents {
    fn make(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn copy(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: KeysEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "make" => events.make(c),
        "copy" => events.copy(c),
        "add" => events.add(c),
        "remove" => events.remove(c),
        _ => {}
    }
}
