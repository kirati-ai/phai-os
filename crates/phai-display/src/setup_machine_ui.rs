// Made by Phai Studio from setup_machine.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupMachine",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [640, 450],
    controls: &[
        Control { kind: Kind::Panel, id: "step_now", text: "", bounds: [20, 16, 92, 24], anchor: 3, class: "group step", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step1", text: "1 ภาษา", bounds: [20, 16, 92, 24], anchor: 3, class: "center", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "step2", text: "2 เครือข่าย", bounds: [116, 16, 104, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step3", text: "3 ผู้ใช้", bounds: [224, 16, 92, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step4", text: "4 ดิสก์", bounds: [320, 16, 80, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [550, 14, 70, 70], anchor: 6, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "เลือกภาษา · Choose your language", bounds: [24, 48, 510, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "กดเลือกแล้วไปต่อได้เลย ที่เหลือตั้งให้แล้ว", bounds: [24, 78, 510, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [24, 78, 510, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lang_th", text: "ไทย", bounds: [24, 116, 290, 60], anchor: 3, class: "choice", image: "", font_size: 16, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lang_en", text: "English", bounds: [326, 116, 290, 60], anchor: 3, class: "choice", image: "", font_size: 16, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "zone_label", text: "เวลา", bounds: [24, 205, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "zone", text: "", bounds: [170, 198, 330, 34], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "zone_name", text: "ประเทศไทย · ตอนนี้ 06:45 น.", bounds: [184, 204, 304, 22], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "zone_change", text: "เปลี่ยน", bounds: [512, 198, 104, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "keys_label", text: "แป้นพิมพ์ไทย", bounds: [24, 249, 140, 20], anchor: 3, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "keys", text: "", bounds: [170, 242, 330, 34], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "keys_name", text: "เกษมณี\nปัตตะโชติ", bounds: [184, 248, 304, 22], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "keys_change", text: "เปลี่ยน", bounds: [512, 242, 104, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "try_first", text: "ลองใช้ก่อน", bounds: [20, 396, 130, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [476, 396, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Install Phai"),
    ("keys_change.Text", "Change"),
    ("keys_label.Text", "Thai keyboard"),
    ("keys_name.Text", "Kedmanee\nPattachote"),
    ("lang_en.Text", "English"),
    ("lang_th.Text", "ไทย"),
    ("line.Text", "Choose, then go on: the rest is set for you"),
    ("next.Text", "Next"),
    ("step1.Text", "1 Language"),
    ("step2.Text", "2 Network"),
    ("step3.Text", "3 Person"),
    ("step4.Text", "4 Disk"),
    ("title.Text", "Choose your language · เลือกภาษา"),
    ("try_first.Text", "Try it first"),
    ("zone_change.Text", "Change"),
    ("zone_label.Text", "Time"),
    ("zone_name.Text", "Thailand · now 06:45"),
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
pub const OWN_CSS: &str = "#step1 { font-weight: bold }\n#title { font-weight: bold }\n";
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
