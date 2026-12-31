// Made by Phai Studio from cron.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Cron",
    title: "ตั้งเวลาไผ่ · Phai Schedule",
    size: [640, 662],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "งานที่เครื่องทำเองตามเวลา", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_jobs", text: "งาน", bounds: [24, 96, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "jobs", text: "ยังไม่มีงาน", bounds: [24, 126, 592, 220], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "remove_hint", text: "เลือกงานที่เพิ่มเองในรายการเพื่อลบ", bounds: [24, 363, 430, 26], anchor: 9, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove", text: "ลบงานนี้", bounds: [466, 356, 150, 40], anchor: 12, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 412, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_new", text: "เพิ่มงาน", bounds: [24, 426, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "l_when", text: "เมื่อไร", bounds: [24, 470, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "when", text: "", bounds: [110, 464, 290, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "at", text: "02:00", bounds: [412, 464, 110, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_cmd", text: "คำสั่ง", bounds: [24, 516, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "command", text: "เช่น /root/backup-shop.sh", bounds: [110, 510, 506, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_what", text: "ใช้ทำอะไร", bounds: [24, 562, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "what", text: "เช่น สำรองข้อมูลร้านทุกคืน", bounds: [110, 556, 506, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 618, 430, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่มงาน", bounds: [466, 612, 150, 40], anchor: 12, class: "primary", image: "add", font_size: 0, bold: false, on_click: "add" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add job"),
    ("at.Text", "02:00"),
    ("command.Text", "e.g. /root/backup-shop.sh"),
    ("form.Title", "Phai Schedule"),
    ("jobs.Text", "No job yet"),
    ("l_cmd.Text", "Command"),
    ("l_jobs.Text", "Jobs"),
    ("l_new.Text", "Add a job"),
    ("l_what.Text", "For"),
    ("l_when.Text", "When"),
    ("remove.Text", "Remove job"),
    ("remove_hint.Text", "Choose a job added here to remove it"),
    ("state.Text", "Reading…"),
    ("title.Text", "Jobs this machine runs at their times"),
    ("what.Text", "e.g. the shop's nightly backup"),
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
pub const OWN_CSS: &str = "#l_jobs { font-weight: bold }\n#l_new { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CronEvents {
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CronEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "remove" => events.remove(c),
        "add" => events.add(c),
        _ => {}
    }
}
