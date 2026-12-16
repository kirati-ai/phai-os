// Made by Phai Studio from backup.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Backup",
    title: "สำรองข้อมูล",
    size: [420, 450],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "สำรองข้อมูล", bounds: [16, 12, 388, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "success start-hidden", image: "yes", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 52, 388, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "backup_now", text: "สำรองตอนนี้", bounds: [16, 84, 180, 40], anchor: 3, class: "primary", image: "backup", font_size: 0, bold: false, on_click: "backup_now" },
        Control { kind: Kind::Label, id: "l_files", text: "ไฟล์สำรองในเครื่องนี้", bounds: [16, 136, 388, 24], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "files", text: "ยังไม่มีไฟล์สำรองในเครื่องนี้", bounds: [16, 164, 388, 160], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "เก็บไว้ที่ /var/backups/phai ในเครื่องนี้ เข้ารหัสทุกไฟล์ กู้คืนด้วยคำสั่ง phai restore", bounds: [16, 336, 388, 36], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "nokey", text: "ยังไม่มีกุญแจกู้คืน ถ้าเครื่องเสียจะเปิดไฟล์สำรองไม่ได้ ตั้งได้ที่หน้าจอของเครื่อง: ตั้งค่าไผ่ > บัญชีและความปลอดภัย > เข้ารหัสดิสก์", bounds: [16, 380, 388, 60], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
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
pub trait BackupEvents {
    fn backup_now(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: BackupEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "backup_now" => events.backup_now(c),
        _ => {}
    }
}
