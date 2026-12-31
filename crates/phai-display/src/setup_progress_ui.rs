// Made by Phai Studio from setup_progress.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupProgress",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [640, 450],
    controls: &[
        Control { kind: Kind::Picture, id: "face", text: "", bounds: [22, 29, 24, 24], anchor: 3, class: "success", image: "install", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "กำลังติดตั้ง…", bounds: [56, 26, 470, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "อย่าปิดเครื่องระหว่างนี้", bounds: [56, 58, 470, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pct", text: "{pct}%", bounds: [480, 129, 132, 44], anchor: 3, class: "right emerald", image: "", font_size: 26, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "step", text: "ติดตั้งระบบจากแผ่น", bounds: [28, 144, 380, 24], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "bar", text: "", bounds: [28, 184, 584, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "steps", text: "ช่วงที่ {part} จาก {parts} · {name}", bounds: [28, 222, 584, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "doing", text: "แพ็กเกจ {n} จาก {total} · {name}", bounds: [28, 246, 584, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "doing_own", text: "โปรแกรมของไผ่ {n} จาก {total} · {name}", bounds: [28, 246, 584, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "doing_after", text: "จัดระบบหลังลงแพ็กเกจ · {name}", bounds: [28, 246, 584, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [550, 14, 70, 70], anchor: 6, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("doing.Text", "Package {n} of {total} · {name}"),
    ("doing_after.Text", "Setting up after the packages · {name}"),
    ("doing_own.Text", "Phai program {n} of {total} · {name}"),
    ("form.Title", "Install Phai"),
    ("line.Text", "Do not turn the computer off meanwhile"),
    ("pct.Text", "{pct}%"),
    ("step.Text", "Installing the system from the disc"),
    ("steps.Text", "Part {part} of {parts} · {name}"),
    ("title.Text", "Installing…"),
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
pub const OWN_CSS: &str = "#title { font-weight: bold }\n#pct { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupProgressEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupProgressEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
