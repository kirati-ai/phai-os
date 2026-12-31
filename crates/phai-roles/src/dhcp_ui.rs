// Made by Phai Studio from dhcp.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Dhcp",
    title: "แจกที่อยู่ไผ่ · Phai DHCP",
    size: [640, 600],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "แจกที่อยู่ IP ให้เครื่องในออฟฟิศ", bounds: [24, 16, 440, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [476, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_leases", text: "เครื่องที่ได้ที่อยู่ไป", bounds: [24, 96, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "leases", text: "ยังไม่มีเครื่องมาขอที่อยู่", bounds: [24, 126, 592, 196], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "reserve", text: "จองที่อยู่นี้ให้เครื่องนี้", bounds: [24, 330, 250, 36], anchor: 9, class: "", image: "pin", font_size: 0, bold: false, on_click: "reserve" },
        Control { kind: Kind::Button, id: "unreserve", text: "เลิกจอง", bounds: [284, 330, 140, 36], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "unreserve" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 380, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_iface", text: "แจกทางการ์ดเครือข่าย", bounds: [24, 400, 180, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "iface", text: "", bounds: [210, 394, 200, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_from", text: "แจกตั้งแต่", bounds: [24, 446, 180, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "from", text: "192.168.1.100", bounds: [210, 440, 180, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_to", text: "ถึง", bounds: [400, 446, 36, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "to", text: "192.168.1.199", bounds: [436, 440, 180, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_lease", text: "เครื่องหนึ่งใช้ได้ (ชั่วโมง)", bounds: [24, 492, 180, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "lease", text: "8", bounds: [210, 486, 100, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 548, 420, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [466, 542, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("form.Title", "Phai DHCP"),
    ("l_from.Text", "Addresses from"),
    ("l_iface.Text", "Network card"),
    ("l_lease.Text", "Each keeps it (hours)"),
    ("l_leases.Text", "Machines given an address"),
    ("l_to.Text", "to"),
    ("leases.Text", "No machine has asked yet"),
    ("reserve.Text", "Keep this address for it"),
    ("save.Text", "Save"),
    ("state.Text", "Reading…"),
    ("title.Text", "Addresses for the office's machines"),
    ("toggle.Text", "Turn on"),
    ("unreserve.Text", "Stop keeping"),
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
pub const OWN_CSS: &str = "#l_leases { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait DhcpEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn reserve(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn unreserve(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: DhcpEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "reserve" => events.reserve(c),
        "unreserve" => events.unreserve(c),
        "save" => events.save(c),
        _ => {}
    }
}
