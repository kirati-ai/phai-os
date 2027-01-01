// Made by Phai Studio from center.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Center",
    title: "ศูนย์โปรแกรมไผ่ · Phai Software",
    size: [980, 640],
    controls: &[
        Control { kind: Kind::Button, id: "installed", text: "โปรแกรมในเครื่อง", bounds: [10, 16, 210, 38], anchor: 3, class: "nav", image: "ok", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Button, id: "updates", text: "อัปเดต", bounds: [10, 60, 210, 38], anchor: 3, class: "nav", image: "update", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Button, id: "windows", text: "โปรแกรม Windows", bounds: [10, 104, 210, 38], anchor: 3, class: "nav", image: "window", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [230, 10, 1, 620], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "", bounds: [248, 17, 716, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "page", text: "", bounds: [248, 66, 716, 510], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "now", text: "", bounds: [248, 62, 716, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "", bounds: [248, 88, 716, 30], anchor: 7, class: "", image: "", font_size: 13, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "detail", text: "", bounds: [248, 120, 716, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "news", text: "", bounds: [248, 152, 716, 370], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "doing", text: "", bounds: [248, 528, 716, 22], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "bar", text: "", bounds: [248, 556, 716, 14], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "stop", text: "หยุด", bounds: [248, 588, 110, 38], anchor: 9, class: "", image: "close", font_size: 0, bold: false, on_click: "stop" },
        Control { kind: Kind::Button, id: "find", text: "หาอัปเดต", bounds: [248, 588, 150, 38], anchor: 9, class: "", image: "search", font_size: 0, bold: false, on_click: "find" },
        Control { kind: Kind::Button, id: "install", text: "ติดตั้งอัปเดต", bounds: [408, 588, 180, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install" },
        Control { kind: Kind::Button, id: "restart", text: "เริ่มเครื่องใหม่", bounds: [408, 588, 180, 38], anchor: 9, class: "primary", image: "restart", font_size: 0, bold: false, on_click: "restart" },
        Control { kind: Kind::Button, id: "remove", text: "ถอนออก", bounds: [248, 588, 150, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Button, id: "open", text: "เปิด", bounds: [248, 588, 120, 38], anchor: 9, class: "primary", image: "play", font_size: 0, bold: false, on_click: "open" },
        Control { kind: Kind::Label, id: "open_note", text: "", bounds: [382, 596, 582, 22], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "winlist", text: "ยังไม่มีโปรแกรมของ Windows", bounds: [248, 66, 716, 470], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "ours", text: "ไม่พบโปรแกรมของไผ่", bounds: [248, 66, 716, 510], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("find.Text", "Check for updates"),
    ("form.Title", "Phai Software"),
    ("install.Text", "Install updates"),
    ("installed.Text", "Installed"),
    ("open.Text", "Open"),
    ("ours.Text", "No Phai programs found"),
    ("remove.Text", "Remove"),
    ("restart.Text", "Restart"),
    ("stop.Text", "Stop"),
    ("updates.Text", "Updates"),
    ("windows.Text", "Windows programs"),
    ("winlist.Text", "No Windows programs yet"),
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
pub const OWN_CSS: &str = "#state { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CenterEvents {
    fn page(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn stop(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn find(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn install(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn restart(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CenterEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page" => events.page(c),
        "stop" => events.stop(c),
        "find" => events.find(c),
        "install" => events.install(c),
        "restart" => events.restart(c),
        "remove" => events.remove(c),
        "open" => events.open(c),
        _ => {}
    }
}
