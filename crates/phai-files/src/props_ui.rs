// Made by Phai Studio from props.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Props",
    title: "คุณสมบัติ",
    size: [440, 520],
    controls: &[
        Control { kind: Kind::Combo, id: "page", text: "", bounds: [120, 14, 200, 32], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Picture, id: "icon", text: "", bounds: [22, 70, 48, 48], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "ชื่อ", bounds: [86, 76, 332, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line1", text: "", bounds: [22, 134, 396, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_type", text: "ชนิด", bounds: [22, 150, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_type", text: "", bounds: [146, 150, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_where", text: "ที่อยู่", bounds: [22, 182, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_where", text: "", bounds: [146, 182, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_size", text: "ขนาด", bounds: [22, 214, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_size", text: "", bounds: [146, 214, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_disk", text: "ขนาดบนดิสก์", bounds: [22, 246, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_disk", text: "", bounds: [146, 246, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_holds", text: "มี", bounds: [22, 278, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_holds", text: "", bounds: [146, 278, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line2", text: "", bounds: [22, 314, 396, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_made", text: "สร้างเมื่อ", bounds: [22, 330, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_made", text: "", bounds: [146, 330, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_changed", text: "แก้ไขเมื่อ", bounds: [22, 362, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_changed", text: "", bounds: [146, 362, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_opened", text: "เปิดล่าสุด", bounds: [22, 394, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_opened", text: "", bounds: [146, 394, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line3", text: "", bounds: [22, 430, 396, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "readonly", text: "อ่านอย่างเดียว", bounds: [22, 442, 180, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "hidden", text: "ซ่อน", bounds: [210, 442, 140, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_owner", text: "เจ้าของ", bounds: [22, 70, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_owner", text: "", bounds: [146, 70, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_bits", text: "สิทธิ์แบบ Linux", bounds: [22, 102, 120, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v_bits", text: "", bounds: [146, 102, 272, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_who", text: "ใครทำอะไรได้", bounds: [22, 136, 396, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "who", text: "", bounds: [22, 162, 396, 190], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k_people", text: "คนในเครื่อง", bounds: [22, 372, 120, 28], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "people", text: "", bounds: [146, 368, 272, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "people" },
        Control { kind: Kind::Label, id: "n_people", text: "", bounds: [22, 410, 396, 48], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ok", text: "ตกลง", bounds: [106, 478, 100, 32], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "ok" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิก", bounds: [212, 478, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::Button, id: "apply", text: "นำไปใช้", bounds: [318, 478, 100, 32], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "apply" },
    ],
};

/// A window of one size (the form's `border` is a fixed one): the program's `one_size()` gives it.
pub const ONE_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("apply.Text", "Apply"),
    ("cancel.Text", "Cancel"),
    ("form.Title", "Properties"),
    ("hidden.Text", "Hidden"),
    ("k_bits.Text", "Linux permissions"),
    ("k_changed.Text", "Modified"),
    ("k_disk.Text", "Size on disk"),
    ("k_holds.Text", "Contains"),
    ("k_made.Text", "Created"),
    ("k_opened.Text", "Opened"),
    ("k_owner.Text", "Owner"),
    ("k_people.Text", "People here"),
    ("k_size.Text", "Size"),
    ("k_type.Text", "Type"),
    ("k_where.Text", "Location"),
    ("k_who.Text", "Who can do what"),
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
    fn page(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn people(&mut self, sender: &Control) {
        let _ = sender;
    }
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
        "page" => events.page(c),
        "people" => events.people(c),
        "ok" => events.ok(c),
        "cancel" => events.cancel(c),
        "apply" => events.apply(c),
        _ => {}
    }
}
