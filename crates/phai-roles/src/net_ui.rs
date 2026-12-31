// Made by Phai Studio from net.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Net",
    title: "เครือข่ายไผ่ · Phai Network",
    size: [640, 516],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "การ์ดเครือข่ายของเครื่องนี้", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_cards", text: "การ์ดเครือข่าย", bounds: [24, 96, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "cards", text: "ไม่พบการ์ดเครือข่าย", bounds: [24, 126, 592, 112], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 252, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_card", text: "เลือกการ์ดในรายการ", bounds: [24, 268, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "l_way", text: "รับที่อยู่", bounds: [24, 314, 96, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "way", text: "", bounds: [124, 308, 186, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_address", text: "ที่อยู่ IP", bounds: [24, 362, 96, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "address", text: "เช่น 192.168.1.10", bounds: [124, 356, 186, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_mask", text: "Subnet", bounds: [334, 362, 92, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "mask", text: "เช่น 255.255.255.0", bounds: [430, 356, 186, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_gateway", text: "Gateway", bounds: [24, 410, 96, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "gateway", text: "เช่น 192.168.1.1", bounds: [124, 404, 186, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_dns", text: "DNS", bounds: [334, 410, 92, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "dns", text: "เช่น 192.168.1.1", bounds: [430, 404, 186, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 464, 430, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [466, 458, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// A window of one size (the form's `border` is a fixed one): the program's `one_size()` gives it.
pub const ONE_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("address.Text", "e.g. 192.168.1.10"),
    ("cards.Text", "No network cards found"),
    ("dns.Text", "e.g. 192.168.1.1"),
    ("form.Title", "Phai Network"),
    ("gateway.Text", "e.g. 192.168.1.1"),
    ("l_address.Text", "IP address"),
    ("l_card.Text", "Choose a card in the list"),
    ("l_cards.Text", "Network cards"),
    ("l_dns.Text", "DNS"),
    ("l_gateway.Text", "Gateway"),
    ("l_mask.Text", "Subnet"),
    ("l_way.Text", "Address"),
    ("mask.Text", "e.g. 255.255.255.0"),
    ("save.Text", "Save"),
    ("state.Text", "Reading…"),
    ("title.Text", "This computer's network cards"),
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
pub const OWN_CSS: &str = "#l_cards { font-weight: bold }\n#l_card { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait NetEvents {
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: NetEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "save" => events.save(c),
        _ => {}
    }
}
