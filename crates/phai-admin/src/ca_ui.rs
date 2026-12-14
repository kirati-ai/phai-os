// Made by Phai Studio from ca.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Ca",
    title: "ใบรับรองของออฟฟิศ",
    size: [420, 944],
    controls: &[
        Control { kind: Kind::Label, id: "heading", text: "ใบรับรองของออฟฟิศ", bounds: [16, 12, 388, 48], anchor: 3, class: "heading", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "intro", text: "ติดตั้งใบนี้ในแต่ละเครื่องครั้งเดียว แล้วหน้าเว็บ อีเมล และเครื่องพิมพ์ของออฟฟิศจะไม่เตือนว่าไม่ปลอดภัยอีก ใบนี้ใช้ได้กับชื่อของออฟฟิศและที่อยู่ภายในเท่านั้น ใช้ปลอมเป็นเว็บอื่นไม่ได้ เครื่อง Phai Desktop ที่เข้าร่วมออฟฟิศแล้วได้ใบนี้เองโดยไม่ต้องทำอะไร", bounds: [16, 64, 388, 96], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "print", text: "", bounds: [16, 164, 388, 100], anchor: 3, class: "dim latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_windows", text: "Windows 10 และ 11", bounds: [16, 274, 240, 32], anchor: 3, class: "subheading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "windows", text: "ดาวน์โหลด", bounds: [264, 274, 140, 32], anchor: 3, class: "", image: "install", font_size: 0, bold: false, on_click: "windows" },
        Control { kind: Kind::Label, id: "s_windows", text: "เปิดไฟล์ที่ได้ › ติดตั้งใบรับรอง › เลือก เครื่องนี้ (Local Machine) › วางใบรับรองในที่เก็บนี้ › Trusted Root Certification Authorities › ถัดไป › เสร็จสิ้น แล้วปิดเบราว์เซอร์และเปิดใหม่", bounds: [16, 312, 388, 72], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_apple", text: "iPhone, iPad และ Mac", bounds: [16, 394, 240, 32], anchor: 3, class: "subheading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "apple", text: "ดาวน์โหลด", bounds: [264, 394, 140, 32], anchor: 3, class: "", image: "install", font_size: 0, bold: false, on_click: "apple" },
        Control { kind: Kind::Label, id: "s_apple", text: "iPhone และ iPad: เปิดหน้านี้ใน Safari แล้วกดดาวน์โหลด › การตั้งค่า › ดาวน์โหลดโปรไฟล์แล้ว › ติดตั้ง จากนั้น ทั่วไป › เกี่ยวกับ › การตั้งค่าความเชื่อถือใบรับรอง แล้วเปิดใบนี้ Mac: เปิดไฟล์ที่ได้ › การตั้งค่าระบบ › โปรไฟล์ › ติดตั้ง", bounds: [16, 432, 388, 92], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_android", text: "Android", bounds: [16, 534, 240, 32], anchor: 3, class: "subheading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "android", text: "ดาวน์โหลด", bounds: [264, 534, 140, 32], anchor: 3, class: "", image: "install", font_size: 0, bold: false, on_click: "android" },
        Control { kind: Kind::Label, id: "s_android", text: "การตั้งค่า › ความปลอดภัย › การเข้ารหัสและข้อมูลเข้าสู่ระบบ › ติดตั้งใบรับรอง › ใบรับรอง CA › ติดตั้งต่อไป แล้วเลือกไฟล์ที่ได้ (ชื่อเมนูต่างกันเล็กน้อยตามยี่ห้อเครื่อง)", bounds: [16, 572, 388, 72], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "qr", text: "QR ของที่อยู่หน้านี้", bounds: [130, 664, 160, 160], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "scan", text: "สแกนเพื่อเปิดหน้านี้บนมือถือ", bounds: [16, 828, 388, 20], anchor: 3, class: "center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "address", text: "", bounds: [16, 850, 388, 18], anchor: 3, class: "dim center", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 884, 388, 40], anchor: 3, class: "danger start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &[];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    let _ = lang;
    None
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CaEvents {
    fn windows(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn apple(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn android(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CaEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "windows" => events.windows(c),
        "apple" => events.apple(c),
        "android" => events.android(c),
        _ => {}
    }
}
