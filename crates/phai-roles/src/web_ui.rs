// Made by Phai Studio from web.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Web",
    title: "เว็บเซิร์ฟเวอร์ไผ่ · Phai Web",
    size: [720, 686],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "เว็บไซต์ของออฟฟิศ", bounds: [24, 16, 500, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [556, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 672, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_sites", text: "เว็บในเครื่องนี้", bounds: [24, 96, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "sites", text: "ยังไม่มีเว็บ เพิ่มได้ข้างล่าง", bounds: [24, 126, 672, 170], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open", text: "เปิดดู", bounds: [24, 304, 130, 36], anchor: 9, class: "", image: "view", font_size: 0, bold: false, on_click: "open" },
        Control { kind: Kind::Button, id: "pause", text: "หยุด", bounds: [162, 304, 130, 36], anchor: 9, class: "", image: "power", font_size: 0, bold: false, on_click: "pause" },
        Control { kind: Kind::Button, id: "remove", text: "ลบเว็บนี้", bounds: [300, 304, 150, 36], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Label, id: "today", text: "", bounds: [24, 350, 672, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "top", text: "", bounds: [24, 376, 672, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "last", text: "", bounds: [24, 402, 672, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 438, 672, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_kind", text: "แบบ", bounds: [24, 458, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "kind", text: "", bounds: [140, 452, 260, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_name", text: "ชื่อ", bounds: [416, 458, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "name", text: "เช่น intranet", bounds: [500, 452, 196, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_serve", text: "เนื้อหา", bounds: [24, 506, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "serve", text: "", bounds: [140, 500, 260, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_folder", text: "โฟลเดอร์", bounds: [24, 552, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "folder", text: "ว่างไว้: /srv/web/ชื่อของเว็บ", bounds: [140, 546, 556, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "https_only", text: "HTTPS เท่านั้น: เปิดด้วย http ก็พาไป https", bounds: [140, 594, 300, 28], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "php", text: "PHP: เรียกไฟล์ .php ด้วย PHP", bounds: [450, 594, 246, 28], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 640, 350, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "new", text: "เว็บใหม่", bounds: [388, 634, 150, 40], anchor: 9, class: "", image: "add", font_size: 0, bold: false, on_click: "new_site" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [546, 634, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("folder.Text", "Empty: /srv/web/the site's name"),
    ("form.Title", "Phai Web"),
    ("https_only.Text", "HTTPS only: one opened over http goes to https"),
    ("l_folder.Text", "Folder"),
    ("l_kind.Text", "Kind"),
    ("l_name.Text", "Name"),
    ("l_serve.Text", "Content"),
    ("l_sites.Text", "Sites on this server"),
    ("name.Text", "e.g. intranet"),
    ("new.Text", "New site"),
    ("open.Text", "Open"),
    ("pause.Text", "Stop"),
    ("php.Text", "PHP: .php files run by PHP"),
    ("remove.Text", "Remove site"),
    ("save.Text", "Save"),
    ("sites.Text", "No sites yet: add one below"),
    ("state.Text", "Reading…"),
    ("title.Text", "The office's web sites"),
    ("toggle.Text", "Turn on"),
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
pub const OWN_CSS: &str = "#l_sites { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait WebEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pause(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn new_site(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: WebEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "open" => events.open(c),
        "pause" => events.pause(c),
        "remove" => events.remove(c),
        "new_site" => events.new_site(c),
        "save" => events.save(c),
        _ => {}
    }
}
