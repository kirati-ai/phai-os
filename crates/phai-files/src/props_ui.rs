// Made by Phai Studio from props.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Props",
    title: "คุณสมบัติ",
    size: [440, 470],
    controls: &[
        Control { kind: Kind::Picture, id: "icon", text: "", bounds: [22, 20, 48, 48], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "ชื่อ", bounds: [86, 26, 332, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line1", text: "", bounds: [22, 84, 396, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_type", text: "ชนิด", bounds: [22, 100, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_type", text: "", bounds: [146, 100, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_where", text: "ที่อยู่", bounds: [22, 132, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_where", text: "", bounds: [146, 132, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_size", text: "ขนาด", bounds: [22, 164, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_size", text: "", bounds: [146, 164, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_disk", text: "ขนาดบนดิสก์", bounds: [22, 196, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_disk", text: "", bounds: [146, 196, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_holds", text: "มี", bounds: [22, 228, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_holds", text: "", bounds: [146, 228, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line2", text: "", bounds: [22, 264, 396, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_made", text: "สร้างเมื่อ", bounds: [22, 280, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_made", text: "", bounds: [146, 280, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_changed", text: "แก้ไขเมื่อ", bounds: [22, 312, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_changed", text: "", bounds: [146, 312, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_opened", text: "เปิดล่าสุด", bounds: [22, 344, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_opened", text: "", bounds: [146, 344, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line3", text: "", bounds: [22, 380, 396, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "readonly", text: "อ่านอย่างเดียว", bounds: [22, 392, 180, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "hidden", text: "ซ่อน", bounds: [210, 392, 140, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ok", text: "ตกลง", bounds: [106, 428, 100, 32], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "ok" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [212, 428, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::Button, id: "apply", text: "นำไปใช้", bounds: [318, 428, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "apply" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("apply.Text", "Apply"),
    ("cancel.Text", "Cancel"),
    ("form.Title", "Properties"),
    ("hidden.Text", "Hidden"),
    ("k_changed.Text", "Modified"),
    ("k_disk.Text", "Size on disk"),
    ("k_holds.Text", "Contains"),
    ("k_made.Text", "Created"),
    ("k_opened.Text", "Opened"),
    ("k_size.Text", "Size"),
    ("k_type.Text", "Type"),
    ("k_where.Text", "Location"),
    ("name.Text", "Name"),
    ("ok.Text", "OK"),
    ("readonly.Text", "Read-only"),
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait PropsEvents {
    fn ok(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn apply(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: PropsEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "ok" => events.ok(c),
        "cancel" => events.cancel(c),
        "apply" => events.apply(c),
        _ => {}
    }
}
