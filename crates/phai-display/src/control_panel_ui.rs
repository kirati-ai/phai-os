// Made by Phai Studio from control_panel.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "ControlPanel",
    title: "แผงควบคุม",
    size: [1000, 640],
    controls: &[
        Control { kind: Kind::Picture, id: "person_pic", text: "", bounds: [22, 22, 40, 40], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person", text: "ผู้ใช้", bounds: [72, 20, 150, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person_sub", text: "เจ้าของเครื่อง", bounds: [72, 44, 150, 20], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "p_home", text: "หน้าแรก", bounds: [10, 84, 220, 38], anchor: 3, class: "nav", image: "menu", font_size: 0, bold: false, on_click: "page_home" },
        Control { kind: Kind::Button, id: "p_system", text: "ระบบ", bounds: [10, 128, 220, 38], anchor: 3, class: "nav", image: "memory", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Button, id: "p_network", text: "เครือข่าย", bounds: [10, 172, 220, 38], anchor: 3, class: "nav", image: "network", font_size: 0, bold: false, on_click: "page_network" },
        Control { kind: Kind::Button, id: "p_look", text: "หน้าตา", bounds: [10, 216, 220, 38], anchor: 3, class: "nav", image: "window", font_size: 0, bold: false, on_click: "page_look" },
        Control { kind: Kind::Button, id: "p_programs", text: "โปรแกรม", bounds: [10, 260, 220, 38], anchor: 3, class: "nav", image: "install", font_size: 0, bold: false, on_click: "page_programs" },
        Control { kind: Kind::Button, id: "p_users", text: "ผู้ใช้", bounds: [10, 304, 220, 38], anchor: 3, class: "nav", image: "user", font_size: 0, bold: false, on_click: "page_users" },
        Control { kind: Kind::Button, id: "p_time", text: "เวลาและภาษา", bounds: [10, 348, 220, 38], anchor: 3, class: "nav", image: "clock", font_size: 0, bold: false, on_click: "page_time" },
        Control { kind: Kind::Button, id: "p_windows", text: "โปรแกรม Windows", bounds: [10, 392, 220, 38], anchor: 3, class: "nav", image: "office", font_size: 0, bold: false, on_click: "page_windows" },
        Control { kind: Kind::Button, id: "p_update", text: "อัปเดต", bounds: [10, 436, 220, 38], anchor: 3, class: "nav", image: "update", font_size: 0, bold: false, on_click: "page_update" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [240, 10, 1, 620], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "search", text: "ค้นหาการตั้งค่า", bounds: [260, 14, 480, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "หน้าแรก", bounds: [260, 62, 700, 40], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line0", text: "", bounds: [260, 116, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line1", text: "", bounds: [260, 150, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line2", text: "", bounds: [260, 184, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line3", text: "", bounds: [260, 218, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line4", text: "", bounds: [260, 252, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line5", text: "", bounds: [260, 286, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line6", text: "", bounds: [260, 320, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line7", text: "", bounds: [260, 354, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "machine_card", text: "", bounds: [260, 112, 720, 110], anchor: 7, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "machine_pic", text: "", bounds: [284, 140, 48, 48], anchor: 3, class: "", image: "disk", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_name", text: "", bounds: [352, 132, 300, 30], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_model", text: "", bounds: [352, 164, 300, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_net", text: "", bounds: [680, 132, 280, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_update", text: "", bounds: [680, 164, 280, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_often", text: "ใช้บ่อย", bounds: [260, 244, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "go_programs", text: "โปรแกรมที่ติดตั้ง", bounds: [260, 280, 720, 44], anchor: 7, class: "flat", image: "install", font_size: 0, bold: false, on_click: "page_programs" },
        Control { kind: Kind::Button, id: "go_display", text: "ขนาดจอและหน้าต่าง", bounds: [260, 330, 720, 44], anchor: 7, class: "flat", image: "window", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Button, id: "go_users", text: "ผู้ใช้ของเครื่อง", bounds: [260, 380, 720, 44], anchor: 7, class: "flat", image: "user", font_size: 0, bold: false, on_click: "page_users" },
        Control { kind: Kind::Button, id: "go_power", text: "พลังงาน: ปิดเครื่อง เริ่มใหม่ ออกจากระบบ", bounds: [260, 430, 720, 44], anchor: 7, class: "flat", image: "power", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Label, id: "lbl_size", text: "ขนาดจอ", bounds: [260, 120, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "size1280", text: "1280×800", bounds: [440, 114, 120, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "size_1280" },
        Control { kind: Kind::Button, id: "size1600", text: "1600×900", bounds: [568, 114, 120, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "size_1600" },
        Control { kind: Kind::Button, id: "size1920", text: "1920×1080", bounds: [696, 114, 120, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "size_1920" },
        Control { kind: Kind::Button, id: "size_auto", text: "ตามจอ", bounds: [824, 114, 120, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "size_auto" },
        Control { kind: Kind::Label, id: "lbl_scale", text: "ขนาดตัวอักษร", bounds: [260, 176, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "scale100", text: "100%", bounds: [440, 170, 100, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "scale_100" },
        Control { kind: Kind::Button, id: "scale125", text: "125%", bounds: [548, 170, 100, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "scale_125" },
        Control { kind: Kind::Button, id: "scale150", text: "150%", bounds: [656, 170, 100, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "scale_150" },
        Control { kind: Kind::Button, id: "scale200", text: "200%", bounds: [764, 170, 100, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "scale_200" },
        Control { kind: Kind::Button, id: "scale_auto", text: "ตามจอ", bounds: [872, 170, 100, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "scale_auto" },
        Control { kind: Kind::Label, id: "lbl_sound", text: "เสียง", bounds: [260, 232, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "softer", text: "เบาลง", bounds: [440, 226, 120, 36], anchor: 3, class: "", image: "sound-1", font_size: 0, bold: false, on_click: "sound_softer" },
        Control { kind: Kind::Button, id: "louder", text: "ดังขึ้น", bounds: [568, 226, 120, 36], anchor: 3, class: "", image: "sound-3", font_size: 0, bold: false, on_click: "sound_louder" },
        Control { kind: Kind::Button, id: "mute", text: "ปิดเสียง", bounds: [696, 226, 120, 36], anchor: 3, class: "", image: "mute", font_size: 0, bold: false, on_click: "sound_mute" },
        Control { kind: Kind::Label, id: "lbl_power", text: "พลังงาน", bounds: [260, 288, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "restart", text: "เริ่มเครื่องใหม่", bounds: [440, 282, 160, 36], anchor: 3, class: "", image: "restart", font_size: 0, bold: false, on_click: "restart" },
        Control { kind: Kind::Button, id: "shutdown", text: "ปิดเครื่อง", bounds: [608, 282, 140, 36], anchor: 3, class: "", image: "power", font_size: 0, bold: false, on_click: "shutdown" },
        Control { kind: Kind::Button, id: "logout", text: "ออกจากระบบ", bounds: [756, 282, 160, 36], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "logout" },
        Control { kind: Kind::Label, id: "lbl_win", text: "หน้าต่างเปิดปิด", bounds: [260, 120, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "fade", text: "ค่อยๆ จาง", bounds: [440, 114, 150, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "windows_fade" },
        Control { kind: Kind::Button, id: "pour", text: "ไหลเข้า dock", bounds: [598, 114, 150, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "windows_pour" },
        Control { kind: Kind::List, id: "apps", text: "ไม่มีโปรแกรม", bounds: [260, 110, 720, 450], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "install_new", text: "ติดตั้งโปรแกรม", bounds: [260, 576, 180, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "uninstall", text: "ถอนโปรแกรม", bounds: [448, 576, 150, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "uninstall" },
        Control { kind: Kind::Edit, id: "new_name", text: "ชื่อใหม่", bounds: [606, 576, 230, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "rename", text: "เปลี่ยนชื่อ", bounds: [844, 576, 136, 38], anchor: 9, class: "", image: "edit", font_size: 0, bold: false, on_click: "rename" },
        Control { kind: Kind::Button, id: "open_users", text: "จัดการผู้ใช้ของเครื่อง", bounds: [260, 200, 260, 38], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "open_users" },
        Control { kind: Kind::Label, id: "lbl_kb", text: "แป้นพิมพ์ภาษาไทย", bounds: [260, 194, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "kedmanee", text: "เกษมณี", bounds: [440, 188, 140, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "layout_kedmanee" },
        Control { kind: Kind::Button, id: "pattachote", text: "ปัตตะโชติ", bounds: [588, 188, 140, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "layout_pattachote" },
        Control { kind: Kind::Label, id: "lbl_switch", text: "สลับภาษา: กดปุ่ม ~ (ซ้ายของเลข 1) หรือคลิก ไทย/EN บนแถบเมนู", bounds: [260, 240, 720, 28], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_wine", text: "วาดบนจอของไผ่", bounds: [260, 120, 170, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wine_wayland", text: "เปิดอยู่", bounds: [440, 114, 150, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "wine_wayland" },
        Control { kind: Kind::Button, id: "open_center", text: "ติดตั้งโปรแกรม Windows", bounds: [260, 260, 260, 38], anchor: 3, class: "", image: "install", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "open_update", text: "ดูอัปเดตในศูนย์โปรแกรม", bounds: [260, 200, 260, 38], anchor: 3, class: "primary", image: "update", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "defaults", text: "คืนค่าเริ่มต้น", bounds: [260, 576, 180, 38], anchor: 9, class: "", image: "restore", font_size: 0, bold: false, on_click: "defaults" },
    ],
};

/// The controls' words in English, by id: `live.english = Some(ENGLISH)` shows the form in English.
pub static ENGLISH: &[(&str, &str)] = &[
];

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait ControlPanelEvents {
    fn page_home(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_system(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_network(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_look(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_programs(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_users(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_time(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_windows(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_update(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn size_1280(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn size_1600(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn size_1920(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn size_auto(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn scale_100(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn scale_125(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn scale_150(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn scale_200(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn scale_auto(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_softer(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_louder(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_mute(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn restart(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn shutdown(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn logout(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn windows_fade(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn windows_pour(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn install_new(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn uninstall(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn rename(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_users(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn layout_kedmanee(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn layout_pattachote(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wine_wayland(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn defaults(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ControlPanelEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page_home" => events.page_home(c),
        "page_system" => events.page_system(c),
        "page_network" => events.page_network(c),
        "page_look" => events.page_look(c),
        "page_programs" => events.page_programs(c),
        "page_users" => events.page_users(c),
        "page_time" => events.page_time(c),
        "page_windows" => events.page_windows(c),
        "page_update" => events.page_update(c),
        "size_1280" => events.size_1280(c),
        "size_1600" => events.size_1600(c),
        "size_1920" => events.size_1920(c),
        "size_auto" => events.size_auto(c),
        "scale_100" => events.scale_100(c),
        "scale_125" => events.scale_125(c),
        "scale_150" => events.scale_150(c),
        "scale_200" => events.scale_200(c),
        "scale_auto" => events.scale_auto(c),
        "sound_softer" => events.sound_softer(c),
        "sound_louder" => events.sound_louder(c),
        "sound_mute" => events.sound_mute(c),
        "restart" => events.restart(c),
        "shutdown" => events.shutdown(c),
        "logout" => events.logout(c),
        "windows_fade" => events.windows_fade(c),
        "windows_pour" => events.windows_pour(c),
        "install_new" => events.install_new(c),
        "uninstall" => events.uninstall(c),
        "rename" => events.rename(c),
        "open_users" => events.open_users(c),
        "layout_kedmanee" => events.layout_kedmanee(c),
        "layout_pattachote" => events.layout_pattachote(c),
        "wine_wayland" => events.wine_wayland(c),
        "defaults" => events.defaults(c),
        _ => {}
    }
}
