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
        Control { kind: Kind::Panel, id: "g_net", text: "", bounds: [260, 112, 720, 114], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_users", text: "", bounds: [260, 112, 720, 76], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_time", text: "", bounds: [260, 112, 720, 76], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_kb", text: "", bounds: [260, 228, 720, 54], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_win", text: "", bounds: [260, 112, 720, 54], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_upd", text: "", bounds: [260, 112, 720, 76], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_look", text: "", bounds: [260, 136, 720, 54], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_fonts", text: "", bounds: [260, 228, 720, 54], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_often", text: "", bounds: [260, 272, 720, 206], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "person_pic", text: "", bounds: [22, 22, 40, 40], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person", text: "ผู้ใช้", bounds: [72, 20, 150, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person_sub", text: "เจ้าของเครื่อง", bounds: [72, 44, 150, 20], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "p_home", text: "หน้าแรก", bounds: [10, 84, 220, 38], anchor: 3, class: "nav tile tile-gray", image: "menu", font_size: 0, bold: false, on_click: "page_home" },
        Control { kind: Kind::Button, id: "p_system", text: "ระบบ", bounds: [10, 128, 220, 38], anchor: 3, class: "nav tile tile-slate", image: "memory", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Button, id: "p_network", text: "เครือข่าย", bounds: [10, 172, 220, 38], anchor: 3, class: "nav tile tile-blue", image: "network", font_size: 0, bold: false, on_click: "page_network" },
        Control { kind: Kind::Button, id: "p_look", text: "หน้าตา", bounds: [10, 216, 220, 38], anchor: 3, class: "nav tile tile-violet", image: "window", font_size: 0, bold: false, on_click: "page_look" },
        Control { kind: Kind::Button, id: "p_programs", text: "โปรแกรม", bounds: [10, 260, 220, 38], anchor: 3, class: "nav tile tile-green", image: "install", font_size: 0, bold: false, on_click: "page_programs" },
        Control { kind: Kind::Button, id: "p_users", text: "ผู้ใช้", bounds: [10, 304, 220, 38], anchor: 3, class: "nav tile tile-orange", image: "user", font_size: 0, bold: false, on_click: "page_users" },
        Control { kind: Kind::Button, id: "p_time", text: "เวลาและภาษา", bounds: [10, 348, 220, 38], anchor: 3, class: "nav tile tile-pink", image: "clock", font_size: 0, bold: false, on_click: "page_time" },
        Control { kind: Kind::Button, id: "p_windows", text: "โปรแกรม Windows", bounds: [10, 392, 220, 38], anchor: 3, class: "nav tile tile-teal", image: "office", font_size: 0, bold: false, on_click: "page_windows" },
        Control { kind: Kind::Button, id: "p_update", text: "อัปเดต", bounds: [10, 436, 220, 38], anchor: 3, class: "nav tile tile-indigo", image: "update", font_size: 0, bold: false, on_click: "page_update" },
        Control { kind: Kind::Button, id: "p_office", text: "ออฟฟิศ", bounds: [10, 480, 220, 38], anchor: 3, class: "nav tile tile-green", image: "share", font_size: 0, bold: false, on_click: "page_office" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [240, 10, 1, 620], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "search", text: "ค้นหาการตั้งค่า", bounds: [260, 14, 480, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "หน้าแรก", bounds: [260, 62, 700, 40], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line0", text: "", bounds: [314, 117, 650, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line1", text: "", bounds: [314, 155, 650, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line2", text: "", bounds: [314, 193, 650, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line3", text: "", bounds: [262, 178, 718, 28], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line4", text: "", bounds: [260, 252, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line5", text: "", bounds: [260, 286, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line6", text: "", bounds: [260, 320, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line7", text: "", bounds: [260, 354, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "wifi_power", text: "", bounds: [934, 240, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "wifi_power" },
        Control { kind: Kind::Button, id: "wifi_scan", text: "ค้นหาใหม่", bounds: [780, 236, 140, 34], anchor: 6, class: "flat", image: "search", font_size: 0, bold: false, on_click: "wifi_scan" },
        Control { kind: Kind::List, id: "wifi", text: "ไม่พบเครือข่าย Wi-Fi", bounds: [260, 276, 720, 284], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "wifi_pass", text: "รหัสผ่าน Wi-Fi", bounds: [260, 576, 250, 38], anchor: 9, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wifi_join", text: "เชื่อมต่อ", bounds: [518, 576, 140, 38], anchor: 9, class: "primary", image: "forward", font_size: 0, bold: false, on_click: "wifi_join" },
        Control { kind: Kind::Button, id: "wifi_leave", text: "ตัดการเชื่อมต่อ", bounds: [666, 576, 200, 38], anchor: 9, class: "", image: "close", font_size: 0, bold: false, on_click: "wifi_leave" },
        Control { kind: Kind::Button, id: "wifi_forget", text: "ลืม", bounds: [874, 576, 106, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "wifi_forget" },
        Control { kind: Kind::Panel, id: "machine_card", text: "", bounds: [260, 112, 720, 110], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "machine_pic", text: "", bounds: [284, 140, 48, 48], anchor: 3, class: "", image: "disk", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_name", text: "", bounds: [352, 132, 300, 30], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_model", text: "", bounds: [352, 164, 300, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_net", text: "", bounds: [680, 132, 280, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_update", text: "", bounds: [680, 164, 280, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_often", text: "ใช้บ่อย", bounds: [262, 246, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "go_programs", text: "โปรแกรมที่ติดตั้ง", bounds: [260, 280, 720, 44], anchor: 7, class: "flat", image: "install", font_size: 0, bold: false, on_click: "page_programs" },
        Control { kind: Kind::Button, id: "go_display", text: "ขนาดจอและหน้าต่าง", bounds: [260, 330, 720, 44], anchor: 7, class: "flat", image: "window", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Button, id: "go_users", text: "ผู้ใช้ของเครื่อง", bounds: [260, 380, 720, 44], anchor: 7, class: "flat", image: "user", font_size: 0, bold: false, on_click: "page_users" },
        Control { kind: Kind::Button, id: "go_power", text: "พลังงาน: ปิดเครื่อง เริ่มใหม่ ออกจากระบบ", bounds: [260, 430, 720, 44], anchor: 7, class: "flat", image: "power", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Label, id: "lbl_win", text: "หน้าต่างเปิดและปิด", bounds: [314, 149, 240, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "apps", text: "ไม่มีโปรแกรม", bounds: [260, 110, 720, 450], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "install_new", text: "ติดตั้งโปรแกรม", bounds: [260, 576, 180, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "uninstall", text: "ถอนโปรแกรม", bounds: [448, 576, 150, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "uninstall" },
        Control { kind: Kind::Edit, id: "new_name", text: "ชื่อใหม่", bounds: [606, 576, 230, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "rename", text: "เปลี่ยนชื่อ", bounds: [844, 576, 136, 38], anchor: 9, class: "", image: "edit", font_size: 0, bold: false, on_click: "rename" },
        Control { kind: Kind::Button, id: "open_users", text: "จัดการผู้ใช้ของเครื่อง", bounds: [260, 200, 260, 38], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "open_users" },
        Control { kind: Kind::Label, id: "lbl_kb", text: "แป้นพิมพ์ไทย", bounds: [314, 241, 200, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_switch", text: "สลับภาษา: กดปุ่ม ~ (ซ้ายของเลข 1) หรือคลิก ไทย/EN บนแถบเมนู", bounds: [262, 292, 718, 28], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_wine", text: "วาดบนจอของไผ่ (Wayland)", bounds: [314, 125, 400, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "wine_wayland", text: "", bounds: [920, 126, 46, 26], anchor: 3, class: "switch", image: "", font_size: 0, bold: false, on_click: "wine_wayland" },
        Control { kind: Kind::Button, id: "open_center", text: "ติดตั้งโปรแกรม Windows", bounds: [260, 220, 260, 38], anchor: 3, class: "", image: "install", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "open_update", text: "ดูอัปเดตในศูนย์โปรแกรม", bounds: [260, 200, 260, 38], anchor: 3, class: "primary", image: "update", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "defaults", text: "คืนค่าเริ่มต้น", bounds: [260, 576, 180, 38], anchor: 9, class: "", image: "restore", font_size: 0, bold: false, on_click: "defaults" },
        Control { kind: Kind::Label, id: "sec_display", text: "จอภาพ", bounds: [262, 110, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_display", text: "", bounds: [260, 134, 720, 112], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_res", text: "", bounds: [274, 148, 28, 28], anchor: 3, class: "tile tile-blue", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_size", text: "ความละเอียดและรีเฟรช", bounds: [314, 148, 260, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "screen", text: "ตามจอ", bounds: [600, 145, 200, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "screen_changed" },
        Control { kind: Kind::Combo, id: "refresh", text: "ตามจอ", bounds: [808, 145, 158, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "refresh_changed" },
        Control { kind: Kind::Panel, id: "l_display", text: "", bounds: [314, 189, 652, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_scale", text: "", bounds: [274, 204, 28, 28], anchor: 3, class: "tile tile-violet", image: "add", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_scale", text: "ขนาดการแสดงผล", bounds: [314, 204, 260, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "text_scale", text: "ตามจอ\n100%\n125%\n150%\n175%\n200%\n225%\n250%\n300%\n350%", bounds: [690, 201, 276, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "scale_changed" },
        Control { kind: Kind::Label, id: "sec_text", text: "ตัวอักษร", bounds: [262, 258, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_text", text: "", bounds: [260, 282, 720, 96], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_text", text: "", bounds: [274, 296, 28, 28], anchor: 3, class: "tile tile-teal", image: "edit", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_text", text: "ขนาดตัวอักษร", bounds: [314, 296, 180, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "text_now", text: "13 px", bounds: [500, 296, 90, 28], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "text_size", text: "", bounds: [620, 295, 346, 30], anchor: 3, class: "", image: "edit", font_size: 0, bold: false, on_click: "text_size_changed" },
        Control { kind: Kind::Label, id: "text_sample", text: "ตัวอย่าง: ภาษาไทย น้ำ ที่ ปิ่น ญุ่ง Aa 123", bounds: [314, 338, 640, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_sound", text: "เสียง", bounds: [262, 390, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_sound", text: "", bounds: [260, 414, 720, 112], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_vol", text: "", bounds: [274, 428, 28, 28], anchor: 3, class: "tile tile-pink", image: "sound", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_sound", text: "ระดับเสียง", bounds: [314, 428, 200, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "volume", text: "", bounds: [620, 427, 346, 30], anchor: 3, class: "", image: "sound-1", font_size: 0, bold: false, on_click: "volume_changed" },
        Control { kind: Kind::Panel, id: "l_sound", text: "", bounds: [314, 469, 652, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_mute", text: "", bounds: [274, 484, 28, 28], anchor: 3, class: "tile tile-gray", image: "mute", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_mute", text: "ปิดเสียง", bounds: [314, 484, 200, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "mute", text: "", bounds: [920, 485, 46, 26], anchor: 3, class: "switch", image: "", font_size: 0, bold: false, on_click: "sound_mute" },
        Control { kind: Kind::Label, id: "lbl_power", text: "พลังงาน", bounds: [262, 540, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "restart", text: "เริ่มเครื่องใหม่", bounds: [260, 566, 190, 38], anchor: 3, class: "", image: "restart", font_size: 0, bold: false, on_click: "restart" },
        Control { kind: Kind::Button, id: "shutdown", text: "ปิดเครื่อง", bounds: [460, 566, 160, 38], anchor: 3, class: "", image: "power", font_size: 0, bold: false, on_click: "shutdown" },
        Control { kind: Kind::Button, id: "logout", text: "ออกจากระบบ", bounds: [630, 566, 190, 38], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "logout" },
        Control { kind: Kind::Picture, id: "t_n0", text: "", bounds: [274, 120, 22, 22], anchor: 3, class: "tile tile-blue", image: "wifi", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_n1", text: "", bounds: [274, 158, 22, 22], anchor: 3, class: "tile tile-teal", image: "network", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_n2", text: "", bounds: [274, 196, 22, 22], anchor: 3, class: "tile tile-indigo", image: "web", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_wifi", text: "Wi-Fi", bounds: [262, 244, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_u0", text: "", bounds: [274, 120, 22, 22], anchor: 3, class: "tile tile-orange", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_u1", text: "", bounds: [274, 158, 22, 22], anchor: 3, class: "tile tile-gray", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_t0", text: "", bounds: [274, 120, 22, 22], anchor: 3, class: "tile tile-pink", image: "clock", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_t1", text: "", bounds: [274, 158, 22, 22], anchor: 3, class: "tile tile-teal", image: "lang-th", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_kb", text: "แป้นพิมพ์", bounds: [262, 204, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_kb", text: "", bounds: [274, 244, 22, 22], anchor: 3, class: "tile tile-violet", image: "lang-th", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "kb_layout", text: "เกษมณี\nปัตตะโชติ", bounds: [700, 238, 266, 34], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "layout_changed" },
        Control { kind: Kind::Picture, id: "t_w", text: "", bounds: [274, 128, 22, 22], anchor: 3, class: "tile tile-teal", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_up0", text: "", bounds: [274, 120, 22, 22], anchor: 3, class: "tile tile-green", image: "update", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_up1", text: "", bounds: [274, 158, 22, 22], anchor: 3, class: "tile tile-gray", image: "ok", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_look", text: "หน้าต่าง", bounds: [262, 112, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_look", text: "", bounds: [274, 152, 22, 22], anchor: 3, class: "tile tile-violet", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_fonts", text: "ฟอนต์", bounds: [262, 204, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_fonts", text: "", bounds: [274, 244, 22, 22], anchor: 3, class: "tile tile-teal", image: "font", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_fonts", text: "ดูตัวอย่าง ติดตั้ง และเอาฟอนต์ออก", bounds: [314, 241, 340, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open_fonts", text: "เปิดฟอนต์", bounds: [818, 236, 148, 38], anchor: 3, class: "", image: "font", font_size: 0, bold: false, on_click: "open_fonts" },
        Control { kind: Kind::Combo, id: "win_anim", text: "ค่อยๆ จาง\nไหลเข้า dock", bounds: [666, 146, 300, 34], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "windows_anim" },
        Control { kind: Kind::Panel, id: "g_off", text: "", bounds: [260, 112, 720, 76], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_o0", text: "", bounds: [274, 120, 22, 22], anchor: 3, class: "tile tile-green", image: "share", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_o1", text: "", bounds: [274, 158, 22, 22], anchor: 3, class: "tile tile-blue", image: "network", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_find", text: "เซิร์ฟเวอร์ในเครือข่ายนี้", bounds: [262, 208, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "office_find", text: "ค้นหาใหม่", bounds: [780, 200, 140, 34], anchor: 6, class: "flat", image: "search", font_size: 0, bold: false, on_click: "office_find" },
        Control { kind: Kind::List, id: "servers", text: "ยังไม่พบเซิร์ฟเวอร์ในเครือข่ายนี้", bounds: [260, 240, 720, 246], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "office_addr", text: "หรือพิมพ์ที่อยู่เซิร์ฟเวอร์", bounds: [260, 500, 300, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "office_pin", text: "PIN 6 หลัก", bounds: [568, 500, 160, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "office_join", text: "เข้าร่วม", bounds: [736, 500, 140, 38], anchor: 9, class: "primary", image: "forward", font_size: 0, bold: false, on_click: "office_join" },
        Control { kind: Kind::Button, id: "office_leave", text: "ออกจากออฟฟิศ", bounds: [260, 208, 200, 38], anchor: 3, class: "", image: "close", font_size: 0, bold: false, on_click: "office_leave" },
        Control { kind: Kind::Label, id: "office_note", text: "", bounds: [260, 552, 720, 28], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("apps.Text", "No programs"),
    ("defaults.Text", "Restore defaults"),
    ("form.Title", "Control Panel"),
    ("go_display.Text", "Screen and window size"),
    ("go_power.Text", "Power: shut down, restart, sign out"),
    ("go_programs.Text", "Installed programs"),
    ("go_users.Text", "Users of this computer"),
    ("install_new.Text", "Install a program"),
    ("kb_layout.Text", "Kedmanee\nPattachote"),
    ("lbl_fonts.Text", "See, install and remove fonts"),
    ("lbl_kb.Text", "Thai keyboard"),
    ("lbl_mute.Text", "Mute"),
    ("lbl_often.Text", "Often used"),
    ("lbl_power.Text", "Power"),
    ("lbl_scale.Text", "Scale"),
    ("lbl_size.Text", "Resolution and refresh rate"),
    ("lbl_sound.Text", "Volume"),
    ("lbl_switch.Text", "Switch language: press ~ (left of 1) or click ไทย/EN on the menu bar"),
    ("lbl_text.Text", "Text size"),
    ("lbl_win.Text", "Windows opening and closing"),
    ("lbl_wine.Text", "Drawn on Phai's screen (Wayland)"),
    ("logout.Text", "Sign out"),
    ("new_name.Text", "New name"),
    ("office_addr.Text", "Or type the server's address"),
    ("office_find.Text", "Search again"),
    ("office_join.Text", "Join"),
    ("office_leave.Text", "Leave the office"),
    ("office_pin.Text", "6-digit PIN"),
    ("open_center.Text", "Install Windows programs"),
    ("open_fonts.Text", "Open Fonts"),
    ("open_update.Text", "See updates in the Program Center"),
    ("open_users.Text", "Manage this computer's users"),
    ("p_home.Text", "Home"),
    ("p_look.Text", "Appearance"),
    ("p_network.Text", "Network"),
    ("p_office.Text", "Office"),
    ("p_programs.Text", "Programs"),
    ("p_system.Text", "System"),
    ("p_time.Text", "Time and language"),
    ("p_update.Text", "Updates"),
    ("p_users.Text", "Users"),
    ("p_windows.Text", "Windows programs"),
    ("person.Text", "User"),
    ("person_sub.Text", "Owner of this computer"),
    ("refresh.Text", "Fit to screen"),
    ("rename.Text", "Rename"),
    ("restart.Text", "Restart"),
    ("screen.Text", "Fit to screen"),
    ("search.Text", "Search settings"),
    ("sec_display.Text", "Display"),
    ("sec_find.Text", "Servers on this network"),
    ("sec_fonts.Text", "Fonts"),
    ("sec_kb.Text", "Keyboard"),
    ("sec_look.Text", "Windows"),
    ("sec_sound.Text", "Sound"),
    ("sec_text.Text", "Text"),
    ("sec_wifi.Text", "Wi-Fi"),
    ("servers.Text", "No server found on this network yet"),
    ("shutdown.Text", "Shut down"),
    ("text_now.Text", "13 px"),
    ("text_sample.Text", "Sample: ภาษาไทย น้ำ ที่ ปิ่น ญุ่ง Aa 123"),
    ("text_scale.Text", "Fit to screen\n100%\n125%\n150%\n175%\n200%\n225%\n250%\n300%\n350%"),
    ("title.Text", "Home"),
    ("uninstall.Text", "Uninstall"),
    ("wifi.Text", "No Wi-Fi networks found"),
    ("wifi_forget.Text", "Forget"),
    ("wifi_join.Text", "Connect"),
    ("wifi_leave.Text", "Disconnect"),
    ("wifi_pass.Text", "Wi-Fi password"),
    ("wifi_scan.Text", "Scan again"),
    ("win_anim.Text", "Fade\nFlow into the dock"),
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
pub const OWN_CSS: &str = "";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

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
    fn page_office(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wifi_power(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wifi_scan(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wifi_join(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wifi_leave(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wifi_forget(&mut self, sender: &Control) {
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
    fn wine_wayland(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn defaults(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn screen_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn refresh_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn scale_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn text_size_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn volume_changed(&mut self, sender: &Control) {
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
    fn layout_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_fonts(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn windows_anim(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn office_find(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn office_join(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn office_leave(&mut self, sender: &Control) {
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
        "page_office" => events.page_office(c),
        "wifi_power" => events.wifi_power(c),
        "wifi_scan" => events.wifi_scan(c),
        "wifi_join" => events.wifi_join(c),
        "wifi_leave" => events.wifi_leave(c),
        "wifi_forget" => events.wifi_forget(c),
        "install_new" => events.install_new(c),
        "uninstall" => events.uninstall(c),
        "rename" => events.rename(c),
        "open_users" => events.open_users(c),
        "wine_wayland" => events.wine_wayland(c),
        "defaults" => events.defaults(c),
        "screen_changed" => events.screen_changed(c),
        "refresh_changed" => events.refresh_changed(c),
        "scale_changed" => events.scale_changed(c),
        "text_size_changed" => events.text_size_changed(c),
        "volume_changed" => events.volume_changed(c),
        "sound_mute" => events.sound_mute(c),
        "restart" => events.restart(c),
        "shutdown" => events.shutdown(c),
        "logout" => events.logout(c),
        "layout_changed" => events.layout_changed(c),
        "open_fonts" => events.open_fonts(c),
        "windows_anim" => events.windows_anim(c),
        "office_find" => events.office_find(c),
        "office_join" => events.office_join(c),
        "office_leave" => events.office_leave(c),
        _ => {}
    }
}
