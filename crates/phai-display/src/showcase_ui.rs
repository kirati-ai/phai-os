// Made by Phai Studio from showcase.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Showcase",
    title: "ไผ่มีอะไรให้",
    size: [760, 440],
    controls: &[
        Control { kind: Kind::Picture, id: "mark", text: "", bounds: [24, 18, 32, 32], anchor: 3, class: "success", image: "mark", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ไผ่มีอะไรให้", bounds: [64, 19, 600, 28], anchor: 3, class: "", image: "", font_size: 16, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "line", text: "ฟรี ภาษาไทย ข้อมูลอยู่ในเครื่องของคุณ", bounds: [64, 48, 600, 20], anchor: 3, class: "dim", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "desktop", text: "", bounds: [20, 86, 350, 334], anchor: 3, class: "group soft", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop_title", text: "เดสก์ท็อปไผ่ · Phai Desktop", bounds: [38, 97, 320, 24], anchor: 3, class: "", image: "", font_size: 13, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "desktop_line", text: "คอมพิวเตอร์สำหรับบ้าน โรงเรียน ออฟฟิศ", bounds: [38, 122, 320, 18], anchor: 3, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop0_icon", text: "", bounds: [38, 160, 16, 16], anchor: 3, class: "success", image: "web-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop0", text: "เว็บ เมล ไฟล์ ออฟฟิศ หนัง เพลง พร้อมใช้", bounds: [64, 157, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop1_icon", text: "", bounds: [38, 198, 16, 16], anchor: 3, class: "success", image: "window-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop1", text: "รันโปรแกรม Windows ได้ ไม่ต้องมี Windows", bounds: [64, 195, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop2_icon", text: "", bounds: [38, 236, 16, 16], anchor: 3, class: "success", image: "edit-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop2", text: "พิมพ์ไทยเกษมณีหรือปัตตะโชติ กด ~ สลับภาษา", bounds: [64, 233, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop3_icon", text: "", bounds: [38, 274, 16, 16], anchor: 3, class: "success", image: "ok-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop3", text: "ตัวอักษรไทยถูกต้อง สระวรรณยุกต์ถูกที่", bounds: [64, 271, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop4_icon", text: "", bounds: [38, 312, 16, 16], anchor: 3, class: "success", image: "install-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop4", text: "ติดตั้งจากแผ่นในราว 4 นาที ไม่ต้องต่อเน็ต", bounds: [64, 309, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop5_icon", text: "", bounds: [38, 350, 16, 16], anchor: 3, class: "success", image: "memory-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop5", text: "จอของไผ่เอง วาดด้วย CPU ไม่ต้องมีการ์ดจอ", bounds: [64, 347, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "desktop6_icon", text: "", bounds: [38, 388, 16, 16], anchor: 3, class: "success", image: "office-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "desktop6", text: "กำลังมา: สำนักงานไผ่ · Phai Office", bounds: [64, 385, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "server", text: "", bounds: [390, 86, 350, 334], anchor: 3, class: "group soft", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server_title", text: "เซิร์ฟเวอร์ไผ่ · Phai Server", bounds: [408, 97, 320, 24], anchor: 3, class: "", image: "", font_size: 13, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "server_line", text: "เครื่องแม่ข่ายประจำออฟฟิศ", bounds: [408, 122, 320, 18], anchor: 3, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server0_icon", text: "", bounds: [408, 160, 16, 16], anchor: 3, class: "success", image: "disk-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server0", text: "ติดตั้งจากแผ่นเดียว ไม่ต้องต่ออินเทอร์เน็ต", bounds: [434, 157, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server1_icon", text: "", bounds: [408, 198, 16, 16], anchor: 3, class: "success", image: "memory-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server1", text: "เบา: ใช้หน่วยความจำราว 100 MB", bounds: [434, 195, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server2_icon", text: "", bounds: [408, 236, 16, 16], anchor: 3, class: "success", image: "user-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server2", text: "ดูแลจากหน้าเว็บภาษาไทยหรือมือถือ", bounds: [434, 233, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server3_icon", text: "", bounds: [408, 274, 16, 16], anchor: 3, class: "success", image: "key-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server3", text: "เข้าด้วย QR และ PIN ไม่ต้องจำรหัสยาว", bounds: [434, 271, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server4_icon", text: "", bounds: [408, 312, 16, 16], anchor: 3, class: "success", image: "backup-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server4", text: "สำรองข้อมูลทุกคืน เก็บ 7 วัน กู้คืนได้", bounds: [434, 309, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server5_icon", text: "", bounds: [408, 350, 16, 16], anchor: 3, class: "success", image: "update-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server5", text: "อัปเดตที่มีลายเซ็น ปลอดภัย ย้อนกลับได้", bounds: [434, 347, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "server6_icon", text: "", bounds: [408, 388, 16, 16], anchor: 3, class: "success", image: "network-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "server6", text: "หาเครื่องในออฟฟิศเจอเอง ใช้ได้ทั้ง PC และบอร์ด ARM", bounds: [434, 385, 290, 20], anchor: 3, class: "", image: "", font_size: 10, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("desktop0.Text", "Web, mail, files, office, films and music, ready"),
    ("desktop1.Text", "Runs Windows programs without Windows"),
    ("desktop2.Text", "Thai Kedmanee or Pattachote; ~ switches language"),
    ("desktop3.Text", "Thai letters right, vowels and tones in place"),
    ("desktop4.Text", "Installs from the disc in about 4 minutes, offline"),
    ("desktop5.Text", "Phai's own screen, drawn by the CPU, no graphics card"),
    ("desktop6.Text", "Coming: Phai Office, Phai's office suite"),
    ("desktop_line.Text", "A computer for home, school and office"),
    ("desktop_title.Text", "Phai Desktop"),
    ("form.Title", "What Phai gives"),
    ("line.Text", "Free, in Thai, your data stays on your computer"),
    ("server0.Text", "Installs from one disc, no internet needed"),
    ("server1.Text", "Light: about 100 MB of memory"),
    ("server2.Text", "Looked after from a web page in Thai, or a phone"),
    ("server3.Text", "In with a QR code and a PIN, no long password"),
    ("server4.Text", "Backed up every night, kept 7 days, restorable"),
    ("server5.Text", "Signed updates: safe, and can be undone"),
    ("server6.Text", "Finds the office's machines itself, PCs and ARM boards"),
    ("server_line.Text", "The office's own server"),
    ("server_title.Text", "Phai Server"),
    ("title.Text", "What Phai gives"),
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
pub const OWN_CSS: &str = "#title { font-weight: bold }\n#desktop_title { font-weight: bold }\n#server_title { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait ShowcaseEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ShowcaseEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
