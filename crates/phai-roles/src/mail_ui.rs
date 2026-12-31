// Made by Phai Studio from mail.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Mail",
    title: "จดหมายไผ่ · Phai Mail",
    size: [940, 490],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "อีเมลของออฟฟิศ", bounds: [24, 16, 740, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [776, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 892, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "how", text: "ตั้งโปรแกรมเมล: รับ IMAP พอร์ต 993 · ส่งพอร์ต 587", bounds: [24, 92, 892, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "how2", text: "ชื่อผู้ใช้และรหัสผ่านเดียวกับที่เข้าเครื่อง", bounds: [24, 120, 892, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_queue", text: "เมลที่รอส่งออกนอกออฟฟิศ", bounds: [24, 160, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "queue", text: "ไม่มีเมลค้าง", bounds: [24, 190, 420, 84], anchor: 11, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [456, 164, 1, 258], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_domain", text: "โดเมนของเมล", bounds: [468, 166, 150, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "domain", text: "ว่างไว้: โดเมนของออฟฟิศ", bounds: [624, 160, 292, 38], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_host", text: "ชื่อเซิร์ฟเวอร์เมล", bounds: [468, 212, 150, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "hostname", text: "ว่างไว้: ชื่อเครื่อง.โดเมน", bounds: [624, 206, 292, 38], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_size", text: "ขนาดต่อฉบับ (MiB)", bounds: [468, 258, 150, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "max_size", text: "25", bounds: [624, 252, 100, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "send_out", text: "ส่งเมลออกนอกออฟฟิศ (ทางอินเทอร์เน็ต)", bounds: [624, 346, 292, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_via", text: "ส่งผ่านเซิร์ฟเวอร์", bounds: [468, 304, 150, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "send_via", text: "ว่างไว้: ส่งตรงตามระเบียน MX", bounds: [624, 298, 292, 38], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_dkim", text: "ลายเซ็น DKIM: ใส่ระเบียน TXT นี้ใน DNS ของโดเมน", bounds: [24, 284, 420, 26], anchor: 9, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Text, id: "dkim", text: "", bounds: [24, 312, 420, 110], anchor: 9, class: "readonly", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 442, 720, 26], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [766, 436, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("domain.Text", "Empty: the office's domain"),
    ("form.Title", "Phai Mail"),
    ("hostname.Text", "Empty: machine.domain"),
    ("how.Text", "Mail programs: IMAP on port 993 · sending on port 587"),
    ("how2.Text", "The same user name and password as for the computers"),
    ("l_dkim.Text", "DKIM signature: put this TXT record in the domain's DNS"),
    ("l_domain.Text", "Mail domains"),
    ("l_host.Text", "Mail server name"),
    ("l_queue.Text", "Mail waiting to go out of the office"),
    ("l_size.Text", "Size per message (MiB)"),
    ("l_via.Text", "Send through server"),
    ("max_size.Text", "25"),
    ("queue.Text", "Nothing waiting"),
    ("save.Text", "Save"),
    ("send_out.Text", "Send mail out of the office (over the internet)"),
    ("send_via.Text", "Empty: straight to each domain's MX"),
    ("state.Text", "Reading…"),
    ("title.Text", "The office's mail"),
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
pub const OWN_CSS: &str = "#l_queue { font-weight: bold }\n#l_dkim { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait MailEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: MailEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "save" => events.save(c),
        _ => {}
    }
}
