// Made by Phai Studio from time.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Time",
    title: "นาฬิกาไผ่ · Phai Clock",
    size: [640, 600],
    controls: &[
        Control { kind: Kind::Label, id: "now", text: "--:--:--", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_servers", text: "ถามเวลาจาก", bounds: [24, 96, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "servers", text: "ไม่ได้ถามใคร ใช้นาฬิกาของเครื่องเอง", bounds: [24, 126, 592, 190], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "remove_hint", text: "เลือกเซิร์ฟเวอร์ในรายการเพื่อลบ", bounds: [24, 333, 430, 26], anchor: 9, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove", text: "ลบออก", bounds: [466, 326, 150, 40], anchor: 12, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Edit, id: "server", text: "เช่น time.navy.mi.th", bounds: [24, 380, 430, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่ม", bounds: [466, 379, 150, 40], anchor: 12, class: "", image: "add", font_size: 0, bold: false, on_click: "add" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 436, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "serve", text: "ให้เครื่องในออฟฟิศตั้งเวลาจากเครื่องนี้", bounds: [24, 454, 592, 28], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "find", text: "ถามเวลาจาก Phai Server เครื่องอื่นในวงแลนด้วย", bounds: [24, 490, 592, 28], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 548, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add"),
    ("find.Text", "Also ask the other Phai Servers on the LAN"),
    ("form.Title", "Phai Clock"),
    ("l_servers.Text", "Time from"),
    ("remove.Text", "Remove"),
    ("remove_hint.Text", "Choose a server in the list to remove it"),
    ("serve.Text", "The office's machines set their clocks from this one"),
    ("server.Text", "e.g. time.navy.mi.th"),
    ("servers.Text", "No server: this machine's own clock"),
    ("state.Text", "Reading…"),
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
pub const OWN_CSS: &str = "#l_servers { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait TimeEvents {
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: TimeEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "remove" => events.remove(c),
        "add" => events.add(c),
        _ => {}
    }
}
