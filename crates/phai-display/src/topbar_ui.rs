// Made by Phai Studio from topbar.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Topbar",
    title: "แถบบนสุด",
    size: [1280, 28],
    controls: &[
        Control { kind: Kind::Panel, id: "bar", text: "start | @mark-18:own ไผ่\n>\ndrive | @disk-16:accent\nbattery | @battery-16 100%\nsound | @sound-16 50%\nlang | @lang-th-16\nbell | @bell-16\nclock | อา. 1 ม.ค.  00:00\n", bounds: [0, 0, 1280, 28], anchor: 15, class: "menubar top", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("bar.Text", "start | @mark-18:own Phai\n>\ndrive | @disk-16:accent\nbattery | @battery-16 100%\nsound | @sound-16 50%\nlang | @lang-th-16\nbell | @bell-16\nclock | Sun 1 Jan  00:00\n"),
    ("form.Title", "Top bar"),
    ("menu.recent_none.none", "No programs opened yet"),
    ("menu.start.about", "About This Computer"),
    ("menu.start.center", "Program Center"),
    ("menu.start.force_quit", "Force Quit"),
    ("menu.start.lock", "Lock Screen"),
    ("menu.start.logout", "Log Out"),
    ("menu.start.recent", "Recent Items"),
    ("menu.start.restart", "Restart"),
    ("menu.start.settings", "Control Panel"),
    ("menu.start.shutdown", "Shut Down"),
    ("menu.start.sleep", "Sleep"),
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// A menu by its name (`file` for `menu_file`), for a menu bar's titles (a panel of class `menubar`),
/// in English when `english` (`live.english()`).
pub fn menu_named(name: &str, english: bool) -> Option<Vec<phai_surface::MenuItem>> {
    menu_named_in(name, if english { words("en") } else { None })
}

/// A menu by its name in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_named_in(name: &str, table: Option<phai_surface::words::Table>) -> Option<Vec<phai_surface::MenuItem>> {
    let _ = table;
    match name {
        "start" => Some(menu_start_in(table)),
        "recent_none" => Some(menu_recent_none_in(table)),
        _ => None,
    }
}

/// The menu "start" as designed.
pub fn menu_start() -> Vec<phai_surface::MenuItem> {
    menu_start_in(None)
}

/// The menu "start", in English when `english`.
pub fn menu_start_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_start_in(if english { words("en") } else { None })
}

/// The menu "start" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_start_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("about", word(table, "menu.start.about", "เกี่ยวกับเครื่องนี้")).icon("help").keys("").class("tile tile-gray"),
        MenuItem::line(),
        MenuItem::new("settings", word(table, "menu.start.settings", "แผงควบคุม")).icon("settings").keys("Win+I").class("tile tile-slate"),
        MenuItem::new("center", word(table, "menu.start.center", "ศูนย์โปรแกรม")).icon("install").keys("").class("tile tile-green"),
        MenuItem::line(),
        MenuItem::new("recent", word(table, "menu.start.recent", "รายการล่าสุด")).icon("clock").keys("").class("tile tile-pink"),
        MenuItem::line(),
        MenuItem::new("force_quit", word(table, "menu.start.force_quit", "บังคับปิดโปรแกรม")).icon("close").keys("Ctrl+Alt+Esc").class("tile tile-red"),
        MenuItem::line(),
        MenuItem::new("sleep", word(table, "menu.start.sleep", "พักเครื่อง")).icon("night").keys("").class("tile tile-indigo"),
        MenuItem::new("restart", word(table, "menu.start.restart", "เริ่มใหม่")).icon("restart").keys("").class("tile tile-blue"),
        MenuItem::new("shutdown", word(table, "menu.start.shutdown", "ปิดเครื่อง")).icon("power").keys("").class("tile tile-red"),
        MenuItem::line(),
        MenuItem::new("lock", word(table, "menu.start.lock", "ล็อกหน้าจอ")).icon("key").keys("Win+L").class("tile tile-orange"),
        MenuItem::new("logout", word(table, "menu.start.logout", "ออกจากระบบ")).icon("user").keys("").class("tile tile-gray"),
    ]
}

/// The menu "recent_none" as designed.
pub fn menu_recent_none() -> Vec<phai_surface::MenuItem> {
    menu_recent_none_in(None)
}

/// The menu "recent_none", in English when `english`.
pub fn menu_recent_none_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_recent_none_in(if english { words("en") } else { None })
}

/// The menu "recent_none" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_recent_none_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("none", word(table, "menu.recent_none.none", "ยังไม่ได้เปิดโปรแกรมใด")).icon("").keys("").off(true),
    ]
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait TopbarEvents {
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: TopbarEvents + ?Sized>(events: &mut E, c: &Control) {
    let _ = (events, c);
}
