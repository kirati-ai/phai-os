// Made by Phai Studio from status.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Status",
    title: "สถานะ",
    size: [420, 836],
    controls: &[
        Control { kind: Kind::Label, id: "fine", text: "ปกติ", bounds: [16, 12, 388, 64], anchor: 3, class: "heading", image: "ok", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "warn", text: "เตือน", bounds: [16, 12, 388, 64], anchor: 3, class: "heading start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "why", text: "", bounds: [16, 80, 388, 24], anchor: 3, class: "danger start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "facts", text: "อ่านสถานะเครื่องไม่ได้", bounds: [16, 110, 388, 230], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "qr", text: "QR ของที่อยู่หน้านี้", bounds: [130, 352, 160, 160], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "scan", text: "สแกนเพื่อเปิดหน้านี้บนมือถือ", bounds: [16, 516, 388, 20], anchor: 3, class: "center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "address", text: "", bounds: [16, 538, 388, 18], anchor: 3, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "cert", text: "ดาวน์โหลดใบรับรองของเครื่องนี้", bounds: [16, 566, 388, 28], anchor: 3, class: "link", image: "key", font_size: 0, bold: false, on_click: "cert" },
        Control { kind: Kind::Label, id: "cert_print", text: "", bounds: [16, 598, 388, 84], anchor: 3, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "cert_how", text: "", bounds: [16, 686, 388, 112], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "หน้านี้ปรับเองทุก 30 วินาที", bounds: [16, 802, 260, 20], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "thanks", text: "ขอบคุณ", bounds: [290, 802, 114, 28], anchor: 3, class: "flat", image: "", font_size: 0, bold: false, on_click: "" },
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
pub trait StatusEvents {
    fn cert(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: StatusEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "cert" => events.cert(c),
        _ => {}
    }
}
