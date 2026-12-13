// Made by Phai Studio from shares.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Shares",
    title: "แชร์ไฟล์",
    size: [440, 560],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "แชร์ไฟล์", bounds: [16, 12, 408, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "", bounds: [16, 52, 408, 24], anchor: 3, class: "success start-hidden", image: "yes", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 408, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "เครื่องนี้ยังไม่มีบริการแชร์ไฟล์", bounds: [16, 82, 408, 40], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_windows", text: "Windows", bounds: [16, 128, 408, 24], anchor: 3, class: "section start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "windows", text: "", bounds: [16, 154, 408, 24], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_mac", text: "Mac และ Linux", bounds: [16, 184, 408, 24], anchor: 3, class: "section start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "mac", text: "", bounds: [16, 210, 408, 24], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "turn_on", text: "เปิดแชร์ไฟล์", bounds: [16, 244, 180, 40], anchor: 3, class: "primary start-hidden", image: "folder", font_size: 0, bold: false, on_click: "turn_on" },
        Control { kind: Kind::Button, id: "turn_off", text: "ปิดแชร์ไฟล์", bounds: [208, 244, 196, 40], anchor: 3, class: "start-hidden", image: "close", font_size: 0, bold: false, on_click: "turn_off" },
        Control { kind: Kind::Button, id: "sure", text: "ปิดแชร์ไฟล์เลย", bounds: [16, 292, 180, 40], anchor: 3, class: "danger start-hidden", image: "close", font_size: 0, bold: false, on_click: "sure" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [208, 292, 196, 40], anchor: 3, class: "flat start-hidden", image: "", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::Label, id: "l_shares", text: "โฟลเดอร์ที่แชร์", bounds: [16, 344, 408, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "shares", text: "ยังไม่มีโฟลเดอร์ที่แชร์", bounds: [16, 372, 408, 140], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "ตั้งแชร์และสิทธิ์ได้ที่หน้า ผู้ใช้และกลุ่ม", bounds: [16, 520, 408, 24], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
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
pub trait SharesEvents {
    fn turn_on(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn turn_off(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sure(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SharesEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "turn_on" => events.turn_on(c),
        "turn_off" => events.turn_off(c),
        "sure" => events.sure(c),
        "cancel" => events.cancel(c),
        _ => {}
    }
}
