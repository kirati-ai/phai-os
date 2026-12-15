// Made by Phai Studio from files.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Files",
    title: "ไฟล์ไผ่ · Phai Files",
    size: [940, 560],
    controls: &[
        Control { kind: Kind::Tabs, id: "tabs", text: "", bounds: [0, 0, 940, 36], anchor: 7, class: "", image: "folder", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "bar", text: "", bounds: [0, 36, 940, 82], anchor: 7, class: "bar", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "back", text: "", bounds: [6, 40, 32, 32], anchor: 3, class: "flat", image: "back", font_size: 0, bold: false, on_click: "back" },
        Control { kind: Kind::Button, id: "forward", text: "", bounds: [40, 40, 32, 32], anchor: 3, class: "flat", image: "forward", font_size: 0, bold: false, on_click: "forward" },
        Control { kind: Kind::Button, id: "up", text: "", bounds: [74, 40, 32, 32], anchor: 3, class: "flat", image: "up", font_size: 0, bold: false, on_click: "up" },
        Control { kind: Kind::Button, id: "refresh", text: "", bounds: [108, 40, 32, 32], anchor: 3, class: "flat", image: "restart", font_size: 0, bold: false, on_click: "refresh" },
        Control { kind: Kind::Panel, id: "pathbox", text: "", bounds: [146, 40, 560, 32], anchor: 7, class: "field", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "path", text: "", bounds: [148, 40, 556, 32], anchor: 7, class: "address", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "findbox", text: "", bounds: [712, 40, 222, 32], anchor: 6, class: "field", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "find", text: "ค้นหา", bounds: [714, 40, 190, 32], anchor: 6, class: "address", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "find_icon", text: "", bounds: [908, 48, 16, 16], anchor: 6, class: "dim", image: "search-16", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "new", text: "ใหม่", bounds: [8, 80, 84, 32], anchor: 3, class: "primary", image: "add", font_size: 0, bold: false, on_click: "new_menu" },
        Control { kind: Kind::Panel, id: "sep1", text: "", bounds: [100, 86, 1, 20], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "cut", text: "", bounds: [108, 80, 32, 32], anchor: 3, class: "flat", image: "cut", font_size: 0, bold: false, on_click: "cut" },
        Control { kind: Kind::Button, id: "copy", text: "", bounds: [142, 80, 32, 32], anchor: 3, class: "flat", image: "copy", font_size: 0, bold: false, on_click: "copy" },
        Control { kind: Kind::Button, id: "paste", text: "", bounds: [176, 80, 32, 32], anchor: 3, class: "flat", image: "paste", font_size: 0, bold: false, on_click: "paste" },
        Control { kind: Kind::Button, id: "rename", text: "", bounds: [210, 80, 32, 32], anchor: 3, class: "flat", image: "rename", font_size: 0, bold: false, on_click: "rename" },
        Control { kind: Kind::Button, id: "share", text: "", bounds: [244, 80, 32, 32], anchor: 3, class: "flat", image: "share", font_size: 0, bold: false, on_click: "share" },
        Control { kind: Kind::Button, id: "delete", text: "", bounds: [278, 80, 32, 32], anchor: 3, class: "flat", image: "delete", font_size: 0, bold: false, on_click: "delete" },
        Control { kind: Kind::Panel, id: "sep2", text: "", bounds: [318, 86, 1, 20], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "sort", text: "เรียง", bounds: [326, 80, 88, 32], anchor: 3, class: "flat", image: "sort", font_size: 0, bold: false, on_click: "sort_menu" },
        Control { kind: Kind::Button, id: "view", text: "มุมมอง", bounds: [416, 80, 116, 32], anchor: 3, class: "flat", image: "view", font_size: 0, bold: false, on_click: "view_menu" },
        Control { kind: Kind::Button, id: "more", text: "", bounds: [534, 80, 32, 32], anchor: 3, class: "flat", image: "more", font_size: 0, bold: false, on_click: "more_menu" },
        Control { kind: Kind::Button, id: "pane_button", text: "รายละเอียด", bounds: [796, 80, 138, 32], anchor: 6, class: "flat choice", image: "pane", font_size: 0, bold: false, on_click: "pane" },
        Control { kind: Kind::List, id: "places", text: "", bounds: [6, 124, 188, 404], anchor: 11, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "sep3", text: "", bounds: [198, 124, 1, 404], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "files", text: "โฟลเดอร์นี้ว่าง", bounds: [204, 124, 494, 404], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "files_wide", text: "โฟลเดอร์นี้ว่าง", bounds: [204, 124, 730, 404], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "sep4", text: "", bounds: [704, 124, 1, 404], anchor: 14, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "preview", text: "", bounds: [714, 130, 218, 136], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pane_name", text: "", bounds: [714, 272, 218, 24], anchor: 6, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "facts", text: "", bounds: [708, 300, 228, 170], anchor: 6, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open", text: "เปิด", bounds: [714, 478, 104, 32], anchor: 6, class: "primary", image: "", font_size: 0, bold: false, on_click: "open" },
        Control { kind: Kind::Button, id: "share2", text: "แชร์", bounds: [826, 478, 104, 32], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "share" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [12, 534, 760, 22], anchor: 13, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "as_list", text: "", bounds: [870, 530, 30, 28], anchor: 12, class: "flat choice", image: "list", font_size: 0, bold: false, on_click: "as_list" },
        Control { kind: Kind::Button, id: "as_icons", text: "", bounds: [904, 530, 30, 28], anchor: 12, class: "flat choice", image: "grid", font_size: 0, bold: false, on_click: "as_icons" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("files.Text", "This folder is empty"),
    ("files_wide.Text", "This folder is empty"),
    ("find.Text", "Search"),
    ("form.Title", "Phai Files"),
    ("menu.back.b_admin", "Open as the machine's administrator"),
    ("menu.back.b_new_folder", "New folder"),
    ("menu.back.b_new_text", "New text document"),
    ("menu.back.b_paste", "Paste"),
    ("menu.back.b_props", "Properties"),
    ("menu.back.b_refresh", "Refresh"),
    ("menu.back.b_select_all", "Select all"),
    ("menu.back.b_terminal", "Open in terminal"),
    ("menu.columns.c_date", "Date modified"),
    ("menu.columns.c_default", "Reset columns"),
    ("menu.columns.c_kind", "Type"),
    ("menu.columns.c_made", "Date created"),
    ("menu.columns.c_owner", "Owner"),
    ("menu.columns.c_rights", "Permissions"),
    ("menu.columns.c_size", "Size"),
    ("menu.item.i_admin", "Open as the machine's administrator"),
    ("menu.item.i_copy", "Copy"),
    ("menu.item.i_cut", "Cut"),
    ("menu.item.i_delete", "Delete"),
    ("menu.item.i_open", "Open"),
    ("menu.item.i_open_tab", "Open in a new tab"),
    ("menu.item.i_paste", "Paste"),
    ("menu.item.i_people_edit", "Let people here view and change"),
    ("menu.item.i_people_hide", "Hide from people here"),
    ("menu.item.i_people_view", "Let people here view"),
    ("menu.item.i_pin", "Pin"),
    ("menu.item.i_props", "Properties"),
    ("menu.item.i_rename", "Rename"),
    ("menu.item.i_share", "Share this folder"),
    ("menu.more.empty_trash", "Empty Trash"),
    ("menu.more.invert", "Invert selection"),
    ("menu.more.options", "Options"),
    ("menu.more.pin", "Pin to the side"),
    ("menu.more.props", "Properties"),
    ("menu.more.select_all", "Select all"),
    ("menu.more.select_none", "Select none"),
    ("menu.more.terminal", "Open in terminal"),
    ("menu.more.undo", "Undo"),
    ("menu.new.new_folder", "Folder"),
    ("menu.new.new_text", "Text document"),
    ("menu.sort.s_date", "Date modified"),
    ("menu.sort.s_down", "Descending"),
    ("menu.sort.s_kind", "Type"),
    ("menu.sort.s_name", "Name"),
    ("menu.sort.s_size", "Size"),
    ("menu.sort.s_up", "Ascending"),
    ("menu.trashed.t_delete_forever", "Delete forever"),
    ("menu.trashed.t_empty_trash", "Empty Trash"),
    ("menu.trashed.t_restore", "Restore"),
    ("menu.view.pane", "Details pane"),
    ("menu.view.show_hidden", "Show hidden files"),
    ("menu.view.v_content", "Content"),
    ("menu.view.v_details", "Details"),
    ("menu.view.v_l", "Large icons"),
    ("menu.view.v_list", "List"),
    ("menu.view.v_m", "Medium icons"),
    ("menu.view.v_s", "Small icons"),
    ("menu.view.v_tiles", "Tiles"),
    ("menu.view.v_xl", "Extra large icons"),
    ("new.Text", "New"),
    ("open.Text", "Open"),
    ("pane_button.Text", "Details"),
    ("share2.Text", "Share"),
    ("sort.Text", "Sort"),
    ("view.Text", "View"),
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
pub const OWN_CSS: &str = "#pane_name { font-weight: bold }\n";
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
        "new" => Some(menu_new_in(table)),
        "view" => Some(menu_view_in(table)),
        "sort" => Some(menu_sort_in(table)),
        "more" => Some(menu_more_in(table)),
        "item" => Some(menu_item_in(table)),
        "back" => Some(menu_back_in(table)),
        "columns" => Some(menu_columns_in(table)),
        "trashed" => Some(menu_trashed_in(table)),
        _ => None,
    }
}

/// The menu "new" as designed.
pub fn menu_new() -> Vec<phai_surface::MenuItem> {
    menu_new_in(None)
}

/// The menu "new", in English when `english`.
pub fn menu_new_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_new_in(if english { words("en") } else { None })
}

/// The menu "new" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_new_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("new_folder", word(table, "menu.new.new_folder", "โฟลเดอร์")).icon("folder").keys("Ctrl+Shift+N"),
        MenuItem::new("new_text", word(table, "menu.new.new_text", "เอกสารข้อความ")).icon("file").keys(""),
    ]
}

/// The menu "view" as designed.
pub fn menu_view() -> Vec<phai_surface::MenuItem> {
    menu_view_in(None)
}

/// The menu "view", in English when `english`.
pub fn menu_view_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_view_in(if english { words("en") } else { None })
}

/// The menu "view" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_view_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("v_xl", word(table, "menu.view.v_xl", "ไอคอนใหญ่พิเศษ")).icon("grid").keys("Ctrl+Shift+1"),
        MenuItem::new("v_l", word(table, "menu.view.v_l", "ไอคอนใหญ่")).icon("grid").keys("Ctrl+Shift+2"),
        MenuItem::new("v_m", word(table, "menu.view.v_m", "ไอคอนกลาง")).icon("grid").keys("Ctrl+Shift+3"),
        MenuItem::new("v_s", word(table, "menu.view.v_s", "ไอคอนเล็ก")).icon("grid").keys("Ctrl+Shift+4"),
        MenuItem::new("v_list", word(table, "menu.view.v_list", "รายการ")).icon("list").keys("Ctrl+Shift+5"),
        MenuItem::new("v_details", word(table, "menu.view.v_details", "รายละเอียด")).icon("list").keys("Ctrl+Shift+6"),
        MenuItem::new("v_tiles", word(table, "menu.view.v_tiles", "ไทล์")).icon("view").keys("Ctrl+Shift+7"),
        MenuItem::new("v_content", word(table, "menu.view.v_content", "เนื้อหา")).icon("view").keys("Ctrl+Shift+8"),
        MenuItem::line(),
        MenuItem::new("pane", word(table, "menu.view.pane", "บานรายละเอียด")).icon("pane").keys(""),
        MenuItem::line(),
        MenuItem::new("show_hidden", word(table, "menu.view.show_hidden", "แสดงไฟล์ที่ซ่อน")).icon("").keys("Ctrl+H"),
    ]
}

/// The menu "sort" as designed.
pub fn menu_sort() -> Vec<phai_surface::MenuItem> {
    menu_sort_in(None)
}

/// The menu "sort", in English when `english`.
pub fn menu_sort_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_sort_in(if english { words("en") } else { None })
}

/// The menu "sort" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_sort_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("s_name", word(table, "menu.sort.s_name", "ชื่อ")).icon("").keys(""),
        MenuItem::new("s_date", word(table, "menu.sort.s_date", "วันที่แก้ไข")).icon("").keys(""),
        MenuItem::new("s_kind", word(table, "menu.sort.s_kind", "ชนิด")).icon("").keys(""),
        MenuItem::new("s_size", word(table, "menu.sort.s_size", "ขนาด")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("s_up", word(table, "menu.sort.s_up", "น้อยไปมาก")).icon("").keys(""),
        MenuItem::new("s_down", word(table, "menu.sort.s_down", "มากไปน้อย")).icon("").keys(""),
    ]
}

/// The menu "more" as designed.
pub fn menu_more() -> Vec<phai_surface::MenuItem> {
    menu_more_in(None)
}

/// The menu "more", in English when `english`.
pub fn menu_more_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_more_in(if english { words("en") } else { None })
}

/// The menu "more" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_more_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("undo", word(table, "menu.more.undo", "เลิกทำ")).icon("back").keys("Ctrl+Z"),
        MenuItem::line(),
        MenuItem::new("pin", word(table, "menu.more.pin", "ปักหมุดไว้ด้านข้าง")).icon("pin").keys(""),
        MenuItem::line(),
        MenuItem::new("select_all", word(table, "menu.more.select_all", "เลือกทั้งหมด")).icon("").keys("Ctrl+A"),
        MenuItem::new("select_none", word(table, "menu.more.select_none", "ไม่เลือก")).icon("").keys(""),
        MenuItem::new("invert", word(table, "menu.more.invert", "กลับการเลือก")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("terminal", word(table, "menu.more.terminal", "เปิดในเทอร์มินัล")).icon("terminal").keys(""),
        MenuItem::new("empty_trash", word(table, "menu.more.empty_trash", "ล้างถังขยะ")).icon("delete").keys(""),
        MenuItem::line(),
        MenuItem::new("props", word(table, "menu.more.props", "คุณสมบัติ")).icon("edit").keys(""),
        MenuItem::new("options", word(table, "menu.more.options", "ตัวเลือก")).icon("settings").keys(""),
    ]
}

/// The menu "item" as designed.
pub fn menu_item() -> Vec<phai_surface::MenuItem> {
    menu_item_in(None)
}

/// The menu "item", in English when `english`.
pub fn menu_item_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_item_in(if english { words("en") } else { None })
}

/// The menu "item" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_item_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("i_open", word(table, "menu.item.i_open", "เปิด")).icon("").keys("Enter"),
        MenuItem::new("i_open_tab", word(table, "menu.item.i_open_tab", "เปิดในแท็บใหม่")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("i_cut", word(table, "menu.item.i_cut", "ตัด")).icon("cut").keys("Ctrl+X"),
        MenuItem::new("i_copy", word(table, "menu.item.i_copy", "คัดลอก")).icon("copy").keys("Ctrl+C"),
        MenuItem::new("i_paste", word(table, "menu.item.i_paste", "วาง")).icon("paste").keys("Ctrl+V"),
        MenuItem::new("i_rename", word(table, "menu.item.i_rename", "เปลี่ยนชื่อ")).icon("rename").keys("F2"),
        MenuItem::new("i_delete", word(table, "menu.item.i_delete", "ลบ")).icon("delete").keys("Delete"),
        MenuItem::line(),
        MenuItem::new("i_pin", word(table, "menu.item.i_pin", "ปักหมุด")).icon("pin").keys(""),
        MenuItem::new("i_share", word(table, "menu.item.i_share", "แชร์โฟลเดอร์นี้")).icon("share").keys(""),
        MenuItem::new("i_people_view", word(table, "menu.item.i_people_view", "ให้คนในเครื่องดูได้")).icon("people").keys(""),
        MenuItem::new("i_people_edit", word(table, "menu.item.i_people_edit", "ให้คนในเครื่องดูและแก้ได้")).icon("people").keys(""),
        MenuItem::new("i_people_hide", word(table, "menu.item.i_people_hide", "ไม่ให้คนในเครื่องเห็น")).icon("lock").keys(""),
        MenuItem::new("i_admin", word(table, "menu.item.i_admin", "เปิดในฐานะผู้ดูแลเครื่อง")).icon("shield").keys(""),
        MenuItem::new("i_props", word(table, "menu.item.i_props", "คุณสมบัติ")).icon("settings").keys(""),
    ]
}

/// The menu "back" as designed.
pub fn menu_back() -> Vec<phai_surface::MenuItem> {
    menu_back_in(None)
}

/// The menu "back", in English when `english`.
pub fn menu_back_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_back_in(if english { words("en") } else { None })
}

/// The menu "back" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_back_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("b_paste", word(table, "menu.back.b_paste", "วาง")).icon("paste").keys("Ctrl+V"),
        MenuItem::new("b_new_folder", word(table, "menu.back.b_new_folder", "โฟลเดอร์ใหม่")).icon("folder").keys("Ctrl+Shift+N"),
        MenuItem::new("b_new_text", word(table, "menu.back.b_new_text", "เอกสารข้อความใหม่")).icon("file").keys(""),
        MenuItem::line(),
        MenuItem::new("b_refresh", word(table, "menu.back.b_refresh", "รีเฟรช")).icon("restart").keys("F5"),
        MenuItem::new("b_select_all", word(table, "menu.back.b_select_all", "เลือกทั้งหมด")).icon("").keys("Ctrl+A"),
        MenuItem::new("b_terminal", word(table, "menu.back.b_terminal", "เปิดในเทอร์มินัล")).icon("terminal").keys(""),
        MenuItem::new("b_admin", word(table, "menu.back.b_admin", "เปิดในฐานะผู้ดูแลเครื่อง")).icon("shield").keys(""),
        MenuItem::line(),
        MenuItem::new("b_props", word(table, "menu.back.b_props", "คุณสมบัติ")).icon("settings").keys(""),
    ]
}

/// The menu "columns" as designed.
pub fn menu_columns() -> Vec<phai_surface::MenuItem> {
    menu_columns_in(None)
}

/// The menu "columns", in English when `english`.
pub fn menu_columns_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_columns_in(if english { words("en") } else { None })
}

/// The menu "columns" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_columns_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("c_date", word(table, "menu.columns.c_date", "วันที่แก้ไข")).icon("").keys(""),
        MenuItem::new("c_kind", word(table, "menu.columns.c_kind", "ชนิด")).icon("").keys(""),
        MenuItem::new("c_size", word(table, "menu.columns.c_size", "ขนาด")).icon("").keys(""),
        MenuItem::new("c_made", word(table, "menu.columns.c_made", "วันที่สร้าง")).icon("").keys(""),
        MenuItem::new("c_owner", word(table, "menu.columns.c_owner", "เจ้าของ")).icon("").keys(""),
        MenuItem::new("c_rights", word(table, "menu.columns.c_rights", "สิทธิ์")).icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("c_default", word(table, "menu.columns.c_default", "คืนค่าเริ่มต้น")).icon("restart").keys(""),
    ]
}

/// The menu "trashed" as designed.
pub fn menu_trashed() -> Vec<phai_surface::MenuItem> {
    menu_trashed_in(None)
}

/// The menu "trashed", in English when `english`.
pub fn menu_trashed_for(english: bool) -> Vec<phai_surface::MenuItem> {
    menu_trashed_in(if english { words("en") } else { None })
}

/// The menu "trashed" in the language of `table` (`live.words`; none: the form's own words).
pub fn menu_trashed_in(table: Option<phai_surface::words::Table>) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    use phai_surface::words::word;
    let _ = table;
    vec![
        MenuItem::new("t_restore", word(table, "menu.trashed.t_restore", "กู้คืน")).icon("restore").keys(""),
        MenuItem::new("t_delete_forever", word(table, "menu.trashed.t_delete_forever", "ลบถาวร")).icon("delete").keys(""),
        MenuItem::line(),
        MenuItem::new("t_empty_trash", word(table, "menu.trashed.t_empty_trash", "ล้างถังขยะ")).icon("").keys(""),
    ]
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait FilesEvents {
    fn back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn forward(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn up(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn refresh(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn new_menu(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn cut(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn copy(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn paste(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn rename(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn share(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn delete(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sort_menu(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn view_menu(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn more_menu(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pane(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn as_list(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn as_icons(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: FilesEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "back" => events.back(c),
        "forward" => events.forward(c),
        "up" => events.up(c),
        "refresh" => events.refresh(c),
        "new_menu" => events.new_menu(c),
        "cut" => events.cut(c),
        "copy" => events.copy(c),
        "paste" => events.paste(c),
        "rename" => events.rename(c),
        "share" => events.share(c),
        "delete" => events.delete(c),
        "sort_menu" => events.sort_menu(c),
        "view_menu" => events.view_menu(c),
        "more_menu" => events.more_menu(c),
        "pane" => events.pane(c),
        "open" => events.open(c),
        "as_list" => events.as_list(c),
        "as_icons" => events.as_icons(c),
        _ => {}
    }
}
