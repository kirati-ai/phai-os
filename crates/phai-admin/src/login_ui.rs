// Made by Phai Studio from login.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Login",
    title: "เข้าสู่ระบบ",
    size: [420, 676],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "เข้าสู่ระบบ", bounds: [16, 12, 388, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "success start-hidden", image: "yes", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "why", text: "ติดตั้งเครื่องนี้ด้วย PIN 6 หลักที่แสดงบนจอของเครื่อง", bounds: [16, 82, 388, 40], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_login", text: "ชื่อเข้าระบบ", bounds: [16, 128, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "login", text: "", bounds: [16, 150, 388, 32], anchor: 3, class: "username", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_password", text: "รหัสผ่าน", bounds: [16, 190, 388, 20], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "password", text: "", bounds: [16, 212, 388, 32], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_pin", text: "PIN", bounds: [16, 250, 388, 20], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pin", text: "", bounds: [16, 272, 388, 32], anchor: 3, class: "numeric start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_code", text: "รหัส 6 หลักจากแอปในมือถือ", bounds: [16, 250, 388, 20], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "code", text: "", bounds: [16, 272, 388, 32], anchor: 3, class: "numeric one-time-code start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_spare", text: "รหัสกู้คืนหนึ่งชุด", bounds: [16, 250, 388, 20], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "spare", text: "เช่น K7QM-4XNP", bounds: [16, 272, 388, 32], anchor: 3, class: "start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sign_in", text: "เข้าสู่ระบบ", bounds: [16, 316, 180, 40], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "sign_in" },
        Control { kind: Kind::Label, id: "note", text: "สำหรับผู้ดูแลออฟฟิศ และผู้ใช้ที่ติดตั้งเครื่องนี้", bounds: [16, 364, 388, 20], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "forgot", text: "ลืมรหัสผ่าน", bounds: [16, 388, 180, 28], anchor: 3, class: "flat", image: "", font_size: 0, bold: false, on_click: "forgot" },
        Control { kind: Kind::Button, id: "by_password", text: "ใช้รหัสผ่าน", bounds: [208, 388, 196, 28], anchor: 3, class: "flat start-hidden", image: "", font_size: 0, bold: false, on_click: "by_password" },
        Control { kind: Kind::Button, id: "cert", text: "ดาวน์โหลดใบรับรองของเครื่องนี้", bounds: [16, 428, 388, 28], anchor: 3, class: "link", image: "key", font_size: 0, bold: false, on_click: "cert" },
        Control { kind: Kind::Label, id: "cert_print", text: "", bounds: [16, 460, 388, 84], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "cert_how", text: "", bounds: [16, 548, 388, 112], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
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
pub trait LoginEvents {
    fn sign_in(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn forgot(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn by_password(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cert(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: LoginEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "sign_in" => events.sign_in(c),
        "forgot" => events.forgot(c),
        "by_password" => events.by_password(c),
        "cert" => events.cert(c),
        _ => {}
    }
}
