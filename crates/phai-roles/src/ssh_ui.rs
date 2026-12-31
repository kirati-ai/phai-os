// Made by Phai Studio from ssh.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Ssh",
    title: "รีโมทคำสั่งไผ่ · Phai SSH",
    size: [640, 600],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "เข้าเครื่องนี้ด้วย SSH", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_who", text: "ใครเข้าได้", bounds: [24, 96, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "people", text: "ไม่มีบัญชีที่เข้าด้วย SSH ได้", bounds: [24, 126, 592, 220], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 362, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_how", text: "วิธีเข้า", bounds: [24, 378, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Check, id: "password", text: "ใช้รหัสผ่านเข้าได้", bounds: [24, 412, 592, 28], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_root", text: "ผู้ดูแล (root)", bounds: [24, 458, 160, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "root", text: "", bounds: [196, 452, 420, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "keys_hint", text: "กุญแจของแต่ละคนทำได้ในกุญแจ SSH ไผ่ ใช้กุญแจปลอดภัยกว่ารหัสผ่าน", bounds: [24, 504, 592, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 552, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Phai SSH"),
    ("keys_hint.Text", "Each person's keys are made in Phai SSH Keys; keys are safer than passwords"),
    ("l_how.Text", "How"),
    ("l_root.Text", "Administrator (root)"),
    ("l_who.Text", "Who may come in"),
    ("password.Text", "Passwords may be used"),
    ("people.Text", "No account may come in by SSH"),
    ("state.Text", "Reading…"),
    ("title.Text", "Coming into this machine by SSH"),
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
pub const OWN_CSS: &str = "#l_who { font-weight: bold }\n#l_how { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SshEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SshEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
