// Made by Phai Studio from universal.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Universal",
    title: "ป่าไผ่ · Phai Universal",
    size: [780, 600],
    controls: &[
        Control { kind: Kind::Button, id: "find", text: "หาโปรแกรม", bounds: [10, 16, 180, 38], anchor: 3, class: "nav", image: "search", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Button, id: "here", text: "ติดตั้งแล้ว", bounds: [10, 60, 180, 38], anchor: 3, class: "nav", image: "ok", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Button, id: "updates", text: "อัปเดต", bounds: [10, 104, 180, 38], anchor: 3, class: "nav", image: "update", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Label, id: "of", text: "ค่ายที่เลือก", bounds: [14, 452, 176, 20], anchor: 9, class: "dim", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "family", text: "", bounds: [10, 474, 180, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "family" },
        Control { kind: Kind::Label, id: "when", text: "", bounds: [14, 516, 176, 24], anchor: 9, class: "dim wrap", image: "", font_size: 8, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "refresh", text: "โหลดรายชื่อใหม่", bounds: [10, 548, 180, 36], anchor: 9, class: "", image: "restart", font_size: 0, bold: false, on_click: "refresh" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [200, 10, 1, 580], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "words", text: "หาจากชื่อ หรืองานที่จะทำ", bounds: [216, 16, 336, 34], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "kind", text: "", bounds: [562, 16, 202, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "kind" },
        Control { kind: Kind::Label, id: "title", text: "", bounds: [216, 17, 548, 34], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "found", text: "ไม่พบโปรแกรมที่ตรงกับคำนี้", bounds: [216, 62, 548, 336], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "mine", text: "ยังไม่ได้ติดตั้งโปรแกรมของค่ายอื่น", bounds: [216, 62, 548, 336], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "new", text: "ทุกโปรแกรมเป็นรุ่นล่าสุดแล้ว", bounds: [216, 62, 548, 336], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "card", text: "", bounds: [216, 410, 548, 174], anchor: 13, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "name", text: "", bounds: [232, 420, 516, 26], anchor: 13, class: "", image: "", font_size: 12, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "facts", text: "", bounds: [232, 446, 516, 22], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "about", text: "", bounds: [232, 466, 516, 48], anchor: 13, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "network", text: "ให้โปรแกรมนี้ใช้อินเทอร์เน็ต", bounds: [232, 514, 516, 26], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "network" },
        Control { kind: Kind::Button, id: "open", text: "เปิด", bounds: [232, 544, 110, 34], anchor: 9, class: "primary", image: "play", font_size: 0, bold: false, on_click: "open" },
        Control { kind: Kind::Button, id: "remove", text: "ถอนออก", bounds: [352, 544, 120, 34], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Button, id: "install", text: "ติดตั้ง", bounds: [232, 544, 130, 34], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install" },
        Control { kind: Kind::Button, id: "update_all", text: "อัปเดตทั้งหมด", bounds: [232, 544, 160, 34], anchor: 9, class: "primary", image: "update", font_size: 0, bold: false, on_click: "update_all" },
        Control { kind: Kind::Label, id: "doing", text: "", bounds: [232, 516, 516, 22], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "bar", text: "", bounds: [232, 556, 396, 12], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "stop", text: "หยุด", bounds: [642, 544, 106, 34], anchor: 12, class: "", image: "close", font_size: 0, bold: false, on_click: "stop" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("find.Text", "Find programs"),
    ("form.Title", "Phai Universal"),
    ("found.Text", "Nothing matches these words"),
    ("here.Text", "Installed"),
    ("install.Text", "Install"),
    ("mine.Text", "No program of another family yet"),
    ("network.Text", "Let this program use the internet"),
    ("new.Text", "Everything is up to date"),
    ("of.Text", "Family"),
    ("open.Text", "Open"),
    ("refresh.Text", "Get the lists"),
    ("remove.Text", "Remove"),
    ("stop.Text", "Stop"),
    ("update_all.Text", "Update all"),
    ("updates.Text", "Updates"),
    ("words.Text", "A name, or what it is for"),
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
pub const OWN_CSS: &str = "#name { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait UniversalEvents {
    fn page(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn family(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn refresh(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn kind(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn network(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn install(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn update_all(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn stop(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: UniversalEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page" => events.page(c),
        "family" => events.family(c),
        "refresh" => events.refresh(c),
        "kind" => events.kind(c),
        "network" => events.network(c),
        "open" => events.open(c),
        "remove" => events.remove(c),
        "install" => events.install(c),
        "update_all" => events.update_all(c),
        "stop" => events.stop(c),
        _ => {}
    }
}
