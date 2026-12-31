// Made by Phai Studio from dns.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Dns",
    title: "ชื่อเครื่องไผ่ · Phai DNS",
    size: [640, 600],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ชื่อเครื่องในออฟฟิศ", bounds: [24, 16, 440, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [476, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_names", text: "ชื่อที่เครื่องนี้ตอบ", bounds: [24, 96, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "names", text: "ยังไม่มีชื่อ", bounds: [24, 126, 592, 196], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove", text: "ลบชื่อนี้", bounds: [24, 330, 160, 36], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 380, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_name", text: "ชื่อเครื่อง", bounds: [24, 400, 180, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "เช่น printer", bounds: [210, 394, 180, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_addr", text: "IP", bounds: [400, 400, 36, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "addr", text: "เช่น 192.168.1.20", bounds: [436, 394, 180, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่มชื่อ", bounds: [466, 440, 150, 38], anchor: 12, class: "", image: "add", font_size: 0, bold: false, on_click: "add" },
        Control { kind: Kind::Label, id: "l_forward", text: "ชื่ออื่นถามต่อที่", bounds: [24, 498, 180, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "forward", text: "ว่างไว้: ถามที่ที่เครื่องนี้ถามอยู่", bounds: [210, 492, 406, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 548, 420, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [466, 542, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add name"),
    ("addr.Text", "e.g. 192.168.1.20"),
    ("form.Title", "Phai DNS"),
    ("forward.Text", "Empty: where this server asks now"),
    ("l_addr.Text", "IP"),
    ("l_forward.Text", "Ask other names at"),
    ("l_name.Text", "Machine name"),
    ("l_names.Text", "Names this server answers"),
    ("name.Text", "e.g. printer"),
    ("names.Text", "No names yet"),
    ("remove.Text", "Remove name"),
    ("save.Text", "Save"),
    ("state.Text", "Reading…"),
    ("title.Text", "The office's machine names"),
    ("toggle.Text", "Turn on"),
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
pub const OWN_CSS: &str = "#l_names { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait DnsEvents {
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
pub fn clicked<E: DnsEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "remove" => events.remove(c),
        "add" => events.add(c),
        "save" => events.save(c),
        _ => {}
    }
}
