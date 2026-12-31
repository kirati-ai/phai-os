// Made by Phai Studio from setup_two_step.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupTwoStep",
    title: "ติดตั้งระบบปฏิบัติการไผ่",
    size: [640, 450],
    controls: &[
        Control { kind: Kind::Label, id: "step1", text: "1 ภาษา", bounds: [48, 16, 64, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick1", text: "", bounds: [28, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step2", text: "2 เครือข่าย", bounds: [144, 16, 76, 24], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "tick2", text: "", bounds: [124, 20, 16, 16], anchor: 3, class: "success", image: "yes-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "step_now", text: "", bounds: [224, 16, 92, 24], anchor: 3, class: "group step", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step3", text: "3 ผู้ใช้", bounds: [224, 16, 92, 24], anchor: 3, class: "center", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "step4", text: "4 ดิสก์", bounds: [320, 16, 80, 24], anchor: 3, class: "center dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "logo", text: "", bounds: [550, 14, 70, 70], anchor: 6, class: "app", image: "logo", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ยืนยันตัวตนด้วยมือถือ", bounds: [24, 48, 510, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Panel, id: "must", text: "", bounds: [24, 88, 592, 54], anchor: 3, class: "card warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "must_icon", text: "", bounds: [38, 103, 24, 24], anchor: 3, class: "warning", image: "shield-24", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "must_line", text: "ต้องมีเลขจากมือถือ จึงจะดูแลเครื่องนี้ได้\nควรยืนยันด้วยรหัสจากมือถือ เครื่องนี้จึงจะปลอดภัย", bounds: [74, 92, 530, 24], anchor: 3, class: "warning", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "must_note", text: "เข้าเครื่องใช้รหัสผ่าน แก้ระบบต้องใช้เลขมือถือด้วย ขั้นนี้ข้ามไม่ได้\nใครรู้รหัสผ่านก็แก้เครื่องนี้ไม่ได้ ถ้าไม่มีมือถือของเจ้าของ", bounds: [74, 116, 530, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "qr", text: "", bounds: [24, 154, 204, 204], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step_app", text: "1. ลงแอปนี้ในมือถือ (ฟรี)", bounds: [246, 152, 370, 22], anchor: 3, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "apps", text: "Google Authenticator หรือ Microsoft Authenticator", bounds: [246, 174, 370, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step_scan", text: "2. ในแอปกด + แล้วสแกนรูปนี้", bounds: [246, 204, 370, 22], anchor: 3, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "l_secret", text: "สแกนไม่ได้ ให้พิมพ์รหัสนี้ในแอป", bounds: [246, 226, 370, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "secret", text: "", bounds: [246, 246, 370, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step_code", text: "3. พิมพ์เลข 6 หลักที่แอปแสดง", bounds: [246, 278, 370, 22], anchor: 3, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Edit, id: "code", text: "เลข 6 หลัก", bounds: [246, 304, 150, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [246, 342, 370, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 396, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "skip", text: "ไว้ทีหลัง", bounds: [340, 396, 124, 34], anchor: 12, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "ยืนยัน\nแก้นาฬิกา", bounds: [476, 396, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("apps.Text", "Google Authenticator or Microsoft Authenticator"),
    ("back.Text", "Back"),
    ("code.Text", "6 digits"),
    ("form.Title", "Install Phai"),
    ("l_secret.Text", "Cannot scan? Type this in the app"),
    ("must_line.Text", "Managing this computer takes a code from your phone\nUse a code from your phone to keep this computer safe"),
    ("must_note.Text", "The password signs you in; changing the system takes the code too. No skipping\nA stolen password cannot change this computer without your phone"),
    ("next.Text", "Confirm\nFix the clock"),
    ("skip.Text", "Later"),
    ("step1.Text", "1 Language"),
    ("step2.Text", "2 Network"),
    ("step3.Text", "3 Person"),
    ("step4.Text", "4 Disk"),
    ("step_app.Text", "1. Install this app on your phone (free)"),
    ("step_code.Text", "3. Type the 6 digits the app shows"),
    ("step_scan.Text", "2. In the app press + and scan this"),
    ("title.Text", "Confirm it is you, with your phone"),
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
pub const OWN_CSS: &str = "#step3 { font-weight: bold }\n#title { font-weight: bold }\n#must_line { font-weight: bold }\n#step_app { font-weight: bold }\n#step_scan { font-weight: bold }\n#step_code { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupTwoStepEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupTwoStepEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
