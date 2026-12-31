// Made by Phai Studio from sql.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Sql",
    title: "ฐานข้อมูลไผ่ · Phai SQL",
    size: [720, 648],
    controls: &[
        Control { kind: Kind::Label, id: "title", text: "ฐานข้อมูลของออฟฟิศ", bounds: [24, 16, 500, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "toggle", text: "เปิดใช้", bounds: [556, 16, 140, 36], anchor: 6, class: "primary", image: "power", font_size: 0, bold: false, on_click: "toggle" },
        Control { kind: Kind::Label, id: "state", text: "กำลังอ่าน…", bounds: [24, 58, 672, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "page", text: "ฐานข้อมูล\nผู้ใช้\nสิทธิ์อ่าน\nสำรอง\nนำเข้า", bounds: [24, 92, 672, 36], anchor: 7, class: "segmented", image: "", font_size: 0, bold: false, on_click: "page" },
        Control { kind: Kind::Check, id: "office", text: "ให้เครื่องในออฟฟิศเข้าได้ (ผ่าน TLS เท่านั้น)", bounds: [24, 140, 520, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "office" },
        Control { kind: Kind::Label, id: "reach", text: "", bounds: [24, 168, 672, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "ssh", text: "ให้ต่อผ่าน SSH ได้ (เจ้าของเครื่องและกลุ่ม phai-sql-ssh)", bounds: [24, 200, 500, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "ssh" },
        Control { kind: Kind::Button, id: "keys", text: "กุญแจ SSH", bounds: [536, 196, 160, 36], anchor: 6, class: "", image: "key", font_size: 0, bold: false, on_click: "keys" },
        Control { kind: Kind::Label, id: "ssh_how", text: "", bounds: [24, 230, 672, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_dbs", text: "ฐานข้อมูลในเครื่องนี้", bounds: [24, 264, 400, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "dbs", text: "ยังไม่มีฐานข้อมูล โปรแกรมสร้างเองด้วย CREATE DATABASE หรือนำเข้าไฟล์ dump ที่หน้า นำเข้า", bounds: [24, 290, 672, 292], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "users", text: "ยังไม่มีผู้ใช้ จึงยังไม่มีใครเข้าได้ ตั้งผู้ใช้แรกข้างล่าง", bounds: [24, 140, 672, 294], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [24, 444, 672, 1], anchor: 13, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_user", text: "ชื่อผู้ใช้", bounds: [24, 460, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "user", text: "เช่น erp", bounds: [140, 454, 200, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_from", text: "เข้าจาก", bounds: [356, 460, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "from", text: "", bounds: [440, 454, 256, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_role", text: "บทบาท", bounds: [24, 506, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "role", text: "", bounds: [140, 500, 556, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_pass", text: "รหัสผ่าน", bounds: [24, 552, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "pass", text: "อย่างน้อย 8 ตัว", bounds: [140, 546, 250, 38], anchor: 9, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_again", text: "อีกครั้ง", bounds: [406, 552, 80, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "again", text: "", bounds: [490, 546, 206, 38], anchor: 9, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "new", text: "ผู้ใช้ใหม่", bounds: [388, 596, 150, 40], anchor: 9, class: "", image: "add", font_size: 0, bold: false, on_click: "new_user" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [546, 596, 150, 40], anchor: 12, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "save" },
        Control { kind: Kind::Label, id: "l_who", text: "ผู้ใช้", bounds: [24, 146, 110, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "who", text: "", bounds: [140, 140, 556, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "pick" },
        Control { kind: Kind::Label, id: "l_in", text: "ฐานข้อมูล", bounds: [24, 192, 110, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "in_db", text: "", bounds: [140, 186, 556, 38], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "pick" },
        Control { kind: Kind::List, id: "tables", text: "เลือกผู้ใช้บทบาท AI หรือ ผู้อ่าน และฐานข้อมูล แล้วเลือกตารางที่ให้อ่าน (เจ้าของอ่านได้ทุกตารางอยู่แล้ว)", bounds: [24, 236, 672, 346], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "grant_all", text: "ทุกตาราง", bounds: [388, 596, 150, 40], anchor: 9, class: "", image: "list", font_size: 0, bold: false, on_click: "grant_all" },
        Control { kind: Kind::Button, id: "grant", text: "ให้อ่าน", bounds: [546, 596, 150, 40], anchor: 12, class: "primary", image: "eye", font_size: 0, bold: false, on_click: "grant" },
        Control { kind: Kind::Label, id: "l_nights", text: "สำรองทุกคืนตอนตีสอง เก็บ 7 คืนล่าสุด ไว้ที่ /var/backups/phai-sql", bounds: [24, 140, 672, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "nights", text: "ยังไม่มีสำรอง คืนนี้ตอนตีสองจะสำรองเอง หรือกด สำรองตอนนี้", bounds: [24, 170, 672, 262], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_back_db", text: "ฐานข้อมูล", bounds: [24, 450, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "back_db", text: "", bounds: [140, 444, 556, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_back_note", text: "คืนค่า: ฐานข้อมูลนั้นกลับเป็นของสำรองที่เลือก ของตอนนี้ถูกสำรองไว้ก่อนเสมอ", bounds: [24, 492, 672, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "backup_now", text: "สำรองตอนนี้", bounds: [388, 596, 150, 40], anchor: 9, class: "", image: "backup", font_size: 0, bold: false, on_click: "backup_now" },
        Control { kind: Kind::Button, id: "restore", text: "คืนค่า", bounds: [546, 596, 150, 40], anchor: 12, class: "", image: "restore", font_size: 0, bold: false, on_click: "restore" },
        Control { kind: Kind::Label, id: "l_dumps", text: "ไฟล์ .sql และ .sql.gz ของ MySQL หรือ MariaDB ใน /srv /home /root /media /mnt", bounds: [24, 140, 672, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "dumps", text: "ไม่พบไฟล์ dump วางไฟล์ในโฟลเดอร์ที่แชร์ (/srv) แล้วกด ค้นอีกครั้ง", bounds: [24, 170, 672, 290], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_into", text: "ลงฐานข้อมูล", bounds: [24, 484, 110, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "into", text: "ชื่อฐานข้อมูล เช่น shop", bounds: [140, 478, 556, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "l_import_note", text: "นำเข้าทั้งไฟล์หรือไม่เข้าเลย ฐานข้อมูลที่มีอยู่แล้วถูกสำรองไว้ก่อน", bounds: [24, 526, 672, 26], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "look", text: "ค้นอีกครั้ง", bounds: [388, 596, 150, 40], anchor: 9, class: "", image: "search", font_size: 0, bold: false, on_click: "look" },
        Control { kind: Kind::Button, id: "import", text: "นำเข้า", bounds: [546, 596, 150, 40], anchor: 12, class: "primary", image: "install", font_size: 0, bold: false, on_click: "import" },
        Control { kind: Kind::Label, id: "said", text: "", bounds: [24, 602, 350, 26], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("backup_now.Text", "Back up now"),
    ("dbs.Text", "No database yet: programs make their own with CREATE DATABASE, or import a dump on the Import page"),
    ("dumps.Text", "No dump found: put the file in a shared folder (/srv), then press Look again"),
    ("form.Title", "Phai SQL"),
    ("grant.Text", "Let read"),
    ("grant_all.Text", "All tables"),
    ("import.Text", "Import"),
    ("into.Text", "Database name, e.g. shop"),
    ("keys.Text", "SSH keys"),
    ("l_again.Text", "Again"),
    ("l_back_db.Text", "Database"),
    ("l_back_note.Text", "Restore: that database goes back to the backup chosen; it is always backed up as it is first"),
    ("l_dbs.Text", "Databases on this machine"),
    ("l_dumps.Text", "MySQL or MariaDB .sql and .sql.gz files in /srv /home /root /media /mnt"),
    ("l_from.Text", "From"),
    ("l_import_note.Text", "The whole file is imported or none of it; a database already there is backed up first"),
    ("l_in.Text", "Database"),
    ("l_into.Text", "Into database"),
    ("l_nights.Text", "Backed up every night at 2:00, the last 7 nights kept, in /var/backups/phai-sql"),
    ("l_pass.Text", "Password"),
    ("l_role.Text", "Role"),
    ("l_user.Text", "User name"),
    ("l_who.Text", "User"),
    ("look.Text", "Look again"),
    ("new.Text", "New user"),
    ("nights.Text", "No backup yet: tonight at 2:00 it makes one, or press Back up now"),
    ("office.Text", "Let the office's machines in (over TLS only)"),
    ("page.Text", "Databases\nUsers\nRead rights\nBackups\nImport"),
    ("pass.Text", "At least 8 characters"),
    ("restore.Text", "Restore"),
    ("save.Text", "Save"),
    ("ssh.Text", "Reach it through SSH (owners and group phai-sql-ssh)"),
    ("state.Text", "Reading…"),
    ("tables.Text", "Choose an AI or guest user and a database, then the tables it may read (an owner reads every table already)"),
    ("title.Text", "The office's databases"),
    ("toggle.Text", "Turn on"),
    ("user.Text", "e.g. erp"),
    ("users.Text", "No user yet, so nobody can log in: set the first one below"),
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
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "#l_dbs { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait SqlEvents {
    fn toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn office(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn keys(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn new_user(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pick(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn grant_all(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn grant(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn backup_now(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn restore(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn look(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn import(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: SqlEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "toggle" => events.toggle(c),
        "page" => events.page(c),
        "office" => events.office(c),
        "ssh" => events.ssh(c),
        "keys" => events.keys(c),
        "new_user" => events.new_user(c),
        "save" => events.save(c),
        "pick" => events.pick(c),
        "grant_all" => events.grant_all(c),
        "grant" => events.grant(c),
        "backup_now" => events.backup_now(c),
        "restore" => events.restore(c),
        "look" => events.look(c),
        "import" => events.import(c),
        _ => {}
    }
}
