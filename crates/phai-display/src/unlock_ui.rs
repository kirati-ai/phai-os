// Made by Phai Studio from unlock.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Unlock",
    title: "ปลดล็อกดิสก์",
    size: [1280, 800],
    controls: &[
        Control { kind: Kind::Picture, id: "mark", text: "", bounds: [600, 170, 80, 80], anchor: 16, class: "app", image: "mark", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [430, 290, 420, 250], anchor: 16, class: "card glass", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "lock", text: "", bounds: [628, 314, 24, 24], anchor: 16, class: "success", image: "lock", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ดิสก์นี้เข้ารหัสไว้", bounds: [440, 344, 400, 30], anchor: 16, class: "center", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "asks", text: "ใส่รหัสผ่านของดิสก์ หรือกุญแจกู้คืน", bounds: [440, 376, 400, 24], anchor: 16, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "changed", text: "เครื่องนี้บูตต่างจากเดิม จึงต้องใส่รหัสผ่าน", bounds: [440, 376, 400, 24], anchor: 16, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "", bounds: [470, 414, 340, 36], anchor: 16, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "hint", text: "กด Enter เพื่อปลดล็อก · ~ สลับไทย/อังกฤษ", bounds: [440, 462, 400, 24], anchor: 16, class: "center muted", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "busy", text: "กำลังตรวจรหัส...", bounds: [440, 462, 400, 24], anchor: 16, class: "center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "prepare", text: "กำลังเตรียมดิสก์เพื่อเข้ารหัส อย่าปิดเครื่อง", bounds: [440, 462, 400, 24], anchor: 16, class: "center", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "wrong", text: "รหัสไม่ถูกต้อง ลองอีกครั้ง", bounds: [440, 462, 400, 24], anchor: 16, class: "center danger", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk", text: "ดิสก์ของระบบ · 20 GB", bounds: [440, 500, 400, 22], anchor: 16, class: "center muted", image: "", font_size: 9, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("asks.Text", "Type the disk's password or its recovery key"),
    ("busy.Text", "Checking..."),
    ("changed.Text", "This machine started differently: type the password"),
    ("disk.Text", "The system's disk · 20 GB"),
    ("form.Title", "Unlock the disk"),
    ("hint.Text", "Press Enter to unlock · ~ switches Thai/English"),
    ("prepare.Text", "Getting the disk ready to encrypt; keep the power on"),
    ("title.Text", "This disk is encrypted"),
    ("wrong.Text", "Wrong password, try again"),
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
pub trait UnlockEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: UnlockEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
