// Made by Phai Studio from setup_end.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupEnd",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [560, 360],
    controls: &[
        Control { kind: Kind::Picture, id: "ok", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "success", image: "ok", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "error", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "danger", image: "error", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "ask", text: "", bounds: [22, 20, 24, 24], anchor: 3, class: "warning", image: "restart", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "cancel_title", text: "ยกเลิกการติดตั้งไหม", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "cancel_line", text: "ยังไม่มีอะไรเขียนลงดิสก์", bounds: [56, 48, 480, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "cancel_restart", text: "เครื่องจะเริ่มใหม่", bounds: [28, 92, 504, 24], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "cancel_later", text: "ถ้าจะเลือกภาษาใหม่หรือติดตั้งภายหลัง เปิดเครื่องจากแผ่นนี้อีกครั้ง", bounds: [28, 122, 504, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "ติดตั้งเสร็จแล้ว", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "already", text: "{edition}ติดตั้งไว้แล้วในเครื่องนี้", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "failed", text: "ติดตั้งไม่สำเร็จ", bounds: [56, 18, 480, 28], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "already_on", text: "อยู่บนดิสก์ {disk}", bounds: [56, 48, 480, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "failed_line", text: "ดิสก์ยังใช้ไม่ได้ ลองอีกครั้งได้เลย ตัวติดตั้งจะกลับไปหน้าเลือกดิสก์", bounds: [56, 48, 480, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "take_out", text: "เอาแผ่นออก แล้วเริ่มเครื่องใหม่", bounds: [28, 92, 504, 24], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "then", text: "เครื่องจะเปิดเข้า{edition}จากดิสก์ได้เลย", bounds: [28, 122, 504, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "press_restart", text: "เอาแผ่นออก แล้วกดเริ่มเครื่องใหม่ เครื่องจะเปิดจากดิสก์", bounds: [28, 102, 504, 24], anchor: 3, class: "", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "over", text: "ถ้าตั้งใจติดตั้งใหม่ทับของเดิม กด ติดตั้งใหม่ทับ (ข้อมูลบนดิสก์จะหายหมด)", bounds: [28, 134, 504, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "error0", text: "phai-install: mkfs.ext4 ended with exit status: 1", bounds: [28, 96, 504, 20], anchor: 3, class: "danger", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "error1", text: "", bounds: [28, 116, 504, 20], anchor: 3, class: "danger", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "error2", text: "", bounds: [28, 136, 504, 20], anchor: 3, class: "danger", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "error3", text: "", bounds: [28, 156, 504, 20], anchor: 3, class: "danger", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "error4", text: "", bounds: [28, 176, 504, 20], anchor: 3, class: "danger", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "reinstall", text: "ติดตั้งใหม่ทับ", bounds: [20, 306, 150, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "restart", text: "เริ่มเครื่องใหม่", bounds: [396, 306, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "stay", text: "ติดตั้งต่อ", bounds: [20, 306, 150, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "again", text: "ลองอีกครั้ง", bounds: [396, 306, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("again.Text", "Try again"),
    ("already.Text", "{edition} is already installed here"),
    ("already_on.Text", "On the disk {disk}"),
    ("cancel_later.Text", "To choose the language again or install later, start it from this disc again"),
    ("cancel_line.Text", "Nothing has been written to the disk"),
    ("cancel_restart.Text", "The computer will restart"),
    ("cancel_title.Text", "Cancel the installation?"),
    ("done.Text", "Installed"),
    ("error0.Text", "phai-install: mkfs.ext4 ended with exit status: 1"),
    ("failed.Text", "The install did not finish"),
    ("failed_line.Text", "The disk cannot be used yet. Try again: the installer goes back to choosing the disk"),
    ("form.Title", "Install Phai"),
    ("over.Text", "To install again over it, press Install again (what is on the disk will be lost)"),
    ("press_restart.Text", "Take the disc out and press Restart: the computer starts from its disk"),
    ("reinstall.Text", "Install again"),
    ("restart.Text", "Restart"),
    ("stay.Text", "Keep installing"),
    ("take_out.Text", "Take the disc out and restart"),
    ("then.Text", "The computer will start {edition} from its disk"),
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
pub const OWN_CSS: &str = "#cancel_title { font-weight: bold }\n#done { font-weight: bold }\n#already { font-weight: bold }\n#failed { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupEndEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupEndEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
