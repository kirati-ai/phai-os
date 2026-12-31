// Made by Phai Studio from setup_disk.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupDisk",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [640, 450],
    controls: &[
        Control { kind: Kind::Label, id: "step1", text: "1 ภาษา", bounds: [48, 16, 64, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step2", text: "2 เครือข่าย", bounds: [144, 16, 76, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step3", text: "3 ผู้ใช้", bounds: [252, 16, 64, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "step_now", text: "", bounds: [320, 16, 80, 24], anchor: 3, class: "group step", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step4", text: "4 ดิสก์", bounds: [320, 16, 80, 24], anchor: 3, class: "center", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Picture, id: "tick1", text: "", bounds: [28, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick2", text: "", bounds: [124, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick3", text: "", bounds: [232, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [550, 14, 70, 70], anchor: 6, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "เลือกดิสก์ แล้วติดตั้ง{edition}", bounds: [24, 48, 510, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "หน้าสุดท้าย ก่อนกดติดตั้งยังไม่มีอะไรเปลี่ยน", bounds: [24, 78, 510, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [24, 78, 510, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "disks", text: "ไม่พบดิสก์ที่ติดตั้งได้ (ต้องมีอย่างน้อย 2 GB และไม่ได้ใช้อยู่)", bounds: [24, 108, 592, 108], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "sum", text: "", bounds: [24, 226, 592, 108], anchor: 13, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sum_lang_icon", text: "", bounds: [36, 237, 16, 16], anchor: 9, class: "", image: "web-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sum_lang", text: "ภาษาไทย · เวลา {zone}", bounds: [62, 234, 440, 22], anchor: 13, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sum_lang_edit", text: "แก้ไข", bounds: [516, 230, 88, 28], anchor: 12, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sum_net_icon", text: "", bounds: [36, 272, 16, 16], anchor: 9, class: "", image: "network-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sum_net", text: "ยังไม่ได้ต่อเครือข่าย\nต่อด้วยสาย LAN\nWi-Fi {name}", bounds: [62, 269, 440, 22], anchor: 13, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sum_net_edit", text: "แก้ไข", bounds: [516, 265, 88, 28], anchor: 12, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "sum_who_icon", text: "", bounds: [36, 307, 16, 16], anchor: 9, class: "", image: "user-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sum_who", text: "{login} บนเครื่อง {machine}", bounds: [62, 304, 440, 22], anchor: 13, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sum_who_edit", text: "แก้ไข", bounds: [516, 300, 88, 28], anchor: 12, class: "ghost", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "lost_card", text: "", bounds: [24, 344, 592, 38], anchor: 13, class: "card warning flat", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lost", text: "ของทุกอย่างในดิสก์ที่เลือกจะหายหมด กู้คืนไม่ได้", bounds: [40, 352, 560, 22], anchor: 13, class: "warning", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 396, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "start", text: "ล้างดิสก์และติดตั้ง", bounds: [420, 396, 200, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("back.Text", "Back"),
    ("disks.Text", "No disk to install on (it needs 2 GB or more, not in use)"),
    ("form.Title", "Install Phai"),
    ("line.Text", "The last page: nothing is changed until you press install"),
    ("lost.Text", "Everything on the chosen disk will be lost and cannot be brought back"),
    ("start.Text", "Erase and install"),
    ("step1.Text", "1 Language"),
    ("step2.Text", "2 Network"),
    ("step3.Text", "3 Person"),
    ("step4.Text", "4 Disk"),
    ("sum_lang.Text", "English · time of {zone}"),
    ("sum_lang_edit.Text", "Change"),
    ("sum_net.Text", "No network yet\nConnected by cable\nWi-Fi {name}"),
    ("sum_net_edit.Text", "Change"),
    ("sum_who.Text", "{login} on {machine}"),
    ("sum_who_edit.Text", "Change"),
    ("title.Text", "Choose a disk, then install {edition}"),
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
pub const OWN_CSS: &str = "#step4 { font-weight: bold }\n#title { font-weight: bold }\n";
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
