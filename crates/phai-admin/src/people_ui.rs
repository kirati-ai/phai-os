// Made by Phai Studio from people.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "People",
    title: "ผู้ใช้และกลุ่ม",
    size: [600, 1932],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ผู้ใช้และกลุ่ม", bounds: [16, 12, 568, 36], anchor: 3, class: "heading", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "done", text: "", bounds: [16, 56, 568, 24], anchor: 3, class: "success start-hidden", image: "yes", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [16, 56, 568, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "no_admin", text: "ยังไม่มีผู้ดูแลออฟฟิศ: เพิ่มคน แล้วใส่ในกลุ่ม “ผู้ดูแลออฟฟิศ”", bounds: [16, 88, 568, 24], anchor: 3, class: "danger start-hidden", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_people", text: "คน", bounds: [16, 120, 568, 26], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "people", text: "ยังไม่มีคน", bounds: [16, 154, 568, 160], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "enable", text: "เปิดบัญชี", bounds: [16, 322, 184, 36], anchor: 3, class: "flat", image: "yes", font_size: 0, bold: false, on_click: "enable" },
        Control { kind: Kind::Button, id: "disable", text: "ปิดบัญชี", bounds: [208, 322, 184, 36], anchor: 3, class: "flat", image: "cancel", font_size: 0, bold: false, on_click: "disable" },
        Control { kind: Kind::Button, id: "remove_person", text: "ลบ", bounds: [400, 322, 184, 36], anchor: 3, class: "flat danger", image: "delete", font_size: 0, bold: false, on_click: "remove_person" },
        Control { kind: Kind::Edit, id: "new_password", text: "รหัสผ่านใหม่ อย่างน้อย 8 ตัว", bounds: [16, 366, 380, 32], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "set_password", text: "ตั้งรหัสผ่าน", bounds: [404, 366, 180, 32], anchor: 3, class: "", image: "key", font_size: 0, bold: false, on_click: "set_password" },
        Control { kind: Kind::Label, id: "l_add_person", text: "เพิ่มคน", bounds: [16, 446, 568, 26], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "person_display", text: "ชื่อที่แสดง เช่น สมชาย ใจดี", bounds: [16, 480, 568, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "person_login", text: "ชื่อเข้าระบบ a-z 0-9", bounds: [16, 520, 568, 32], anchor: 3, class: "latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "person_password", text: "รหัสผ่าน (เว้นไว้ได้)", bounds: [16, 560, 568, 32], anchor: 3, class: "password new-password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add_person", text: "เพิ่มคน", bounds: [16, 600, 568, 36], anchor: 3, class: "primary", image: "add", font_size: 0, bold: false, on_click: "add_person" },
        Control { kind: Kind::Label, id: "l_groups", text: "กลุ่ม", bounds: [16, 644, 568, 26], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "groups", text: "ยังไม่มีกลุ่ม", bounds: [16, 678, 568, 140], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "member", text: "", bounds: [16, 826, 280, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add_member", text: "ใส่ในกลุ่มที่เลือก", bounds: [304, 826, 136, 32], anchor: 3, class: "flat", image: "add", font_size: 0, bold: false, on_click: "add_member" },
        Control { kind: Kind::Button, id: "remove_member", text: "เอาออกจากกลุ่ม", bounds: [448, 826, 136, 32], anchor: 3, class: "flat", image: "close", font_size: 0, bold: false, on_click: "remove_member" },
        Control { kind: Kind::Button, id: "remove_group", text: "ลบกลุ่ม", bounds: [16, 906, 568, 36], anchor: 3, class: "flat danger", image: "delete", font_size: 0, bold: false, on_click: "remove_group" },
        Control { kind: Kind::Edit, id: "group_display", text: "ชื่อกลุ่ม เช่น ฝ่ายขาย", bounds: [16, 950, 276, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "group_name", text: "ชื่อในระบบ เช่น sales", bounds: [300, 950, 284, 32], anchor: 3, class: "latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add_group", text: "เพิ่มกลุ่ม", bounds: [16, 990, 568, 36], anchor: 3, class: "primary", image: "add", font_size: 0, bold: false, on_click: "add_group" },
        Control { kind: Kind::Label, id: "l_policies", text: "นโยบาย", bounds: [16, 1034, 568, 26], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "policies", text: "ยังไม่มีนโยบาย: รหัสผ่านอย่างน้อย 8 ตัว ไม่ล็อกจอเอง และใช้ได้ทุกโปรแกรม", bounds: [16, 1068, 568, 110], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove_policy", text: "เอานโยบายที่เลือกออก", bounds: [16, 1186, 568, 36], anchor: 3, class: "flat", image: "close", font_size: 0, bold: false, on_click: "remove_policy" },
        Control { kind: Kind::Combo, id: "policy_who", text: "", bounds: [16, 1230, 568, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "policy_min", text: "รหัสผ่านอย่างน้อย (8-64 ตัว)", bounds: [16, 1270, 276, 32], anchor: 3, class: "numeric", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "policy_lock", text: "ล็อกจอเมื่อไม่ใช้ (นาที)", bounds: [300, 1270, 284, 32], anchor: 3, class: "numeric", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "policy_deny", text: "โปรแกรมที่ห้ามใช้ เช่น foot", bounds: [16, 1310, 568, 32], anchor: 3, class: "latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "set_policy", text: "ตั้งนโยบาย", bounds: [16, 1350, 568, 36], anchor: 3, class: "primary", image: "settings", font_size: 0, bold: false, on_click: "set_policy" },
        Control { kind: Kind::Label, id: "policy_note", text: "ตั้งใหม่แทนนโยบายเดิมของกลุ่มนั้นทั้งหมด คนที่อยู่หลายกลุ่มได้ข้อที่เข้มที่สุด (รหัสยาวที่สุด ล็อกเร็วที่สุด ห้ามทุกโปรแกรมที่กลุ่มใดห้าม) เครื่องเดสก์ท็อปไผ่ได้นโยบายตอนลงชื่อ", bounds: [16, 1394, 568, 40], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_shares", text: "โฟลเดอร์ที่แชร์", bounds: [16, 1442, 568, 26], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "rules", text: "ยังไม่มีใครมีสิทธิ์ในโฟลเดอร์ที่แชร์", bounds: [16, 1476, 568, 140], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "remove_rule", text: "เอาสิทธิ์ที่เลือกออก", bounds: [16, 1624, 568, 36], anchor: 3, class: "flat", image: "close", font_size: 0, bold: false, on_click: "remove_rule" },
        Control { kind: Kind::Combo, id: "rule_share", text: "", bounds: [16, 1668, 276, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "rule_path", text: "โฟลเดอร์ย่อย (เว้นไว้ = ทั้งแชร์)", bounds: [300, 1668, 284, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "rule_who", text: "", bounds: [16, 1708, 276, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "rule_level", text: "อ่าน\nอ่านเขียน\nจัดการ\nห้าม", bounds: [300, 1708, 284, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "grant", text: "ให้สิทธิ์", bounds: [16, 1748, 280, 36], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "grant" },
        Control { kind: Kind::Button, id: "remove_share", text: "เลิกแชร์โฟลเดอร์นี้", bounds: [304, 1748, 280, 36], anchor: 3, class: "flat danger", image: "delete", font_size: 0, bold: false, on_click: "remove_share" },
        Control { kind: Kind::Edit, id: "share_display", text: "ชื่อที่แสดง เช่น เอกสารบริษัท", bounds: [16, 1792, 276, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "share_name", text: "ชื่อแชร์ เช่น Docs", bounds: [300, 1792, 284, 32], anchor: 3, class: "latin", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "add_share", text: "เพิ่มโฟลเดอร์ที่แชร์", bounds: [16, 1832, 568, 36], anchor: 3, class: "primary", image: "add", font_size: 0, bold: false, on_click: "add_share" },
        Control { kind: Kind::Label, id: "note", text: "“ห้าม” ชนะทุกสิทธิ์ โฟลเดอร์ย่อยได้สิทธิ์ของโฟลเดอร์ข้างบนด้วย ระบบไฟล์ของเครื่องบังคับตามนี้อีกชั้น ทุกการเปลี่ยนถูกบันทึกไว้ใน /var/lib/phai/directory.log", bounds: [16, 1876, 568, 40], anchor: 3, class: "muted note", image: "", font_size: 0, bold: false, on_click: "" },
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
pub trait PeopleEvents {
    fn enable(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disable(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove_person(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn set_password(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add_person(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add_member(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove_member(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove_group(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add_group(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove_policy(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn set_policy(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove_rule(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn grant(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn remove_share(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn add_share(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: PeopleEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "enable" => events.enable(c),
        "disable" => events.disable(c),
        "remove_person" => events.remove_person(c),
        "set_password" => events.set_password(c),
        "add_person" => events.add_person(c),
        "add_member" => events.add_member(c),
        "remove_member" => events.remove_member(c),
        "remove_group" => events.remove_group(c),
        "add_group" => events.add_group(c),
        "remove_policy" => events.remove_policy(c),
        "set_policy" => events.set_policy(c),
        "remove_rule" => events.remove_rule(c),
        "grant" => events.grant(c),
        "remove_share" => events.remove_share(c),
        "add_share" => events.add_share(c),
        _ => {}
    }
}
