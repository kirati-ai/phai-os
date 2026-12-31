// Made by Phai Studio from desk.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Desk",
    title: "ศูนย์รีโมทไผ่ · Phai Desk Centre",
    size: [640, 452],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ช่างเข้าถึงเครื่องในออฟฟิศ", bounds: [24, 16, 440, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [476, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_where", text: "ที่อยู่ที่ตั้งในเครื่องลูกข่ายและเครื่องของช่าง", bounds: [24, 100, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "address", text: "ที่อยู่ของเครื่องนี้ พอร์ต 5601", bounds: [24, 128, 592, 26], anchor: 7, class: "latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "address2", text: "เครื่องที่อยู่นอกออฟฟิศ: ตั้งเราเตอร์ให้ส่งพอร์ต 5601 มาที่เครื่องนี้", bounds: [24, 156, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_secret", text: "รหัสลับของศูนย์", bounds: [24, 198, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "secret", text: "ยังไม่มี: สร้างให้เองเมื่อเปิดใช้", bounds: [24, 226, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "secret2", text: "ใส่ค่าในไฟล์นี้ในตั้งค่าของเครื่องลูกข่ายและเครื่องของช่างทุกเครื่อง", bounds: [24, 254, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_now", text: "เชื่อมต่ออยู่ตอนนี้", bounds: [24, 290, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "now", text: "-", bounds: [24, 318, 592, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 358, 592, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "next", text: "รายชื่อเครื่องและสิทธิ์ของช่าง (แดชบอร์ด) ยังไม่มีบนเครื่องนี้", bounds: [24, 370, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 408, 592, 26], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("address.Text", "This machine's address, port 5601"),
    ("address2.Text", "Computers away from the office: have the router send port 5601 here"),
    ("form.Title", "Phai Desk Centre"),
    ("l_now.Text", "Connected now"),
    ("l_secret.Text", "The centre's secret"),
    ("l_where.Text", "The address agents and technicians set"),
    ("next.Text", "The list of computers and technicians' rights (the dashboard) is not on this machine yet"),
    ("secret.Text", "None yet: made when it is turned on"),
    ("secret2.Text", "Put what this file holds in the settings of every agent and technician's computer"),
    ("state.Text", "Reading…"),
    ("title.Text", "Technicians reach the office's computers"),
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
pub const OWN_CSS: &str = "#l_where { font-weight: bold }\n#l_secret { font-weight: bold }\n#l_now { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait DeskEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: DeskEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        _ => {}
    }
}
