// Made by Phai Studio from cert.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Cert",
    title: "ใบรับรองไผ่ · Phai Certificates",
    size: [640, 828],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ใบรับรองของออฟฟิศ", bounds: [24, 16, 592, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 592, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "print", text: "", bounds: [24, 86, 592, 46], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "warn", text: "", bounds: [24, 136, 404, 48], anchor: 3, class: "danger wrap start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "moving", text: "เปลี่ยน CA ได้ 3 ขั้น โดยออฟฟิศทำงานต่อได้ตลอด", bounds: [24, 136, 404, 48], anchor: 3, class: "dim wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ca_step", text: "เตรียม CA ใหม่", bounds: [440, 142, 176, 34], anchor: 6, class: "", image: "update", font_size: 0, bold: false, on_click: "ca_step" },
        Control { kind: Kind::Label, id: "l_list", text: "ใบที่ออกแล้ว", bounds: [24, 192, 300, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "revoke", text: "เพิกถอน", bounds: [456, 188, 160, 34], anchor: 6, class: "", image: "delete", font_size: 0, bold: false, on_click: "revoke" },
        Control { kind: Kind::Edit, id: "search", text: "ค้นหาชื่อเครื่อง หรือบริการ", bounds: [24, 230, 360, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "near", text: "เฉพาะที่ใกล้หมด", bounds: [400, 236, 216, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "certs", text: "ยังไม่มีใบที่ออก", bounds: [24, 276, 592, 230], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "line1", text: "", bounds: [24, 520, 592, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_hand", text: "ออกใบให้อุปกรณ์อื่น (เราเตอร์ NAS กล้อง)", bounds: [24, 532, 420, 26], anchor: 9, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "issue", text: "ออกใบ", bounds: [456, 528, 160, 34], anchor: 12, class: "primary", image: "add", font_size: 0, bold: false, on_click: "issue" },
        Control { kind: Kind::Text, id: "csr", text: "วางคำขอใบรับรอง (CSR) ที่ขึ้นต้นด้วย -----BEGIN CERTIFICATE REQUEST-----", bounds: [24, 568, 592, 96], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Text, id: "out", text: "", bounds: [24, 672, 592, 96], anchor: 13, class: "readonly", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 776, 592, 40], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("ca_step.Text", "Prepare a new CA"),
    ("certs.Text", "No certificate made yet"),
    ("csr.Text", "Paste the request (CSR) beginning -----BEGIN CERTIFICATE REQUEST-----"),
    ("form.Title", "Phai Certificates"),
    ("issue.Text", "Make"),
    ("l_hand.Text", "For another device (router, NAS, camera)"),
    ("l_list.Text", "Certificates made"),
    ("moving.Text", "The authority can be changed in 3 steps while the office keeps working"),
    ("near.Text", "Near their end only"),
    ("revoke.Text", "Revoke"),
    ("search.Text", "Search a machine or a service"),
    ("state.Text", "Reading…"),
    ("title.Text", "The office's certificates"),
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
pub const OWN_CSS: &str = "#l_list { font-weight: bold }\n#l_hand { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CertEvents {
    fn ca_step(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn revoke(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn issue(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CertEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "ca_step" => events.ca_step(c),
        "revoke" => events.revoke(c),
        "issue" => events.issue(c),
        _ => {}
    }
}
