// Made by Phai Studio from about.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "About",
    title: "เกี่ยวกับเครื่องนี้ · About This Computer",
    size: [760, 589],
    controls: &[
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [20, 16, 720, 120], anchor: 7, class: "group soft", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [44, 32, 88, 88], anchor: 3, class: "", image: "mark", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "name", text: "ระบบปฏิบัติการไผ่", bounds: [156, 34, 564, 34], anchor: 7, class: "", image: "", font_size: 18, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "version", text: "", bounds: [156, 70, 564, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "gift", text: "วิทยาทาน ใช้ฟรี ทำงานได้โดยไม่ต้องต่อเน็ต", bounds: [156, 93, 564, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "rows", text: "", bounds: [20, 148, 720, 377], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k0", text: "ระบบปฏิบัติการ", bounds: [40, 156, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v0", text: "", bounds: [226, 156, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k1", text: "เคอร์เนล", bounds: [40, 193, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v1", text: "", bounds: [226, 193, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l1", text: "", bounds: [21, 188, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k2", text: "ชื่อเครื่อง", bounds: [40, 230, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v2", text: "", bounds: [226, 230, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l2", text: "", bounds: [21, 225, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k3", text: "รุ่นเครื่อง", bounds: [40, 267, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v3", text: "", bounds: [226, 267, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l3", text: "", bounds: [21, 262, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k4", text: "หน่วยประมวลผล", bounds: [40, 304, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v4", text: "", bounds: [226, 304, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l4", text: "", bounds: [21, 299, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k5", text: "หน่วยความจำ", bounds: [40, 341, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v5", text: "", bounds: [226, 341, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l5", text: "", bounds: [21, 336, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k6", text: "การ์ดจอ", bounds: [40, 378, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v6", text: "", bounds: [226, 378, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l6", text: "", bounds: [21, 373, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k7", text: "จอ", bounds: [40, 415, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v7", text: "", bounds: [226, 415, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l7", text: "", bounds: [21, 410, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k8", text: "ดิสก์", bounds: [40, 452, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v8", text: "", bounds: [226, 452, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l8", text: "", bounds: [21, 447, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "k9", text: "เปิดเครื่องมาแล้ว", bounds: [40, 489, 180, 26], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "v9", text: "", bounds: [226, 489, 494, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l9", text: "", bounds: [21, 484, 718, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "picture", text: "บันทึกเป็นภาพ", bounds: [462, 539, 132, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "copy", text: "คัดลอกข้อมูล", bounds: [608, 539, 132, 34], anchor: 6, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("copy.Text", "Copy details"),
    ("form.Title", "About This Computer"),
    ("gift.Text", "A gift: free to use, works without the internet"),
    ("k0.Text", "Operating system"),
    ("k1.Text", "Kernel"),
    ("k2.Text", "Device name"),
    ("k3.Text", "Model"),
    ("k4.Text", "Processor"),
    ("k5.Text", "Memory"),
    ("k6.Text", "Graphics"),
    ("k7.Text", "Screen"),
    ("k8.Text", "Disk"),
    ("k9.Text", "Up for"),
    ("name.Text", "Phai OS"),
    ("picture.Text", "Save picture"),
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
pub const OWN_CSS: &str = "#name { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait AboutEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: AboutEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
