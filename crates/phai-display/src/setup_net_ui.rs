// Made by Phai Studio from setup_net.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupNet",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [640, 450],
    controls: &[
        Control { kind: Kind::Label, id: "step1", text: "1 ภาษา", bounds: [48, 16, 64, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "step_now", text: "", bounds: [116, 16, 104, 24], anchor: 3, class: "group step", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step2", text: "2 เครือข่าย", bounds: [116, 16, 104, 24], anchor: 3, class: "center", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "step3", text: "3 ผู้ใช้", bounds: [224, 16, 92, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step4", text: "4 ดิสก์", bounds: [320, 16, 80, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick1", text: "", bounds: [28, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [550, 14, 70, 70], anchor: 6, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ต่อเครือข่าย", bounds: [24, 48, 510, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "ข้ามได้ ติดตั้งโดยไม่มีอินเทอร์เน็ตก็ได้", bounds: [24, 78, 510, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [24, 78, 510, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "nets", text: "กำลังค้นหาเครือข่าย…", bounds: [24, 112, 592, 178], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pass_label", text: "รหัสผ่าน Wi-Fi", bounds: [24, 311, 140, 20], anchor: 9, class: "dim secondary", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pass", text: "รหัสของเครือข่ายที่เลือก", bounds: [170, 304, 446, 34], anchor: 13, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 350, 592, 24], anchor: 13, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 396, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "scan", text: "หาใหม่", bounds: [152, 396, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "skip", text: "ข้าม", bounds: [324, 396, 120, 34], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "join", text: "ต่อแล้วไปต่อ", bounds: [456, 396, 164, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "power", text: "เปิด Wi-Fi", bounds: [456, 396, 164, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [456, 396, 164, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("back.Text", "Back"),
    ("form.Title", "Install Phai"),
    ("join.Text", "Connect"),
    ("line.Text", "You can skip this: installing needs no internet"),
    ("nets.Text", "Looking for networks…"),
    ("next.Text", "Next"),
    ("pass.Text", "The chosen network's password"),
    ("pass_label.Text", "Wi-Fi password"),
    ("power.Text", "Turn on Wi-Fi"),
    ("scan.Text", "Look again"),
    ("skip.Text", "Skip"),
    ("step1.Text", "1 Language"),
    ("step2.Text", "2 Network"),
    ("step3.Text", "3 Person"),
    ("step4.Text", "4 Disk"),
    ("title.Text", "Connect to a network"),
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
pub const OWN_CSS: &str = "#step2 { font-weight: bold }\n#title { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupNetEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupNetEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
