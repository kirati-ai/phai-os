// Made by Phai Studio from usb.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Usb",
    title: "ทำ USB ไผ่ · Phai USB",
    size: [560, 440],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ทำ USB ติดตั้งระบบปฏิบัติการไผ่", bounds: [24, 16, 412, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lang", text: "English", bounds: [444, 16, 92, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "other_language" },
        Control { kind: Kind::Label, id: "image_name", text: "สิ่งที่จะติดตั้ง", bounds: [24, 62, 512, 22], anchor: 7, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "image", text: "", bounds: [24, 86, 380, 36], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "image_chosen" },
        Control { kind: Kind::Button, id: "browse", text: "เลือกไฟล์", bounds: [412, 86, 124, 36], anchor: 6, class: "", image: "folder", font_size: 0, bold: false, on_click: "browse" },
        Control { kind: Kind::Label, id: "stick_name", text: "USB ที่จะใช้", bounds: [24, 138, 512, 22], anchor: 7, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "stick", text: "", bounds: [24, 162, 512, 36], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "stick_chosen" },
        Control { kind: Kind::Label, id: "hint", text: "", bounds: [24, 202, 512, 42], anchor: 7, class: "dim wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [24, 252, 512, 28], anchor: 7, class: "", image: "", font_size: 13, bold: true, on_click: "" },
        Control { kind: Kind::Progress, id: "bar", text: "", bounds: [24, 286, 512, 14], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [24, 306, 512, 66], anchor: 15, class: "dim wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "make", text: "ทำ USB", bounds: [24, 384, 150, 38], anchor: 9, class: "primary", image: "usb", font_size: 0, bold: false, on_click: "make" },
        Control { kind: Kind::Button, id: "stop", text: "หยุด", bounds: [24, 384, 110, 38], anchor: 9, class: "", image: "stop", font_size: 0, bold: false, on_click: "stop" },
        Control { kind: Kind::Button, id: "again", text: "ทำอีกอัน", bounds: [24, 384, 150, 38], anchor: 9, class: "", image: "restart", font_size: 0, bold: false, on_click: "again" },
        Control { kind: Kind::Button, id: "about", text: "เกี่ยวกับ", bounds: [292, 384, 124, 38], anchor: 12, class: "", image: "help", font_size: 0, bold: false, on_click: "about" },
        Control { kind: Kind::Button, id: "close", text: "ปิด", bounds: [424, 384, 112, 38], anchor: 12, class: "", image: "close", font_size: 0, bold: false, on_click: "close" },
    ],
};

/// A window of one size (the form's `border` is a fixed one): the program's `one_size()` gives it.
pub const ONE_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("about.Text", "About"),
    ("again.Text", "Make another"),
    ("browse.Text", "Browse"),
    ("close.Text", "Close"),
    ("form.Title", "Phai USB"),
    ("image_name.Text", "What to install"),
    ("lang.Text", "ไทย"),
    ("make.Text", "Make USB"),
    ("stick_name.Text", "USB stick to use"),
    ("stop.Text", "Stop"),
    ("title.Text", "Make a Phai OS install USB"),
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
pub const OWN_CSS: &str = "#status { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait UsbEvents {
    fn other_language(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn image_chosen(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn browse(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn stick_chosen(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn make(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn stop(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn again(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn about(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn close(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: UsbEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "other_language" => events.other_language(c),
        "image_chosen" => events.image_chosen(c),
        "browse" => events.browse(c),
        "stick_chosen" => events.stick_chosen(c),
        "make" => events.make(c),
        "stop" => events.stop(c),
        "again" => events.again(c),
        "about" => events.about(c),
        "close" => events.close(c),
        _ => {}
    }
}
