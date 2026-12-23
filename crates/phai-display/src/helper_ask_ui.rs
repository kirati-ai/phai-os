// Made by Phai Studio from helper_ask.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "HelperAsk",
    title: "มีช่างขอเข้าเครื่องนี้",
    size: [420, 300],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 420, 300], anchor: 15, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sign", text: "", bounds: [24, 22, 26, 26], anchor: 3, class: "tile tile-green", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "มีช่างขอเข้าเครื่องนี้", bounds: [62, 22, 334, 26], anchor: 7, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "from", text: "จากคอมพิวเตอร์ 192.168.0.105", bounds: [24, 62, 372, 22], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "same", text: "เลขนี้ต้องตรงกับเลขที่ช่างเห็น", bounds: [24, 88, 372, 22], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "code", text: "482 913", bounds: [24, 118, 372, 56], anchor: 7, class: "accent center", image: "", font_size: 34, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "hour", text: "เข้าได้ 1 ชั่วโมง แล้วปิดเอง", bounds: [24, 184, 372, 22], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "warn", text: "ช่างจะทำได้ทุกอย่างกับเครื่องนี้", bounds: [24, 208, 372, 20], anchor: 7, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "refuse", text: "ไม่อนุญาต", bounds: [24, 244, 180, 36], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "allow", text: "อนุญาต", bounds: [216, 244, 180, 36], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("allow.Text", "Allow"),
    ("code.Text", "482 913"),
    ("form.Title", "A helper asks to come in"),
    ("from.Text", "From the computer 192.168.0.105"),
    ("hour.Text", "In for 1 hour, then it closes by itself"),
    ("refuse.Text", "Don't allow"),
    ("same.Text", "The helper must see this same number"),
    ("title.Text", "A helper asks to come in"),
    ("warn.Text", "The helper can do anything on this computer"),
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
pub const THEME_CSS: &str = include_str!("desktop.css");
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "#title { font-weight: bold }\n#code { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait HelperAskEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: HelperAskEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
