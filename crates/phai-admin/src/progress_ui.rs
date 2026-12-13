// Made by Phai Studio from progress.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Progress",
    title: "กำลังติดตั้ง",
    size: [420, 260],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "กำลังติดตั้ง", bounds: [16, 12, 388, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "เสร็จแล้ว", bounds: [16, 56, 388, 28], anchor: 3, class: "success start-hidden", image: "yes", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "การติดตั้งหยุดกลางทาง ดูรายละเอียดได้ใน /run/phai/install.log", bounds: [16, 56, 388, 28], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step", text: "", bounds: [16, 92, 388, 28], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "bar", text: "", bounds: [16, 126, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "อย่าปิดเครื่อง หน้านี้ปรับเองทุก 2 วินาที", bounds: [16, 156, 388, 36], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sure", text: "เริ่มเครื่องใหม่", bounds: [16, 204, 180, 40], anchor: 3, class: "primary start-hidden", image: "restart", font_size: 0, bold: false, on_click: "sure" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &[];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    let _ = lang;
    None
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait ProgressEvents {
    fn sure(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ProgressEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "sure" => events.sure(c),
        _ => {}
    }
}
