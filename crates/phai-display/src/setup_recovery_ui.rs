// Made by Phai Studio from setup_recovery.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "SetupRecovery",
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
        Control { kind: Kind::Label, id: "title", text: "รหัสกู้คืน 10 ชุด", bounds: [24, 48, 510, 30], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Panel, id: "must", text: "", bounds: [24, 88, 592, 54], anchor: 3, class: "card warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "must_icon", text: "", bounds: [38, 103, 24, 24], anchor: 3, class: "warning", image: "shield-24", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "must_line", text: "จดลงกระดาษเดี๋ยวนี้ หน้านี้แสดงครั้งเดียว", bounds: [74, 92, 530, 24], anchor: 3, class: "warning", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "must_note", text: "มือถือหายต้องใช้รหัสนี้ ไม่มีทั้งสองอย่าง ต้องลงเครื่องใหม่", bounds: [74, 116, 530, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "paper", text: "", bounds: [24, 154, 592, 196], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "n1", text: "1", bounds: [70, 168, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c1", text: "", bounds: [106, 164, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n2", text: "2", bounds: [70, 204, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c2", text: "", bounds: [106, 200, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n3", text: "3", bounds: [70, 240, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c3", text: "", bounds: [106, 236, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n4", text: "4", bounds: [70, 276, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c4", text: "", bounds: [106, 272, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n5", text: "5", bounds: [70, 312, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c5", text: "", bounds: [106, 308, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n6", text: "6", bounds: [350, 168, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c6", text: "", bounds: [386, 164, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n7", text: "7", bounds: [350, 204, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c7", text: "", bounds: [386, 200, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n8", text: "8", bounds: [350, 240, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c8", text: "", bounds: [386, 236, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n9", text: "9", bounds: [350, 276, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c9", text: "", bounds: [386, 272, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "n10", text: "10", bounds: [350, 312, 30, 22], anchor: 3, class: "dim", image: "", font_size: 11, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "c10", text: "", bounds: [386, 308, 190, 30], anchor: 3, class: "", image: "", font_size: 14, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "once", text: "ใช้ได้ชุดละครั้ง เก็บไว้คนละที่กับเครื่อง", bounds: [24, 358, 592, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ask", text: "พิมพ์ชุดที่ {n} จากกระดาษที่จดไว้", bounds: [24, 176, 592, 26], anchor: 3, class: "", image: "", font_size: 12, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "ask_note", text: "ให้แน่ใจว่าจดถูกแล้ว ถ้ายังไม่ได้จด กดย้อนกลับไปดูได้", bounds: [24, 204, 592, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "typed", text: "เช่น K7QM-4XNP", bounds: [24, 236, 240, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 276, 592, 20], anchor: 3, class: "warning", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "ย้อนกลับ", bounds: [20, 396, 120, 34], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "next", text: "จดครบแล้ว\nยืนยัน", bounds: [476, 396, 144, 34], anchor: 12, class: "primary", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("ask.Text", "Type code {n} from your paper"),
    ("ask_note.Text", "To be sure it was written right. Press Back to see them again"),
    ("back.Text", "Back"),
    ("form.Title", "Install Phai"),
    ("must_line.Text", "Write these on paper now. They are shown only once"),
    ("must_note.Text", "A lost phone needs one of these. With neither, install again"),
    ("next.Text", "All written\nConfirm"),
    ("once.Text", "Each works once. Keep them away from this computer"),
    ("step1.Text", "1 Language"),
    ("step2.Text", "2 Network"),
    ("step3.Text", "3 Person"),
    ("step4.Text", "4 Disk"),
    ("title.Text", "10 recovery codes"),
    ("typed.Text", "e.g. K7QM-4XNP"),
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
pub const OWN_CSS: &str = "#step3 { font-weight: bold }\n#title { font-weight: bold }\n#must_line { font-weight: bold }\n#c1 { font-weight: bold }\n#c2 { font-weight: bold }\n#c3 { font-weight: bold }\n#c4 { font-weight: bold }\n#c5 { font-weight: bold }\n#c6 { font-weight: bold }\n#c7 { font-weight: bold }\n#c8 { font-weight: bold }\n#c9 { font-weight: bold }\n#c10 { font-weight: bold }\n#ask { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SetupRecoveryEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SetupRecoveryEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
