// Made by Phai Studio from two_step.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "TwoStep",
    title: "ตั้งรหัส 6 หลัก",
    size: [420, 836],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ตั้งรหัส 6 หลัก", bounds: [16, 12, 388, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "why", text: "ทุกครั้งที่เข้าหลังบ้าน จะถามรหัส 6 หลักจากแอปในมือถือต่อจากรหัสผ่าน ใครรู้รหัสผ่านก็ยังเข้าไม่ได้ถ้าไม่มีมือถือของคุณ", bounds: [16, 82, 388, 60], anchor: 3, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step1", text: "1. ลงแอปนี้ในมือถือ (ฟรี เลือกแอปเดียว)", bounds: [16, 148, 388, 24], anchor: 3, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "apps", text: "Google Authenticator หรือ Microsoft Authenticator", bounds: [16, 176, 388, 28], anchor: 3, class: "subheading wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "store", text: "ค้นชื่อนี้ใน Play Store (Android) หรือ App Store (iPhone)", bounds: [16, 206, 388, 24], anchor: 3, class: "muted wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step2", text: "2. เปิดแอปนั้น กด + แล้วเลือกสแกน QR ส่องที่รูปนี้", bounds: [16, 240, 388, 24], anchor: 3, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "qr", text: "QR สำหรับ Google Authenticator หรือ Microsoft Authenticator", bounds: [110, 270, 200, 200], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "camera", text: "กล้องธรรมดาและ LINE สแกนแล้วใช้ไม่ได้ ต้องสแกนจากในแอป", bounds: [16, 478, 388, 24], anchor: 3, class: "muted wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_secret", text: "สแกนไม่ได้: ในแอปเลือกใส่คีย์เอง แล้วพิมพ์รหัสนี้", bounds: [16, 508, 388, 24], anchor: 3, class: "muted wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "secret", text: "", bounds: [16, 534, 388, 24], anchor: 3, class: "mono", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "keep", text: "QR และรหัสนี้เป็นความลับ อย่าส่งให้ใคร", bounds: [16, 566, 388, 24], anchor: 3, class: "danger wrap", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "step3", text: "3. พิมพ์เลข 6 หลักที่แอปแสดง (เปลี่ยนทุก 30 วินาที ไม่ทันใช้เลขใหม่ได้)", bounds: [16, 602, 388, 40], anchor: 3, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "code", text: "", bounds: [16, 648, 388, 32], anchor: 3, class: "numeric one-time-code", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "confirm", text: "ยืนยัน", bounds: [16, 692, 180, 40], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "confirm" },
        Control { kind: Kind::Label, id: "note", text: "มือถือหาย: ตั้งรหัสผ่านใหม่ด้วย PIN ที่จอของเครื่อง แล้วตั้งรหัส 6 หลักใหม่", bounds: [16, 740, 388, 40], anchor: 3, class: "muted note wrap", image: "", font_size: 9, bold: false, on_click: "" },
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
pub trait TwoStepEvents {
    fn confirm(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: TwoStepEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "confirm" => events.confirm(c),
        _ => {}
    }
}
