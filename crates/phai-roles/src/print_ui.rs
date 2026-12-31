// Made by Phai Studio from print.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Print",
    title: "งานพิมพ์ไผ่ · Phai Print",
    size: [900, 524],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "เครื่องพิมพ์ของออฟฟิศ", bounds: [24, 16, 690, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [736, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 852, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_printers", text: "เครื่องพิมพ์ที่แชร์", bounds: [24, 96, 150, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "test", text: "หน้าทดสอบ", bounds: [178, 92, 136, 34], anchor: 3, class: "", image: "printer", font_size: 0, bold: false, on_click: "test" },
        Control { kind: Kind::Button, id: "remove", text: "เอาออก", bounds: [322, 92, 118, 34], anchor: 3, class: "", image: "delete", font_size: 0, bold: false, on_click: "remove" },
        Control { kind: Kind::List, id: "printers", text: "ยังไม่มีเครื่องพิมพ์ เพิ่มด้วยที่อยู่ข้างล่าง", bounds: [24, 132, 416, 132], anchor: 11, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "uri", text: "ที่อยู่เครื่องพิมพ์ เช่น 192.168.1.40", bounds: [24, 274, 232, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "ptitle", text: "ชื่อที่คนเห็น", bounds: [264, 274, 176, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add", text: "เพิ่ม", bounds: [314, 321, 126, 38], anchor: 9, class: "", image: "add", font_size: 0, bold: false, on_click: "add" },
        Control { kind: Kind::Check, id: "find", text: "แชร์เครื่องพิมพ์ที่เจอในวงเองด้วย", bounds: [24, 326, 280, 28], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 372, 416, 1], anchor: 9, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_who", text: "ใครพิมพ์ได้", bounds: [24, 384, 260, 26], anchor: 9, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Check, id: "signin", text: "ต้องลงชื่อก่อนพิมพ์", bounds: [24, 420, 200, 28], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "groups", text: "กลุ่มที่พิมพ์ได้ เช่น office", bounds: [232, 414, 208, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider2", text: "", bounds: [452, 96, 1, 356], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_jobs", text: "งานพิมพ์", bounds: [464, 96, 240, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "cancel", text: "ยกเลิกงาน", bounds: [726, 92, 150, 34], anchor: 6, class: "", image: "cancel", font_size: 0, bold: false, on_click: "cancel" },
        Control { kind: Kind::List, id: "jobs", text: "ยังไม่มีงานพิมพ์", bounds: [464, 132, 412, 132], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_pages", text: "เดือนนี้ใครพิมพ์ไปเท่าไร", bounds: [464, 274, 400, 26], anchor: 9, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "pages", text: "เดือนนี้ยังไม่มีใครพิมพ์", bounds: [464, 304, 412, 148], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 476, 680, 26], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [726, 470, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("add.Text", "Add"),
    ("cancel.Text", "Cancel job"),
    ("find.Text", "Share the printers found on the network too"),
    ("form.Title", "Phai Print"),
    ("groups.Text", "Groups that may print, e.g. office"),
    ("jobs.Text", "No print jobs yet"),
    ("l_jobs.Text", "Print jobs"),
    ("l_pages.Text", "Who printed how much this month"),
    ("l_printers.Text", "Printers shared"),
    ("l_who.Text", "Who may print"),
    ("pages.Text", "No one has printed this month"),
    ("printers.Text", "No printers yet: add one by its address below"),
    ("ptitle.Text", "Name people see"),
    ("remove.Text", "Remove"),
    ("save.Text", "Save"),
    ("signin.Text", "Sign in to print"),
    ("state.Text", "Reading…"),
    ("test.Text", "Test page"),
    ("title.Text", "The office's printers"),
    ("toggle.Text", "Turn on"),
    ("uri.Text", "Printer's address, e.g. 192.168.1.40"),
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
pub const OWN_CSS: &str = "#l_printers { font-weight: bold }\n#l_who { font-weight: bold }\n#l_jobs { font-weight: bold }\n#l_pages { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait PrintEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn test(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: PrintEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "test" => events.test(c),
        "remove" => events.remove(c),
        "add" => events.add(c),
        "cancel" => events.cancel(c),
        "save" => events.save(c),
        _ => {}
    }
}
