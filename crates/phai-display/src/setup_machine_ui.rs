// Made by Phai Studio from setup_machine.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupMachine",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [560, 360],
    controls: &[
        Control { kind: Kind::Picture, id: "face", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "success", image: "settings", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "เครื่องนี้", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "เครื่องอื่นในวงแลนเห็นเครื่องนี้เป็น \\\\{name} และ {name}.local", bounds: [56, 48, 480, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "ชื่อเครื่องเป็นภาษาอังกฤษ ตัวเลข และ - เท่านั้น", bounds: [56, 48, 480, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lang_label", text: "ภาษา", bounds: [24, 98, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_label", text: "ชื่อเครื่อง", bounds: [24, 142, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "zone_label", text: "เขตเวลา", bounds: [24, 186, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "keys_label", text: "แป้นพิมพ์ไทย", bounds: [24, 230, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lang", text: "ไทย\nEnglish", bounds: [170, 92, 240, 34], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "machine", text: "ภาษาอังกฤษ ตัวเลข และ - เช่น office-1", bounds: [170, 136, 366, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "zone", text: "", bounds: [170, 180, 366, 34], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "zone_back", text: "", bounds: [170, 180, 34, 34], anchor: 3, class: "flat", image: "back", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "zone_name", text: "ประเทศไทย", bounds: [214, 186, 200, 22], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "zone_tz", text: "Asia/Bangkok", bounds: [372, 187, 120, 20], anchor: 3, class: "right dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "zone_next", text: "", bounds: [502, 180, 34, 34], anchor: 3, class: "flat", image: "forward", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "keys", text: "เกษมณี\nปัตตะโชติ", bounds: [170, 224, 240, 34], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 306, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [396, 306, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("back.Text", "Back"),
    ("form.Title", "Install Phai"),
    ("keys.Text", "Kedmanee\nPattachote"),
    ("keys_label.Text", "Thai keyboard"),
    ("lang.Text", "ไทย\nEnglish"),
    ("lang_label.Text", "Language"),
    ("line.Text", "Other computers on the network see it as \\\\{name} and {name}.local"),
    ("machine.Text", "English letters, digits and -, e.g. office-1"),
    ("machine_label.Text", "Computer name"),
    ("next.Text", "Next"),
    ("note.Text", "Only English letters, digits and - in the computer's name"),
    ("title.Text", "This computer"),
    ("zone_label.Text", "Time zone"),
    ("zone_name.Text", "Thailand"),
    ("zone_tz.Text", "Asia/Bangkok"),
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
pub const OWN_CSS: &str = "#title { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupMachineEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupMachineEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
