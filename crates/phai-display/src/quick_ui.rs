// Made by Phai Studio from quick.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Quick",
    title: "การตั้งค่าด่วน",
    size: [376, 329],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [0, 0, 376, 329], anchor: 15, class: "card md", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wifi", text: "", bounds: [16, 16, 108, 68], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "wifi_icon", text: "", bounds: [26, 25, 24, 24], anchor: 3, class: "", image: "wifi", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "wifi_name", text: "Wi-Fi", bounds: [26, 51, 88, 16], anchor: 3, class: "", image: "", font_size: 9, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "wifi_line", text: "", bounds: [26, 67, 88, 14], anchor: 3, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wifi_more", text: "", bounds: [95, 22, 26, 28], anchor: 3, class: "flat sm", image: "forward", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "bluetooth", text: "", bounds: [134, 16, 108, 68], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "bluetooth_icon", text: "", bounds: [144, 25, 24, 24], anchor: 3, class: "", image: "bluetooth", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "bluetooth_name", text: "Bluetooth", bounds: [144, 51, 88, 16], anchor: 3, class: "", image: "", font_size: 9, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "bluetooth_line", text: "", bounds: [144, 67, 88, 14], anchor: 3, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "bluetooth_more", text: "", bounds: [213, 22, 26, 28], anchor: 3, class: "flat sm", image: "forward", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "night", text: "", bounds: [252, 16, 108, 68], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "night_icon", text: "", bounds: [262, 25, 24, 24], anchor: 3, class: "", image: "night", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "night_name", text: "แสงกลางคืน", bounds: [262, 51, 88, 16], anchor: 3, class: "", image: "", font_size: 9, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "night_line", text: "", bounds: [262, 67, 88, 14], anchor: 3, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "airplane", text: "", bounds: [16, 94, 108, 68], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "airplane_icon", text: "", bounds: [26, 103, 24, 24], anchor: 3, class: "", image: "airplane", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "airplane_name", text: "โหมดเครื่องบิน", bounds: [26, 129, 88, 16], anchor: 3, class: "", image: "", font_size: 9, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "airplane_line", text: "", bounds: [26, 145, 88, 14], anchor: 3, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "saver", text: "", bounds: [134, 94, 108, 68], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "saver_icon", text: "", bounds: [144, 103, 24, 24], anchor: 3, class: "", image: "saver", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "saver_name", text: "ประหยัดแบต", bounds: [144, 129, 88, 16], anchor: 3, class: "", image: "", font_size: 9, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "saver_line", text: "", bounds: [144, 145, 88, 14], anchor: 3, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lang", text: "", bounds: [252, 94, 108, 68], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "lang_icon", text: "", bounds: [262, 103, 24, 24], anchor: 3, class: "", image: "lang-th", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "lang_en_icon", text: "", bounds: [262, 103, 24, 24], anchor: 3, class: "", image: "lang-en", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lang_name", text: "ภาษา", bounds: [262, 129, 88, 16], anchor: 3, class: "", image: "", font_size: 9, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "lang_line", text: "", bounds: [262, 145, 88, 14], anchor: 3, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lang_more", text: "", bounds: [331, 100, 26, 28], anchor: 3, class: "flat sm", image: "forward", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "bright_icon", text: "", bounds: [20, 184, 24, 24], anchor: 3, class: "", image: "brightness", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "brightness", text: "", bounds: [46, 180, 320, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "brightness_note", text: "จอนี้ปรับความสว่างจากเครื่องไม่ได้", bounds: [56, 188, 300, 16], anchor: 3, class: "muted", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sound_icon", text: "", bounds: [20, 228, 24, 24], anchor: 3, class: "", image: "sound", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "mute_icon", text: "", bounds: [20, 228, 24, 24], anchor: 3, class: "", image: "mute", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "volume", text: "", bounds: [46, 224, 320, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "volume_note", text: "ไม่มีเสียงออก", bounds: [56, 232, 300, 16], anchor: 3, class: "muted", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "foot", text: "", bounds: [1, 271, 374, 57], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "battery_icon", text: "", bounds: [19, 287, 24, 24], anchor: 3, class: "success", image: "battery-charge", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "battery", text: "", bounds: [51, 292, 220, 16], anchor: 3, class: "", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "settings", text: "", bounds: [277, 281, 36, 36], anchor: 3, class: "soft", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "settings_icon", text: "", bounds: [283, 287, 24, 24], anchor: 3, class: "", image: "settings", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "power", text: "", bounds: [323, 281, 36, 36], anchor: 3, class: "soft", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "power_icon", text: "", bounds: [329, 287, 24, 24], anchor: 3, class: "", image: "power", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("airplane_name.Text", "Airplane mode"),
    ("bluetooth_name.Text", "Bluetooth"),
    ("brightness_note.Text", "This screen's brightness can't be set here"),
    ("form.Title", "Quick settings"),
    ("lang_name.Text", "Language"),
    ("night_name.Text", "Night light"),
    ("saver_name.Text", "Battery saver"),
    ("volume_note.Text", "No sound output"),
    ("wifi_name.Text", "Wi-Fi"),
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
pub const OWN_CSS: &str = "#wifi_name { font-weight: bold }\n#bluetooth_name { font-weight: bold }\n#night_name { font-weight: bold }\n#airplane_name { font-weight: bold }\n#saver_name { font-weight: bold }\n#lang_name { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait QuickEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: QuickEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
