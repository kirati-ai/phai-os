// Made by Phai Studio from confirm.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Confirm",
    title: "ลบ",
    size: [440, 328],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ลบ?", bounds: [16, 12, 568, 36], anchor: 3, class: "heading", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "what", text: "", bounds: [16, 56, 568, 40], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "goes", text: "", bounds: [16, 104, 568, 120], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "รหัสผ่านของคุณ", bounds: [16, 232, 280, 36], anchor: 3, class: "password start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sure", text: "ลบ", bounds: [16, 276, 200, 36], anchor: 3, class: "danger", image: "delete", font_size: 0, bold: false, on_click: "sure" },
        Control { kind: Kind::Button, id: "cancel", text: "ไม่ลบ", bounds: [224, 276, 200, 36], anchor: 3, class: "flat", image: "", font_size: 0, bold: false, on_click: "cancel" },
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
pub trait ConfirmEvents {
    fn sure(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ConfirmEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "sure" => events.sure(c),
        "cancel" => events.cancel(c),
        _ => {}
    }
}
