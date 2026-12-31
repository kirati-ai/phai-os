// Made by Phai Studio from spare.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Spare",
    title: "รหัสกู้คืน",
    size: [420, 560],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "รหัสกู้คืน 10 ชุด", bounds: [16, 12, 388, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "why", text: "จดลงกระดาษเดี๋ยวนี้ หน้านี้แสดงครั้งเดียว มือถือหายต้องใช้รหัสนี้ ไม่มีทั้งสองอย่างจะเข้าหลังบ้านไม่ได้", bounds: [16, 82, 388, 48], anchor: 3, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c1", text: "", bounds: [16, 140, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c2", text: "", bounds: [16, 170, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c3", text: "", bounds: [16, 200, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c4", text: "", bounds: [16, 230, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c5", text: "", bounds: [16, 260, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c6", text: "", bounds: [216, 140, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c7", text: "", bounds: [216, 170, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c8", text: "", bounds: [216, 200, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c9", text: "", bounds: [216, 230, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c10", text: "", bounds: [216, 260, 188, 26], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "once", text: "ใช้ได้ชุดละครั้ง เก็บไว้คนละที่กับเครื่อง", bounds: [16, 298, 388, 24], anchor: 3, class: "muted wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ask", text: "พิมพ์ชุดที่ {n} จากกระดาษที่จดไว้", bounds: [16, 332, 388, 24], anchor: 3, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "typed", text: "เช่น K7QM-4XNP", bounds: [16, 360, 388, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "confirm", text: "จดครบแล้ว", bounds: [16, 404, 180, 40], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "confirm" },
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
pub trait SpareEvents {
    fn confirm(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SpareEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "confirm" => events.confirm(c),
        _ => {}
    }
}
