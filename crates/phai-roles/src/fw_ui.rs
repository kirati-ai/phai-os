// Made by Phai Studio from fw.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Fw",
    title: "ไฟร์วอลล์ไผ่ · Phai Firewall",
    size: [640, 648],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ช่องที่เปิดรับจากเครือข่าย", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_ports", text: "ช่องที่เปิดอยู่", bounds: [24, 96, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "ports", text: "ยังไม่มีช่องที่เปิด", bounds: [24, 126, 592, 250], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "close_hint", text: "ช่องของระบบปิดได้ด้วยการปิดบริการนั้น", bounds: [24, 392, 430, 26], anchor: 9, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "close", text: "ปิดช่องนี้", bounds: [466, 386, 150, 40], anchor: 12, class: "", image: "delete", font_size: 0, bold: false, on_click: "close" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 440, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_new", text: "เปิดช่องใหม่", bounds: [24, 454, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "l_port", text: "พอร์ต", bounds: [24, 498, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "port", text: "เช่น 8080", bounds: [110, 492, 110, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "proto", text: "", bounds: [232, 492, 110, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "who", text: "", bounds: [354, 492, 262, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_what", text: "ใช้ทำอะไร", bounds: [24, 544, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "what", text: "เช่น โปรแกรมบัญชีของร้าน", bounds: [110, 538, 506, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 598, 430, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open", text: "เปิดช่อง", bounds: [466, 592, 150, 40], anchor: 12, class: "primary", image: "add", font_size: 0, bold: false, on_click: "open" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("close.Text", "Close port"),
    ("close_hint.Text", "The system's ports close when their service is turned off"),
    ("form.Title", "Phai Firewall"),
    ("l_new.Text", "Open a port"),
    ("l_port.Text", "Port"),
    ("l_ports.Text", "Open ports"),
    ("l_what.Text", "For"),
    ("open.Text", "Open port"),
    ("port.Text", "e.g. 8080"),
    ("ports.Text", "No port is open"),
    ("state.Text", "Reading…"),
    ("title.Text", "Ports open to the network"),
    ("what.Text", "e.g. the shop's accounts"),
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
pub const OWN_CSS: &str = "#l_ports { font-weight: bold }\n#l_new { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait FwEvents {
    fn close(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: FwEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "close" => events.close(c),
        "open" => events.open(c),
        _ => {}
    }
}
