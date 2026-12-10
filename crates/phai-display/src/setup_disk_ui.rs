// Made by Phai Studio from setup_disk.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupDisk",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [560, 360],
    controls: &[
        Control { kind: Kind::Picture, id: "face", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "success", image: "install", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ติดตั้ง{edition}ลงเครื่องนี้", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "ใช้ของในแผ่นนี้ทั้งหมด ไม่ต้องต่ออินเทอร์เน็ต ใช้เวลาไม่กี่นาที", bounds: [56, 48, 480, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "รหัสผ่านสองช่องไม่ตรงกัน", bounds: [56, 48, 480, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "choose", text: "เลือกดิสก์", bounds: [24, 88, 300, 20], anchor: 3, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "none", text: "ไม่พบดิสก์ที่ติดตั้งได้ (ต้องมีอย่างน้อย 2 GB และไม่ได้ใช้อยู่)", bounds: [24, 124, 512, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "disk0", text: "", bounds: [20, 116, 520, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "disk0_icon", text: "", bounds: [34, 125, 16, 16], anchor: 3, class: "", image: "disk-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk0_name", text: "/dev/sda · 21.5 GB · VBOX HARDDISK", bounds: [60, 123, 466, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "disk1", text: "", bounds: [20, 154, 520, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "disk1_icon", text: "", bounds: [34, 163, 16, 16], anchor: 3, class: "", image: "disk-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk1_name", text: "/dev/sda · 21.5 GB · VBOX HARDDISK", bounds: [60, 161, 466, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "disk2", text: "", bounds: [20, 192, 520, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "disk2_icon", text: "", bounds: [34, 201, 16, 16], anchor: 3, class: "", image: "disk-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk2_name", text: "/dev/sda · 21.5 GB · VBOX HARDDISK", bounds: [60, 199, 466, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "disk3", text: "", bounds: [20, 230, 520, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "disk3_icon", text: "", bounds: [34, 239, 16, 16], anchor: 3, class: "", image: "disk-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk3_name", text: "/dev/sda · 21.5 GB · VBOX HARDDISK", bounds: [60, 237, 466, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "agree", text: "ลบทุกอย่างบนดิสก์ที่เลือก ข้อมูลเดิมจะหายหมด", bounds: [24, 262, 512, 30], anchor: 3, class: "warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "try_first", text: "ลองใช้ก่อน", bounds: [20, 306, 130, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [396, 306, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("agree.Text", "Erase everything on the chosen disk: what is on it will be lost"),
    ("choose.Text", "Choose a disk"),
    ("disk0_name.Text", "/dev/sda · 21.5 GB · VBOX HARDDISK"),
    ("disk1_name.Text", "/dev/sda · 21.5 GB · VBOX HARDDISK"),
    ("disk2_name.Text", "/dev/sda · 21.5 GB · VBOX HARDDISK"),
    ("disk3_name.Text", "/dev/sda · 21.5 GB · VBOX HARDDISK"),
    ("form.Title", "Install Phai"),
    ("line.Text", "Everything comes from this disc: no internet needed, a few minutes"),
    ("next.Text", "Next"),
    ("none.Text", "No disk to install on (it needs 2 GB or more, not in use)"),
    ("note.Text", "The two passwords are not the same"),
    ("title.Text", "Install {edition} on this computer"),
    ("try_first.Text", "Try it first"),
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
pub const THEME_CSS: &str = include_str!("desktop.css");
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "#title { font-weight: bold }\n#choose { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupDiskEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupDiskEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
