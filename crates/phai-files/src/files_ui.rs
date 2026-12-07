// Made by Phai Studio from files.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Files",
    title: "ไฟล์",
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

/// The controls' words in English, by id: `live.english = Some(ENGLISH)` shows the form in English.
pub static ENGLISH: &[(&str, &str)] = &[
];

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "#pane_name { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// A menu by its name (`file` for `menu_file`), for a menu bar's titles (a panel of class `menubar`).
pub fn menu_named(name: &str, english: bool) -> Option<Vec<phai_surface::MenuItem>> {
    let _ = english;
    match name {
        "new" => Some(menu_new_for(english)),
        "view" => Some(menu_view_for(english)),
        "sort" => Some(menu_sort_for(english)),
        "more" => Some(menu_more_for(english)),
        "item" => Some(menu_item_for(english)),
        "back" => Some(menu_back_for(english)),
        "trashed" => Some(menu_trashed_for(english)),
        _ => None,
    }
}

/// The menu "new" as designed.
pub fn menu_new() -> Vec<phai_surface::MenuItem> {
    menu_new_for(false)
}

/// The menu "new", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_new_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("new_folder", "โฟลเดอร์").icon("folder").keys("Ctrl+Shift+N"),
        MenuItem::new("new_text", "เอกสารข้อความ").icon("file").keys(""),
    ]
}

/// The menu "view" as designed.
pub fn menu_view() -> Vec<phai_surface::MenuItem> {
    menu_view_for(false)
}

/// The menu "view", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_view_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("v_xl", "ไอคอนใหญ่พิเศษ").icon("grid").keys("Ctrl+Shift+1"),
        MenuItem::new("v_l", "ไอคอนใหญ่").icon("grid").keys("Ctrl+Shift+2"),
        MenuItem::new("v_m", "ไอคอนกลาง").icon("grid").keys("Ctrl+Shift+3"),
        MenuItem::new("v_s", "ไอคอนเล็ก").icon("grid").keys("Ctrl+Shift+4"),
        MenuItem::new("v_list", "รายการ").icon("list").keys("Ctrl+Shift+5"),
        MenuItem::new("v_details", "รายละเอียด").icon("list").keys("Ctrl+Shift+6"),
        MenuItem::new("v_tiles", "ไทล์").icon("view").keys("Ctrl+Shift+7"),
        MenuItem::new("v_content", "เนื้อหา").icon("view").keys("Ctrl+Shift+8"),
        MenuItem::line(),
        MenuItem::new("pane", "บานรายละเอียด").icon("pane").keys(""),
        MenuItem::line(),
        MenuItem::new("show_hidden", "แสดงไฟล์ที่ซ่อน").icon("").keys("Ctrl+H"),
    ]
}

/// The menu "sort" as designed.
pub fn menu_sort() -> Vec<phai_surface::MenuItem> {
    menu_sort_for(false)
}

/// The menu "sort", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_sort_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("s_name", "ชื่อ").icon("").keys(""),
        MenuItem::new("s_date", "วันที่แก้ไข").icon("").keys(""),
        MenuItem::new("s_kind", "ชนิด").icon("").keys(""),
        MenuItem::new("s_size", "ขนาด").icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("s_up", "น้อยไปมาก").icon("").keys(""),
        MenuItem::new("s_down", "มากไปน้อย").icon("").keys(""),
    ]
}

/// The menu "more" as designed.
pub fn menu_more() -> Vec<phai_surface::MenuItem> {
    menu_more_for(false)
}

/// The menu "more", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_more_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("undo", "เลิกทำ").icon("back").keys("Ctrl+Z"),
        MenuItem::line(),
        MenuItem::new("pin", "ปักหมุดไว้ด้านข้าง").icon("pin").keys(""),
        MenuItem::line(),
        MenuItem::new("select_all", "เลือกทั้งหมด").icon("").keys("Ctrl+A"),
        MenuItem::new("select_none", "ไม่เลือก").icon("").keys(""),
        MenuItem::new("invert", "กลับการเลือก").icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("terminal", "เปิดในเทอร์มินัล").icon("terminal").keys(""),
        MenuItem::new("empty_trash", "ล้างถังขยะ").icon("delete").keys(""),
        MenuItem::line(),
        MenuItem::new("props", "คุณสมบัติ").icon("edit").keys(""),
        MenuItem::new("options", "ตัวเลือก").icon("settings").keys(""),
    ]
}

/// The menu "item" as designed.
pub fn menu_item() -> Vec<phai_surface::MenuItem> {
    menu_item_for(false)
}

/// The menu "item", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_item_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("i_open", "เปิด").icon("").keys("Enter"),
        MenuItem::new("i_open_tab", "เปิดในแท็บใหม่").icon("").keys(""),
        MenuItem::line(),
        MenuItem::new("i_cut", "ตัด").icon("cut").keys("Ctrl+X"),
        MenuItem::new("i_copy", "คัดลอก").icon("copy").keys("Ctrl+C"),
        MenuItem::new("i_paste", "วาง").icon("paste").keys("Ctrl+V"),
        MenuItem::new("i_rename", "เปลี่ยนชื่อ").icon("rename").keys("F2"),
        MenuItem::new("i_delete", "ลบ").icon("delete").keys("Delete"),
        MenuItem::line(),
        MenuItem::new("i_pin", "ปักหมุด").icon("pin").keys(""),
        MenuItem::new("i_share", "แชร์โฟลเดอร์นี้").icon("share").keys(""),
        MenuItem::new("i_admin", "เปิดในฐานะผู้ดูแลเครื่อง").icon("key").keys(""),
        MenuItem::new("i_props", "คุณสมบัติ").icon("settings").keys(""),
    ]
}

/// The menu "back" as designed.
pub fn menu_back() -> Vec<phai_surface::MenuItem> {
    menu_back_for(false)
}

/// The menu "back", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_back_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("b_paste", "วาง").icon("paste").keys("Ctrl+V"),
        MenuItem::new("b_new_folder", "โฟลเดอร์ใหม่").icon("folder").keys("Ctrl+Shift+N"),
        MenuItem::new("b_new_text", "เอกสารข้อความใหม่").icon("file").keys(""),
        MenuItem::line(),
        MenuItem::new("b_refresh", "รีเฟรช").icon("restart").keys("F5"),
        MenuItem::new("b_select_all", "เลือกทั้งหมด").icon("").keys("Ctrl+A"),
        MenuItem::new("b_terminal", "เปิดในเทอร์มินัล").icon("terminal").keys(""),
        MenuItem::new("b_admin", "เปิดในฐานะผู้ดูแลเครื่อง").icon("key").keys(""),
        MenuItem::line(),
        MenuItem::new("b_props", "คุณสมบัติ").icon("settings").keys(""),
    ]
}

/// The menu "trashed" as designed.
pub fn menu_trashed() -> Vec<phai_surface::MenuItem> {
    menu_trashed_for(false)
}

/// The menu "trashed", its words in English when `english` (each item's label_en; none: its Thai).
pub fn menu_trashed_for(english: bool) -> Vec<phai_surface::MenuItem> {
    use phai_surface::MenuItem;
    let _ = english;
    vec![
        MenuItem::new("t_restore", "กู้คืน").icon("restore").keys(""),
        MenuItem::new("t_delete_forever", "ลบถาวร").icon("delete").keys(""),
        MenuItem::line(),
        MenuItem::new("t_empty_trash", "ล้างถังขยะ").icon("").keys(""),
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
