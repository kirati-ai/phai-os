// Made by Phai Studio from control_panel.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "ControlPanel",
    title: "ตั้งค่าไผ่ · Phai Settings",
    size: [1000, 640],
    controls: &[
        Control { kind: Kind::Panel, id: "g_net", text: "", bounds: [260, 64, 720, 114], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_users", text: "", bounds: [260, 64, 720, 76], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_time", text: "", bounds: [260, 64, 720, 76], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_kb", text: "", bounds: [260, 180, 720, 54], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_win", text: "", bounds: [260, 64, 720, 54], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_upd", text: "", bounds: [260, 64, 720, 114], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_look", text: "", bounds: [260, 310, 720, 240], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_fonts", text: "", bounds: [260, 562, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_lkb", text: "", bounds: [260, 252, 720, 270], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_lkc", text: "", bounds: [260, 64, 720, 216], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "person_pic", text: "", bounds: [22, 22, 40, 40], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person", text: "ผู้ใช้", bounds: [72, 20, 150, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "person_sub", text: "เจ้าของเครื่อง", bounds: [72, 44, 150, 20], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "p_home", text: "หน้าแรก", bounds: [10, 122, 220, 36], anchor: 3, class: "nav tile tile-gray", image: "menu", font_size: 0, bold: false, on_click: "page_home" },
        Control { kind: Kind::Button, id: "p_system", text: "ระบบ", bounds: [10, 164, 220, 36], anchor: 3, class: "nav tile tile-slate", image: "memory", font_size: 0, bold: false, on_click: "page_system" },
        Control { kind: Kind::Button, id: "p_devices", text: "บลูทูธและอุปกรณ์", bounds: [10, 206, 220, 36], anchor: 3, class: "nav tile tile-blue", image: "bluetooth", font_size: 0, bold: false, on_click: "page_devices" },
        Control { kind: Kind::Button, id: "p_network", text: "เครือข่ายและอินเทอร์เน็ต", bounds: [10, 248, 220, 36], anchor: 3, class: "nav tile tile-blue", image: "network", font_size: 0, bold: false, on_click: "page_network" },
        Control { kind: Kind::Button, id: "p_look", text: "ปรับแต่ง", bounds: [10, 290, 220, 36], anchor: 3, class: "nav tile tile-violet", image: "window", font_size: 0, bold: false, on_click: "page_look" },
        Control { kind: Kind::Button, id: "p_programs", text: "โปรแกรม", bounds: [10, 332, 220, 36], anchor: 3, class: "nav tile tile-green", image: "install", font_size: 0, bold: false, on_click: "page_programs" },
        Control { kind: Kind::Button, id: "p_users", text: "บัญชีและความปลอดภัย", bounds: [10, 374, 220, 36], anchor: 3, class: "nav tile tile-orange", image: "user", font_size: 0, bold: false, on_click: "page_users" },
        Control { kind: Kind::Button, id: "p_time", text: "เวลาและภาษา", bounds: [10, 416, 220, 36], anchor: 3, class: "nav tile tile-pink", image: "clock", font_size: 0, bold: false, on_click: "page_time" },
        Control { kind: Kind::Button, id: "p_update", text: "อัปเดตไผ่", bounds: [10, 458, 220, 36], anchor: 3, class: "nav tile tile-indigo", image: "update", font_size: 0, bold: false, on_click: "page_update" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [240, 10, 1, 620], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "search", text: "ค้นหาการตั้งค่า", bounds: [10, 76, 220, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "หน้าแรก", bounds: [260, 14, 540, 40], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line0", text: "", bounds: [314, 69, 650, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line1", text: "", bounds: [314, 107, 650, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line2", text: "", bounds: [314, 145, 650, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line3", text: "", bounds: [262, 130, 718, 28], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line4", text: "", bounds: [260, 204, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line5", text: "", bounds: [260, 238, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line6", text: "", bounds: [260, 272, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "line7", text: "", bounds: [260, 306, 720, 28], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "wifi_power", text: "", bounds: [934, 192, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "wifi_power" },
        Control { kind: Kind::Button, id: "wifi_scan", text: "ค้นหาใหม่", bounds: [780, 188, 140, 34], anchor: 6, class: "flat", image: "search", font_size: 0, bold: false, on_click: "wifi_scan" },
        Control { kind: Kind::List, id: "wifi", text: "ไม่พบเครือข่าย Wi-Fi", bounds: [260, 276, 720, 284], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "wifi_pass", text: "รหัสผ่าน Wi-Fi", bounds: [260, 576, 250, 38], anchor: 9, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "wifi_join", text: "เชื่อมต่อ", bounds: [518, 576, 140, 38], anchor: 9, class: "primary", image: "forward", font_size: 0, bold: false, on_click: "wifi_join" },
        Control { kind: Kind::Button, id: "wifi_leave", text: "ตัดการเชื่อมต่อ", bounds: [666, 576, 200, 38], anchor: 9, class: "", image: "close", font_size: 0, bold: false, on_click: "wifi_leave" },
        Control { kind: Kind::Button, id: "wifi_forget", text: "ลืม", bounds: [874, 576, 106, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "wifi_forget" },
        Control { kind: Kind::Panel, id: "machine_card", text: "", bounds: [260, 64, 720, 112], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "machine_wall", text: "", bounds: [276, 76, 140, 88], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "machine_rename", text: "เปลี่ยนชื่อ", bounds: [432, 136, 130, 30], anchor: 3, class: "flat", image: "rename", font_size: 0, bold: false, on_click: "machine_rename" },
        Control { kind: Kind::Edit, id: "machine_newname", text: "ชื่อใหม่ของเครื่อง", bounds: [580, 134, 220, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "machine_rename_ok", text: "เปลี่ยน", bounds: [808, 134, 80, 34], anchor: 6, class: "primary", image: "", font_size: 0, bold: false, on_click: "machine_rename_ok" },
        Control { kind: Kind::Button, id: "machine_rename_no", text: "ยกเลิก", bounds: [894, 134, 76, 34], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "machine_rename" },
        Control { kind: Kind::Label, id: "machine_note", text: "", bounds: [262, 180, 718, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_name", text: "", bounds: [432, 78, 400, 30], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machine_model", text: "", bounds: [432, 108, 520, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_often", text: "ใช้บ่อย", bounds: [262, 264, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "c_often0", text: "", bounds: [260, 290, 356, 58], anchor: 3, class: "group share-0-0-30-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "c_often1", text: "", bounds: [624, 290, 356, 58], anchor: 3, class: "group share-30-0-60-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "c_often2", text: "", bounds: [260, 354, 356, 58], anchor: 3, class: "group share-0-0-30-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "c_often3", text: "", bounds: [624, 354, 356, 58], anchor: 3, class: "group share-30-0-60-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "go_programs", text: "โปรแกรมที่ติดตั้ง\nติดตั้ง ถอน และเปลี่ยนชื่อ", bounds: [260, 290, 356, 58], anchor: 3, class: "link tile tile-green share-0-0-30-0", image: "install", font_size: 0, bold: false, on_click: "page_apps" },
        Control { kind: Kind::Button, id: "go_display", text: "จอ\nความละเอียด ขนาด และตัวอักษร", bounds: [624, 290, 356, 58], anchor: 3, class: "link tile tile-blue share-30-0-60-0", image: "window", font_size: 0, bold: false, on_click: "page_display" },
        Control { kind: Kind::Button, id: "go_users", text: "ผู้ใช้\nคนที่ใช้เครื่องนี้และรหัสผ่าน", bounds: [260, 354, 356, 58], anchor: 3, class: "link tile tile-orange share-0-0-30-0", image: "user", font_size: 0, bold: false, on_click: "page_people" },
        Control { kind: Kind::Button, id: "go_power", text: "พลังงานและแบตเตอรี่\nพักเครื่อง ปิดจอ และแบตเตอรี่", bounds: [624, 354, 356, 58], anchor: 3, class: "link tile tile-orange share-30-0-60-0", image: "power", font_size: 0, bold: false, on_click: "page_power" },
        Control { kind: Kind::Label, id: "lbl_win", text: "หน้าต่างเปิดและปิด", bounds: [314, 503, 240, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "apps", text: "ไม่มีโปรแกรม", bounds: [260, 110, 720, 450], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "install_new", text: "ติดตั้งโปรแกรม", bounds: [260, 576, 180, 38], anchor: 9, class: "primary", image: "install", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "uninstall", text: "ถอนโปรแกรม", bounds: [448, 576, 150, 38], anchor: 9, class: "", image: "delete", font_size: 0, bold: false, on_click: "uninstall" },
        Control { kind: Kind::Edit, id: "new_name", text: "ชื่อใหม่", bounds: [606, 576, 230, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "rename", text: "เปลี่ยนชื่อ", bounds: [844, 576, 136, 38], anchor: 9, class: "", image: "edit", font_size: 0, bold: false, on_click: "rename" },
        Control { kind: Kind::Button, id: "open_users", text: "จัดการผู้ใช้ของเครื่อง", bounds: [260, 152, 260, 38], anchor: 3, class: "owner", image: "user", font_size: 0, bold: false, on_click: "open_users" },
        Control { kind: Kind::Button, id: "open_keys", text: "กุญแจ SSH", bounds: [530, 152, 170, 38], anchor: 3, class: "", image: "key", font_size: 0, bold: false, on_click: "open_keys" },
        Control { kind: Kind::Label, id: "lbl_kb", text: "แป้นพิมพ์ไทย", bounds: [314, 193, 200, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_switch", text: "สลับภาษา: กดปุ่ม ~ (ซ้ายของเลข 1) หรือคลิก ไทย/EN บนแถบเมนู", bounds: [262, 244, 718, 28], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_wine", text: "วาดบนจอของไผ่ (Wayland)", bounds: [314, 77, 400, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "wine_wayland", text: "", bounds: [920, 78, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "wine_wayland" },
        Control { kind: Kind::Button, id: "open_center", text: "ติดตั้งโปรแกรม Windows", bounds: [260, 172, 260, 38], anchor: 3, class: "", image: "install", font_size: 0, bold: false, on_click: "install_new" },
        Control { kind: Kind::Button, id: "open_update", text: "ดูอัปเดตในศูนย์โปรแกรม", bounds: [260, 190, 260, 38], anchor: 3, class: "primary", image: "update", font_size: 0, bold: false, on_click: "open_update" },
        Control { kind: Kind::Button, id: "defaults", text: "คืนค่าเริ่มต้น", bounds: [260, 576, 180, 38], anchor: 9, class: "", image: "restore", font_size: 0, bold: false, on_click: "defaults" },
        Control { kind: Kind::Label, id: "sec_display", text: "จอภาพ", bounds: [262, 62, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_display", text: "", bounds: [260, 86, 720, 112], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_res", text: "", bounds: [274, 100, 28, 28], anchor: 3, class: "tile tile-blue", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_size", text: "ความละเอียดและรีเฟรช", bounds: [314, 100, 260, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "screen", text: "ตามจอ", bounds: [600, 97, 200, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "screen_changed" },
        Control { kind: Kind::Combo, id: "refresh", text: "ตามจอ", bounds: [808, 97, 158, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "refresh_changed" },
        Control { kind: Kind::Panel, id: "l_display", text: "", bounds: [314, 141, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_scale", text: "", bounds: [274, 156, 28, 28], anchor: 3, class: "tile tile-violet", image: "add", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_scale", text: "ขนาดการแสดงผล", bounds: [314, 156, 260, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "text_scale", text: "ตามจอ\n100%\n125%\n150%\n175%\n200%\n225%\n250%\n300%\n350%", bounds: [690, 153, 276, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "scale_changed" },
        Control { kind: Kind::Label, id: "sec_text", text: "ตัวอักษร", bounds: [262, 210, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_text", text: "", bounds: [260, 234, 720, 96], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_text", text: "", bounds: [274, 248, 28, 28], anchor: 3, class: "tile tile-teal", image: "edit", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_text", text: "ขนาดตัวอักษร", bounds: [314, 248, 180, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "text_now", text: "13 px", bounds: [500, 248, 90, 28], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "text_size", text: "", bounds: [620, 247, 346, 30], anchor: 6, class: "", image: "edit", font_size: 0, bold: false, on_click: "text_size_changed" },
        Control { kind: Kind::Label, id: "text_sample", text: "ตัวอย่าง: ภาษาไทย น้ำ ที่ ปิ่น ญุ่ง Aa 123", bounds: [314, 290, 640, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_dock", text: "Dock", bounds: [262, 342, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_dock", text: "", bounds: [260, 366, 720, 54], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_dock", text: "", bounds: [274, 379, 28, 28], anchor: 3, class: "tile tile-green", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_dock_hide", text: "ซ่อน Dock เมื่อหน้าต่างเต็มจอ", bounds: [314, 379, 520, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "dock_hide", text: "", bounds: [920, 380, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "dock_hide" },
        Control { kind: Kind::Panel, id: "g_sound", text: "", bounds: [260, 66, 720, 280], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_vol", text: "", bounds: [274, 80, 28, 28], anchor: 3, class: "tile tile-pink", image: "sound", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_sound", text: "ระดับเสียง", bounds: [314, 80, 200, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "volume", text: "", bounds: [620, 79, 346, 30], anchor: 6, class: "", image: "sound-1", font_size: 0, bold: false, on_click: "volume_changed" },
        Control { kind: Kind::Panel, id: "l_sound", text: "", bounds: [314, 121, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_mute", text: "", bounds: [274, 136, 28, 28], anchor: 3, class: "tile tile-gray", image: "mute", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_mute", text: "ปิดเสียง", bounds: [314, 136, 200, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "mute", text: "", bounds: [920, 137, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "sound_mute" },
        Control { kind: Kind::Panel, id: "l_chime", text: "", bounds: [314, 177, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_chime", text: "", bounds: [274, 192, 28, 28], anchor: 3, class: "tile tile-green", image: "music", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_chime", text: "เสียงของระบบ", bounds: [314, 192, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "chimes", text: "", bounds: [920, 193, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "sound_chimes" },
        Control { kind: Kind::Panel, id: "l_startup", text: "", bounds: [314, 233, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_startup", text: "", bounds: [274, 248, 28, 28], anchor: 3, class: "tile tile-green", image: "music", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_startup", text: "เสียงตอนเปิดเครื่อง", bounds: [314, 248, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "startup_sound", text: "", bounds: [920, 249, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "sound_startup" },
        Control { kind: Kind::Panel, id: "l_shutdown", text: "", bounds: [314, 289, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_shutdown", text: "", bounds: [274, 304, 28, 28], anchor: 3, class: "tile tile-green", image: "power", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_shutdown", text: "เสียงตอนปิดเครื่อง", bounds: [314, 304, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "shutdown_sound", text: "", bounds: [920, 305, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "sound_shutdown" },
        Control { kind: Kind::Label, id: "lbl_power", text: "ปิดเครื่องและออกจากระบบ", bounds: [262, 400, 400, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "restart", text: "เริ่มเครื่องใหม่", bounds: [260, 426, 170, 38], anchor: 3, class: "owner", image: "restart", font_size: 0, bold: false, on_click: "restart" },
        Control { kind: Kind::Button, id: "shutdown", text: "ปิดเครื่อง", bounds: [440, 426, 140, 38], anchor: 3, class: "", image: "power", font_size: 0, bold: false, on_click: "shutdown" },
        Control { kind: Kind::Button, id: "logout", text: "ออกจากระบบ", bounds: [590, 426, 160, 38], anchor: 3, class: "", image: "user", font_size: 0, bold: false, on_click: "logout" },
        Control { kind: Kind::Button, id: "bios", text: "เริ่มใหม่เข้า BIOS", bounds: [760, 426, 190, 38], anchor: 3, class: "owner", image: "settings", font_size: 0, bold: false, on_click: "bios" },
        Control { kind: Kind::Picture, id: "t_n0", text: "", bounds: [274, 72, 22, 22], anchor: 3, class: "tile tile-blue", image: "wifi", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_n1", text: "", bounds: [274, 110, 22, 22], anchor: 3, class: "tile tile-teal", image: "network", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_n2", text: "", bounds: [274, 148, 22, 22], anchor: 3, class: "tile tile-indigo", image: "web", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_wifi", text: "Wi-Fi", bounds: [262, 196, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_u0", text: "", bounds: [274, 72, 22, 22], anchor: 3, class: "tile tile-orange", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_u1", text: "", bounds: [274, 110, 22, 22], anchor: 3, class: "tile tile-gray", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_t0", text: "", bounds: [274, 72, 22, 22], anchor: 3, class: "tile tile-pink", image: "clock", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_t1", text: "", bounds: [274, 110, 22, 22], anchor: 3, class: "tile tile-teal", image: "lang-th", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_kb", text: "แป้นพิมพ์", bounds: [262, 156, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_kb", text: "", bounds: [274, 196, 22, 22], anchor: 3, class: "tile tile-violet", image: "lang-th", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "kb_layout", text: "เกษมณี\nปัตตะโชติ", bounds: [700, 190, 266, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "layout_changed" },
        Control { kind: Kind::Picture, id: "t_w", text: "", bounds: [274, 80, 22, 22], anchor: 3, class: "tile tile-teal", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_up0", text: "", bounds: [274, 72, 22, 22], anchor: 3, class: "tile tile-green", image: "update", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_up1", text: "", bounds: [274, 110, 22, 22], anchor: 3, class: "tile tile-gray", image: "ok", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_up2", text: "", bounds: [274, 148, 22, 22], anchor: 3, class: "tile tile-indigo", image: "search", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_upd", text: "หารุ่นใหม่ให้เอง แล้วแจ้งเตือน", bounds: [314, 145, 560, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "update_look", text: "", bounds: [920, 146, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "update_look" },
        Control { kind: Kind::Picture, id: "t_look", text: "", bounds: [274, 506, 22, 22], anchor: 3, class: "tile tile-violet", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_fonts", text: "", bounds: [274, 578, 22, 22], anchor: 3, class: "tile tile-teal", image: "font", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_fonts", text: "ดูตัวอย่าง ติดตั้ง และเอาฟอนต์ออก", bounds: [314, 575, 340, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open_fonts", text: "เปิดฟอนต์", bounds: [818, 572, 148, 38], anchor: 6, class: "", image: "font", font_size: 0, bold: false, on_click: "open_fonts" },
        Control { kind: Kind::Combo, id: "win_anim", text: "ค่อยๆ จาง\nไหลเข้า dock", bounds: [666, 500, 300, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "windows_anim" },
        Control { kind: Kind::Picture, id: "lk_preview", text: "", bounds: [262, 86, 250, 156], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lk_shown", text: "ที่เห็นบนจอ", bounds: [262, 60, 250, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lk_themes", text: "ธีมสี", bounds: [262, 294, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lk_tmode", text: "สว่าง\nมืด\nตามเวลา", bounds: [262, 254, 250, 32], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_t0", text: "", bounds: [260, 320, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_t1", text: "", bounds: [381, 320, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_t2", text: "", bounds: [502, 320, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_t3", text: "", bounds: [623, 320, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_t4", text: "", bounds: [744, 320, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_t5", text: "", bounds: [865, 320, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Label, id: "lk_sets", text: "เลือกชุด", bounds: [530, 60, 200, 22], anchor: 6, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_set0", text: "", bounds: [530, 86, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set1", text: "", bounds: [677, 86, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set2", text: "", bounds: [824, 86, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set3", text: "", bounds: [530, 156, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set4", text: "", bounds: [677, 156, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set5", text: "", bounds: [824, 156, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set6", text: "", bounds: [530, 226, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set7", text: "", bounds: [677, 226, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_set8", text: "", bounds: [824, 226, 142, 64], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Picture, id: "t_lk_bg", text: "", bounds: [274, 326, 22, 22], anchor: 3, class: "tile tile-blue", image: "view", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_bg", text: "พื้นหลัง", bounds: [314, 323, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_go_bg", text: "ทะเลสาบ  ›", bounds: [666, 320, 300, 34], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lk0", text: "", bounds: [314, 369, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lk_col", text: "", bounds: [274, 386, 22, 22], anchor: 3, class: "tile tile-pink", image: "brightness", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_col", text: "สี", bounds: [314, 383, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_go_col", text: "มืด · ป่าไผ่  ›", bounds: [666, 380, 300, 34], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lk1", text: "", bounds: [314, 429, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lk_glass", text: "", bounds: [274, 446, 22, 22], anchor: 3, class: "tile tile-teal", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_glass", text: "ความโปร่งใสของกระจก", bounds: [314, 443, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Slider, id: "lk_glass", text: "", bounds: [666, 442, 300, 30], anchor: 6, class: "", image: "window", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lk2", text: "", bounds: [314, 489, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_back", text: "‹ ปรับแต่ง", bounds: [818, 18, 148, 32], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Picture, id: "t_lkb0", text: "", bounds: [274, 268, 22, 22], anchor: 3, class: "tile tile-blue", image: "view", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lk_ours", text: "ภาพของไผ่", bounds: [530, 60, 200, 22], anchor: 6, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_g0", text: "", bounds: [530, 86, 106, 74], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_g1", text: "", bounds: [640, 86, 106, 74], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_g2", text: "", bounds: [750, 86, 106, 74], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_g3", text: "", bounds: [860, 86, 106, 74], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Label, id: "lbl_lk_kind", text: "พื้นหลังเป็น", bounds: [314, 265, 280, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lk_kind", text: "ภาพของไผ่\nภาพของคุณ\nสีเรียบ", bounds: [606, 262, 360, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lkb0", text: "", bounds: [314, 305, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkb1", text: "", bounds: [274, 322, 22, 22], anchor: 3, class: "tile tile-orange", image: "folder", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_pics", text: "ภาพในโฟลเดอร์ รูปภาพ", bounds: [314, 319, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_p0", text: "", bounds: [586, 312, 84, 42], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_p1", text: "", bounds: [682, 312, 84, 42], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_p2", text: "", bounds: [778, 312, 84, 42], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_p3", text: "", bounds: [874, 312, 84, 42], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Label, id: "lk_nopics", text: "ไม่มีภาพ PNG หรือ JPEG ในโฟลเดอร์ รูปภาพ", bounds: [530, 319, 436, 28], anchor: 7, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "l_lkb1", text: "", bounds: [314, 359, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkb2", text: "", bounds: [274, 376, 22, 22], anchor: 3, class: "tile tile-slate", image: "fullscreen", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_fit", text: "วางภาพแบบ", bounds: [314, 373, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lk_fit", text: "เต็มจอ\nพอดีจอ\nยืด\nกลางจอ", bounds: [606, 370, 360, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lkb2", text: "", bounds: [314, 413, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkb3", text: "", bounds: [274, 430, 22, 22], anchor: 3, class: "tile tile-pink", image: "grid", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_plain", text: "สีพื้น", bounds: [314, 427, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_s0", text: "", bounds: [746, 427, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_s1", text: "", bounds: [782, 427, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_s2", text: "", bounds: [818, 427, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_s3", text: "", bounds: [854, 427, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_s4", text: "", bounds: [890, 427, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_s5", text: "", bounds: [926, 427, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lkb3", text: "", bounds: [314, 467, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkb4", text: "", bounds: [274, 484, 22, 22], anchor: 3, class: "tile tile-green", image: "repeat", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_wind", text: "ภาพพื้นหลังเคลื่อนไหว", bounds: [314, 481, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "lk_wind", text: "", bounds: [920, 482, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Picture, id: "t_lkc0", text: "", bounds: [274, 80, 22, 22], anchor: 3, class: "tile tile-slate", image: "night", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_mode", text: "โหมด", bounds: [314, 77, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lk_mode", text: "สว่าง\nมืด\nตามเวลา", bounds: [666, 74, 300, 34], anchor: 6, class: "segmented", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lkc0", text: "", bounds: [314, 117, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkc1", text: "", bounds: [274, 134, 22, 22], anchor: 3, class: "tile tile-pink", image: "brightness", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_accent", text: "สีหลัก", bounds: [314, 131, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_a_auto", text: "ตามธีม", bounds: [620, 128, 84, 34], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a0", text: "", bounds: [714, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a1", text: "", bounds: [750, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a2", text: "", bounds: [786, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a3", text: "", bounds: [822, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a4", text: "", bounds: [858, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a5", text: "", bounds: [894, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_a6", text: "", bounds: [930, 131, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lkc1", text: "", bounds: [314, 171, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkc2", text: "", bounds: [274, 188, 22, 22], anchor: 3, class: "tile tile-blue", image: "view", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_frompic", text: "เอาสีหลักจากภาพพื้นหลัง", bounds: [314, 185, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "lk_frompic", text: "", bounds: [920, 186, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "l_lkc2", text: "", bounds: [314, 225, 652, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lkc3", text: "", bounds: [274, 242, 22, 22], anchor: 3, class: "tile tile-teal", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lk_window", text: "สีพื้นของหน้าต่าง", bounds: [314, 239, 300, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "lk_w_auto", text: "ตามธีม", bounds: [720, 236, 84, 34], anchor: 3, class: "choice", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_w0", text: "", bounds: [822, 239, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_w1", text: "", bounds: [858, 239, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_w2", text: "", bounds: [894, 239, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "lk_w3", text: "", bounds: [930, 239, 28, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "g_off", text: "", bounds: [260, 64, 720, 76], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_o0", text: "", bounds: [274, 72, 22, 22], anchor: 3, class: "tile tile-green", image: "share", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_o1", text: "", bounds: [274, 110, 22, 22], anchor: 3, class: "tile tile-blue", image: "network", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_find", text: "เซิร์ฟเวอร์ในเครือข่ายนี้", bounds: [262, 160, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "office_find", text: "ค้นหาใหม่", bounds: [780, 152, 140, 34], anchor: 6, class: "flat", image: "search", font_size: 0, bold: false, on_click: "office_find" },
        Control { kind: Kind::List, id: "servers", text: "ยังไม่พบเซิร์ฟเวอร์ในเครือข่ายนี้", bounds: [260, 240, 720, 246], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "office_addr", text: "หรือพิมพ์ที่อยู่เซิร์ฟเวอร์", bounds: [260, 500, 300, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "office_pin", text: "PIN 6 หลัก", bounds: [568, 500, 160, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "office_join", text: "เข้าร่วม", bounds: [736, 500, 140, 38], anchor: 9, class: "primary", image: "forward", font_size: 0, bold: false, on_click: "office_join" },
        Control { kind: Kind::Button, id: "office_leave", text: "ออกจากออฟฟิศ", bounds: [260, 160, 200, 38], anchor: 3, class: "", image: "close", font_size: 0, bold: false, on_click: "office_leave" },
        Control { kind: Kind::Label, id: "office_note", text: "", bounds: [260, 552, 720, 28], anchor: 13, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_batt", text: "", bounds: [260, 64, 720, 72], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_batt", text: "", bounds: [276, 86, 28, 28], anchor: 3, class: "tile tile-green", image: "battery-charge", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "batt_pct", text: "ใช้ไฟบ้าน", bounds: [316, 70, 300, 32], anchor: 3, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "batt_state", text: "เครื่องนี้ไม่มีแบตเตอรี่", bounds: [316, 102, 384, 24], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "batt_health", text: "", bounds: [700, 70, 266, 24], anchor: 6, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_saver_now", text: "ประหยัดแบตตอนนี้", bounds: [710, 100, 200, 28], anchor: 6, class: "right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "saver_now", text: "", bounds: [920, 101, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "saver_now" },
        Control { kind: Kind::Label, id: "sec_plan", text: "จอ การพักเครื่อง และปุ่ม", bounds: [262, 148, 380, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "head_ac", text: "เสียบปลั๊ก", bounds: [672, 148, 142, 22], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "head_dc", text: "ใช้แบตเตอรี่", bounds: [824, 148, 142, 22], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_plan", text: "", bounds: [260, 172, 720, 240], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_mode", text: "", bounds: [276, 187, 24, 24], anchor: 3, class: "tile tile-indigo", image: "memory", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_mode", text: "โหมดพลังงาน", bounds: [312, 185, 350, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "mode_ac", text: "สมดุล", bounds: [672, 182, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Combo, id: "mode_dc", text: "สมดุล", bounds: [824, 182, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_plan0", text: "", bounds: [312, 218, 654, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lock", text: "", bounds: [276, 225, 24, 24], anchor: 3, class: "tile tile-orange", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lock", text: "ล็อกหน้าจอหลังจากไม่ได้ใช้", bounds: [312, 223, 350, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lock", text: "5 นาที", bounds: [672, 220, 142, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_plan4", text: "", bounds: [312, 256, 654, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_off", text: "", bounds: [276, 263, 24, 24], anchor: 3, class: "tile tile-blue", image: "night", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_off", text: "ปิดจอหลังจากไม่ได้ใช้", bounds: [312, 261, 350, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "off_ac", text: "10 นาที", bounds: [672, 258, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Combo, id: "off_dc", text: "10 นาที", bounds: [824, 258, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_plan1", text: "", bounds: [312, 294, 654, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_sleep", text: "", bounds: [276, 301, 24, 24], anchor: 3, class: "tile tile-violet", image: "clock", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_sleep", text: "พักเครื่องหลังจากไม่ได้ใช้", bounds: [312, 299, 350, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "sleep_ac", text: "30 นาที", bounds: [672, 296, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Combo, id: "sleep_dc", text: "30 นาที", bounds: [824, 296, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_plan2", text: "", bounds: [312, 332, 654, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_lid", text: "", bounds: [276, 339, 24, 24], anchor: 3, class: "tile tile-teal", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_lid", text: "เมื่อพับจอ", bounds: [312, 337, 350, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "lid_ac", text: "พักเครื่อง", bounds: [672, 334, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Combo, id: "lid_dc", text: "พักเครื่อง", bounds: [824, 334, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_plan3", text: "", bounds: [312, 370, 654, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_button", text: "", bounds: [276, 377, 24, 24], anchor: 3, class: "tile tile-pink", image: "power", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_button", text: "เมื่อกดปุ่มเปิดปิด", bounds: [312, 375, 350, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "button_ac", text: "พักเครื่อง", bounds: [672, 372, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Combo, id: "button_dc", text: "พักเครื่อง", bounds: [824, 372, 142, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Label, id: "sec_use", text: "การใช้งาน", bounds: [262, 424, 340, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_use", text: "", bounds: [260, 448, 354, 172], anchor: 3, class: "group share-0-0-30-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_dim_first", text: "หรี่จอก่อนปิดจอ", bounds: [276, 462, 270, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "dim_first", text: "", bounds: [554, 463, 46, 26], anchor: 3, class: "switch", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_use0", text: "", bounds: [276, 496, 324, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_keep_full", text: "ไม่ปิดจอเมื่อโปรแกรมเต็มจอ", bounds: [276, 502, 270, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "keep_full", text: "", bounds: [554, 503, 46, 26], anchor: 3, class: "switch", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_use1", text: "", bounds: [276, 536, 324, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_wake_lock", text: "ถามรหัสผ่านเมื่อตื่นจากการพัก", bounds: [276, 542, 270, 28], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "wake_lock", text: "", bounds: [554, 543, 46, 26], anchor: 3, class: "switch", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_use2", text: "", bounds: [276, 576, 324, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "power_defaults", text: "คืนค่าเริ่มต้น", bounds: [276, 580, 200, 30], anchor: 3, class: "flat", image: "restore", font_size: 0, bold: false, on_click: "power_defaults" },
        Control { kind: Kind::Label, id: "sec_batt", text: "แบตเตอรี่", bounds: [628, 424, 340, 22], anchor: 7, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_battery", text: "", bounds: [626, 448, 354, 172], anchor: 3, class: "group share-30-0-60-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_saver_at", text: "ประหยัดแบตเมื่อเหลือ", bounds: [642, 462, 180, 28], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "saver_at", text: "20%", bounds: [826, 459, 140, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_bat0", text: "", bounds: [642, 496, 324, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_saver_dim", text: "ลดแสงจอขณะประหยัดแบต", bounds: [642, 502, 260, 28], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "saver_dim", text: "", bounds: [920, 503, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_bat1", text: "", bounds: [642, 536, 324, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_low", text: "เตือนเมื่อแบตเหลือ", bounds: [642, 542, 180, 28], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "low_at", text: "10%", bounds: [826, 539, 140, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Panel, id: "l_bat2", text: "", bounds: [642, 576, 324, 1], anchor: 7, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_crit", text: "เหลือ", bounds: [642, 580, 66, 28], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "critical_at", text: "5%", bounds: [712, 577, 96, 30], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Combo, id: "critical_do", text: "ไฮเบอร์เนต", bounds: [814, 577, 152, 30], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "power_changed" },
        Control { kind: Kind::Button, id: "print_find", text: "ค้นหาใหม่", bounds: [260, 64, 150, 34], anchor: 3, class: "flat", image: "search", font_size: 0, bold: false, on_click: "print_find" },
        Control { kind: Kind::Edit, id: "print_addr", text: "หรือพิมพ์ที่อยู่เครื่องพิมพ์ เช่น 192.168.1.40", bounds: [420, 64, 380, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "print_add", text: "เพิ่มตามที่อยู่", bounds: [810, 64, 170, 34], anchor: 6, class: "", image: "add", font_size: 0, bold: false, on_click: "print_add" },
        Control { kind: Kind::Label, id: "print_note", text: "", bounds: [262, 102, 718, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "printers", text: "ยังไม่มีเครื่องพิมพ์ กดค้นหาใหม่ หรือพิมพ์ที่อยู่ของมัน", bounds: [260, 130, 300, 276], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_pr", text: "", bounds: [572, 130, 408, 276], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "pr_pic", text: "", bounds: [588, 146, 32, 32], anchor: 3, class: "tile tile-slate", image: "printer", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pr_name", text: "", bounds: [630, 142, 334, 24], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "pr_state", text: "", bounds: [630, 166, 334, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pr_where", text: "", bounds: [588, 192, 376, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_ink", text: "หมึก", bounds: [588, 218, 376, 20], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_l0", text: "", bounds: [588, 242, 120, 20], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "ink0", text: "", bounds: [712, 247, 196, 10], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_p0", text: "", bounds: [914, 242, 50, 20], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_l1", text: "", bounds: [588, 268, 120, 20], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "ink1", text: "", bounds: [712, 273, 196, 10], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_p1", text: "", bounds: [914, 268, 50, 20], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_l2", text: "", bounds: [588, 294, 120, 20], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "ink2", text: "", bounds: [712, 299, 196, 10], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_p2", text: "", bounds: [914, 294, 50, 20], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_l3", text: "", bounds: [588, 320, 120, 20], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "ink3", text: "", bounds: [712, 325, 196, 10], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ink_p3", text: "", bounds: [914, 320, 50, 20], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "pr_default", text: "ตั้งเป็นเครื่องหลัก", bounds: [588, 358, 124, 32], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "pr_default" },
        Control { kind: Kind::Button, id: "pr_test", text: "พิมพ์หน้าทดสอบ", bounds: [716, 358, 154, 32], anchor: 6, class: "", image: "file", font_size: 0, bold: false, on_click: "pr_test" },
        Control { kind: Kind::Button, id: "pr_remove", text: "เอาออก", bounds: [876, 358, 88, 32], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "pr_remove" },
        Control { kind: Kind::Label, id: "sec_prefs", text: "การพิมพ์ของเครื่องนี้", bounds: [262, 420, 440, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_prefs", text: "", bounds: [260, 444, 450, 138], anchor: 3, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_paper", text: "กระดาษ", bounds: [276, 453, 240, 22], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "pr_paper", text: "-", bounds: [516, 449, 180, 30], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "pr_prefs" },
        Control { kind: Kind::Panel, id: "l_pr0", text: "", bounds: [276, 480, 420, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_color", text: "สี", bounds: [276, 486, 240, 22], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "pr_color", text: "-", bounds: [516, 482, 180, 30], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "pr_prefs" },
        Control { kind: Kind::Panel, id: "l_pr1", text: "", bounds: [276, 513, 420, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_sides", text: "พิมพ์สองหน้า", bounds: [276, 519, 240, 22], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "pr_sides", text: "-", bounds: [516, 515, 180, 30], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "pr_prefs" },
        Control { kind: Kind::Panel, id: "l_pr2", text: "", bounds: [276, 546, 420, 1], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_quality", text: "คุณภาพ", bounds: [276, 552, 240, 22], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "pr_quality", text: "-", bounds: [516, 548, 180, 30], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "pr_prefs" },
        Control { kind: Kind::Label, id: "sec_jobs", text: "งานที่รอพิมพ์", bounds: [724, 420, 256, 22], anchor: 6, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "jobs", text: "ไม่มีงานค้าง", bounds: [722, 444, 258, 100], anchor: 6, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "job_cancel", text: "ยกเลิกงานที่เลือก", bounds: [722, 550, 258, 32], anchor: 6, class: "flat", image: "cancel", font_size: 0, bold: false, on_click: "job_cancel" },
        Control { kind: Kind::Panel, id: "g_bt", text: "", bounds: [260, 64, 720, 72], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "bt_pic", text: "", bounds: [276, 84, 32, 32], anchor: 3, class: "tile tile-blue", image: "bluetooth", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "bt_title", text: "บลูทูธ", bounds: [320, 76, 560, 24], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "bt_sub", text: "", bounds: [320, 100, 560, 20], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Check, id: "bt_power", text: "", bounds: [918, 87, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "bt_power" },
        Control { kind: Kind::Button, id: "bt_scan", text: "ค้นหาอุปกรณ์", bounds: [260, 146, 170, 34], anchor: 3, class: "", image: "search", font_size: 0, bold: false, on_click: "bt_scan" },
        Control { kind: Kind::Label, id: "bt_note", text: "", bounds: [442, 152, 538, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "bt_devices", text: "ยังไม่พบอุปกรณ์", bounds: [260, 190, 300, 392], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_btd", text: "", bounds: [572, 190, 408, 214], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "bluetooth", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_keyboard", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "keyboard", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_mouse", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "mouse", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_headphones", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "headphones", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_phone", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "phone", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_gamepad", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "gamepad", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_window", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "window", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "btd_pic_printer", text: "", bounds: [588, 206, 32, 32], anchor: 3, class: "tile tile-blue", image: "printer", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "btd_name", text: "", bounds: [630, 202, 334, 24], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "btd_state", text: "", bounds: [630, 226, 334, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "btd_where", text: "", bounds: [588, 254, 376, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "btd_signal", text: "", bounds: [588, 278, 376, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "lbl_btbat", text: "แบตเตอรี่", bounds: [588, 304, 120, 20], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "btbat", text: "", bounds: [712, 309, 196, 10], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "btbat_p", text: "", bounds: [914, 304, 50, 20], anchor: 6, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "btd_pair", text: "จับคู่", bounds: [588, 356, 136, 32], anchor: 3, class: "", image: "add", font_size: 0, bold: false, on_click: "btd_pair" },
        Control { kind: Kind::Button, id: "btd_connect", text: "เชื่อมต่อ", bounds: [730, 356, 150, 32], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "btd_connect" },
        Control { kind: Kind::Button, id: "btd_disconnect", text: "ตัดการเชื่อมต่อ", bounds: [730, 356, 150, 32], anchor: 3, class: "flat", image: "", font_size: 0, bold: false, on_click: "btd_disconnect" },
        Control { kind: Kind::Button, id: "btd_forget", text: "เลิกจับคู่", bounds: [588, 356, 136, 32], anchor: 3, class: "flat", image: "delete", font_size: 0, bold: false, on_click: "btd_forget" },
        Control { kind: Kind::Panel, id: "g_ask", text: "", bounds: [572, 416, 408, 166], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "ask_pic", text: "", bounds: [588, 432, 32, 32], anchor: 3, class: "tile tile-orange", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ask_title", text: "จับคู่อุปกรณ์", bounds: [630, 428, 334, 24], anchor: 7, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "ask_text", text: "", bounds: [630, 452, 334, 22], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ask_num", text: "", bounds: [630, 472, 334, 28], anchor: 7, class: "", image: "", font_size: 18, bold: true, on_click: "" },
        Control { kind: Kind::Edit, id: "ask_code", text: "พิมพ์ตัวเลขที่นี่", bounds: [588, 498, 376, 34], anchor: 6, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ask_yes", text: "ตกลง", bounds: [588, 540, 184, 32], anchor: 6, class: "primary", image: "yes", font_size: 0, bold: false, on_click: "ask_yes" },
        Control { kind: Kind::Button, id: "ask_no", text: "ไม่ใช่ ยกเลิก", bounds: [780, 540, 184, 32], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "ask_no" },
        Control { kind: Kind::Label, id: "sec_bta", text: "ตัวรับส่งบลูทูธของเครื่องนี้", bounds: [574, 418, 406, 22], anchor: 7, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_bta", text: "", bounds: [572, 442, 408, 140], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "bta_0", text: "", bounds: [588, 454, 376, 20], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "bta_1", text: "", bounds: [588, 478, 376, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "bta_2", text: "", bounds: [588, 502, 376, 20], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "bta_3", text: "", bounds: [588, 526, 376, 44], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "c_net", text: "", bounds: [260, 200, 356, 58], anchor: 3, class: "group share-0-0-30-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "h_net", text: "เครือข่าย\nยังไม่ได้ต่อ", bounds: [260, 200, 356, 58], anchor: 3, class: "link tile tile-blue share-0-0-30-0", image: "network", font_size: 0, bold: false, on_click: "page_network" },
        Control { kind: Kind::Panel, id: "c_upd", text: "", bounds: [624, 200, 356, 58], anchor: 3, class: "group share-30-0-60-0", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "h_upd", text: "อัปเดตไผ่\nเป็นรุ่นล่าสุด", bounds: [624, 200, 356, 58], anchor: 3, class: "link tile tile-indigo share-30-0-60-0", image: "update", font_size: 0, bold: false, on_click: "page_update" },
        Control { kind: Kind::Label, id: "h_themes", text: "ปรับแต่งเครื่อง", bounds: [262, 432, 300, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "h_t0", text: "", bounds: [260, 458, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "h_t1", text: "", bounds: [381, 458, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "h_t2", text: "", bounds: [502, 458, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "h_t3", text: "", bounds: [623, 458, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "h_t4", text: "", bounds: [744, 458, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Button, id: "h_t5", text: "", bounds: [865, 458, 112, 58], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "look_pick" },
        Control { kind: Kind::Panel, id: "c_display", text: "", bounds: [260, 70, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_display", text: "จอ\nความละเอียด ขนาด และตัวอักษร", bounds: [260, 70, 720, 60], anchor: 7, class: "link tile tile-blue", image: "window", font_size: 0, bold: false, on_click: "page_display" },
        Control { kind: Kind::Panel, id: "c_sound", text: "", bounds: [260, 134, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_sound", text: "เสียง\nความดังและปิดเสียง", bounds: [260, 134, 720, 60], anchor: 7, class: "link tile tile-pink", image: "sound", font_size: 0, bold: false, on_click: "page_sound" },
        Control { kind: Kind::Panel, id: "c_power", text: "", bounds: [260, 198, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_power", text: "พลังงานและแบตเตอรี่\nพักเครื่อง ปิดจอ และแบตเตอรี่", bounds: [260, 198, 720, 60], anchor: 7, class: "link tile tile-orange", image: "battery-charge", font_size: 0, bold: false, on_click: "page_power" },
        Control { kind: Kind::Panel, id: "c_about", text: "", bounds: [260, 262, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_about", text: "เกี่ยวกับเครื่อง\nชื่อ รุ่น หน่วยความจำ และรุ่นของระบบ", bounds: [260, 262, 720, 60], anchor: 7, class: "link tile tile-gray", image: "help", font_size: 0, bold: false, on_click: "page_about" },
        Control { kind: Kind::Panel, id: "c_ssh", text: "", bounds: [260, 326, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_ssh", text: "ให้ช่างเข้าดูแล\nช่างขอเข้า แล้วคุณกดอนุญาตที่จอนี้", bounds: [260, 326, 720, 60], anchor: 7, class: "link tile tile-slate", image: "shield", font_size: 0, bold: false, on_click: "page_ssh" },
        Control { kind: Kind::Panel, id: "c_bt", text: "", bounds: [260, 70, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_bt", text: "บลูทูธ\nหูฟัง ลำโพง เมาส์ แป้นพิมพ์ และโทรศัพท์", bounds: [260, 70, 720, 60], anchor: 7, class: "link tile tile-blue", image: "bluetooth", font_size: 0, bold: false, on_click: "page_bt" },
        Control { kind: Kind::Panel, id: "c_print", text: "", bounds: [260, 134, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_print", text: "เครื่องพิมพ์\nเพิ่มเครื่องพิมพ์ หน้าทดสอบ และงานพิมพ์", bounds: [260, 134, 720, 60], anchor: 7, class: "link tile tile-slate", image: "printer", font_size: 0, bold: false, on_click: "page_print" },
        Control { kind: Kind::Panel, id: "c_apps", text: "", bounds: [260, 70, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_apps", text: "โปรแกรมที่ติดตั้ง\nติดตั้ง ถอน และเปลี่ยนชื่อ", bounds: [260, 70, 720, 60], anchor: 7, class: "link tile tile-green", image: "install", font_size: 0, bold: false, on_click: "page_apps" },
        Control { kind: Kind::Panel, id: "c_windows", text: "", bounds: [260, 134, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_windows", text: "โปรแกรม Windows\nเปิดโปรแกรม .exe บนไผ่ด้วยสะพานไผ่", bounds: [260, 134, 720, 60], anchor: 7, class: "link tile tile-teal", image: "office", font_size: 0, bold: false, on_click: "page_windows" },
        Control { kind: Kind::Panel, id: "c_users", text: "", bounds: [260, 70, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_users", text: "ผู้ใช้\nคนที่ใช้เครื่องนี้และรหัสผ่าน", bounds: [260, 70, 720, 60], anchor: 7, class: "link tile tile-orange", image: "user", font_size: 0, bold: false, on_click: "page_people" },
        Control { kind: Kind::Panel, id: "c_office", text: "", bounds: [260, 134, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_office", text: "ออฟฟิศ\nเข้าร่วมเซิร์ฟเวอร์ไผ่ของที่ทำงาน", bounds: [260, 134, 720, 60], anchor: 7, class: "link tile tile-green", image: "share", font_size: 0, bold: false, on_click: "page_office" },
        Control { kind: Kind::Button, id: "back", text: "‹ ระบบ", bounds: [818, 18, 148, 32], anchor: 6, class: "flat", image: "", font_size: 0, bold: false, on_click: "go_back" },
        Control { kind: Kind::Panel, id: "c_disk", text: "", bounds: [260, 198, 720, 60], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "r_disk", text: "เข้ารหัสดิสก์\nป้องกันข้อมูลเมื่อเครื่องหรือดิสก์หายไป", bounds: [260, 198, 720, 60], anchor: 7, class: "link tile tile-slate", image: "lock", font_size: 0, bold: false, on_click: "page_disk" },
        Control { kind: Kind::Panel, id: "g_disk", text: "", bounds: [260, 64, 720, 76], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_d0", text: "", bounds: [274, 72, 22, 22], anchor: 3, class: "tile tile-slate", image: "lock", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_d1", text: "", bounds: [274, 110, 22, 22], anchor: 3, class: "tile tile-gray", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Progress, id: "disk_bar", text: "", bounds: [260, 148, 720, 8], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "disk_on", text: "เปิดการเข้ารหัส", bounds: [260, 164, 220, 38], anchor: 3, class: "primary", image: "lock", font_size: 0, bold: false, on_click: "disk_on" },
        Control { kind: Kind::Button, id: "disk_off", text: "ปิดการเข้ารหัส", bounds: [260, 164, 220, 38], anchor: 3, class: "", image: "close", font_size: 0, bold: false, on_click: "disk_off" },
        Control { kind: Kind::Button, id: "disk_newkey", text: "ทำกุญแจกู้คืนใหม่", bounds: [490, 164, 240, 38], anchor: 3, class: "", image: "key", font_size: 0, bold: false, on_click: "disk_newkey" },
        Control { kind: Kind::Button, id: "disk_bkey", text: "ทำกุญแจกู้คืน", bounds: [490, 164, 200, 38], anchor: 3, class: "", image: "key", font_size: 0, bold: false, on_click: "disk_bkey" },
        Control { kind: Kind::Button, id: "disk_restart", text: "เริ่มเครื่องใหม่", bounds: [260, 164, 220, 38], anchor: 3, class: "primary", image: "update", font_size: 0, bold: false, on_click: "restart" },
        Control { kind: Kind::Button, id: "disk_cancel", text: "ยกเลิก", bounds: [490, 164, 160, 38], anchor: 3, class: "", image: "close", font_size: 0, bold: false, on_click: "disk_cancel" },
        Control { kind: Kind::Label, id: "sec_key", text: "กุญแจกู้คืน", bounds: [262, 216, 400, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "disk_qr", text: "QR ของกุญแจกู้คืน", bounds: [260, 244, 164, 164], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "key_text", text: "", bounds: [440, 244, 540, 28], anchor: 7, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "key_text2", text: "", bounds: [440, 274, 540, 28], anchor: 7, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "key_note", text: "จดตัวเลขนี้ ถ่ายรูป QR หรือบันทึกลง USB แล้วเก็บไว้แยกจากเครื่อง ใช้เปิดดิสก์เมื่อลืมรหัสผ่าน", bounds: [440, 308, 540, 48], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "key_usb", text: "บันทึกลง USB", bounds: [440, 364, 180, 38], anchor: 3, class: "", image: "usb", font_size: 0, bold: false, on_click: "key_usb" },
        Control { kind: Kind::Button, id: "key_kept", text: "เก็บแล้ว", bounds: [630, 364, 150, 38], anchor: 3, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "key_kept" },
        Control { kind: Kind::Label, id: "sec_pass", text: "รหัสผ่านของดิสก์", bounds: [262, 270, 400, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "disk_pass", text: "รหัสผ่าน", bounds: [260, 296, 230, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "disk_pass2", text: "พิมพ์อีกครั้ง", bounds: [500, 296, 230, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "disk_go", text: "เริ่มเข้ารหัส", bounds: [740, 296, 200, 38], anchor: 3, class: "primary", image: "forward", font_size: 0, bold: false, on_click: "disk_go" },
        Control { kind: Kind::Button, id: "disk_back", text: "ย้อนกลับ", bounds: [260, 164, 160, 38], anchor: 3, class: "", image: "back", font_size: 0, bold: false, on_click: "disk_back" },
        Control { kind: Kind::Label, id: "disk_note", text: "", bounds: [260, 214, 720, 48], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "g_door", text: "", bounds: [260, 64, 720, 216], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_door", text: "", bounds: [274, 74, 22, 22], anchor: 3, class: "tile tile-green", image: "user", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "door_line0", text: "ปิดอยู่", bounds: [306, 72, 590, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Check, id: "door_switch", text: "", bounds: [920, 74, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "door_switch" },
        Control { kind: Kind::Label, id: "door_line1", text: "เปิดเมื่อจะให้ช่างเข้ามาดูแลเครื่อง ช่างขอเข้า แล้วคุณกดอนุญาตที่จอนี้", bounds: [306, 100, 660, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "door_tell", text: "บอกช่างให้พิมพ์คำสั่งนี้ที่คอมพิวเตอร์ของช่าง", bounds: [306, 142, 660, 24], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "door_cmd", text: "ssh root@192.168.0.113", bounds: [306, 168, 660, 44], anchor: 7, class: "accent", image: "", font_size: 20, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "door_host", text: "ครั้งแรก ssh จะถามลายนิ้วมือ ต้องเป็น SHA256:", bounds: [306, 222, 660, 48], anchor: 7, class: "dim", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "door_out", text: "ให้ออกเดี๋ยวนี้", bounds: [260, 296, 200, 38], anchor: 3, class: "danger", image: "", font_size: 0, bold: false, on_click: "door_out" },
        Control { kind: Kind::Button, id: "door_keys", text: "ใช้กุญแจ SSH", bounds: [780, 296, 200, 38], anchor: 6, class: "", image: "key", font_size: 0, bold: false, on_click: "ssh_keys_part" },
        Control { kind: Kind::Label, id: "door_note", text: "", bounds: [260, 346, 720, 48], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ssh_home", text: "กลับ", bounds: [840, 378, 140, 38], anchor: 6, class: "", image: "back", font_size: 0, bold: false, on_click: "ssh_home" },
        Control { kind: Kind::Panel, id: "g_ssh", text: "", bounds: [260, 64, 720, 112], anchor: 7, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_s0", text: "", bounds: [274, 74, 22, 22], anchor: 3, class: "tile tile-slate", image: "shield", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ssh_line0", text: "ปิดอยู่ ไม่มีใครเข้าเครื่องนี้ทาง SSH ได้", bounds: [306, 72, 590, 26], anchor: 3, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        Control { kind: Kind::Check, id: "ssh_switch", text: "", bounds: [920, 74, 46, 26], anchor: 6, class: "switch", image: "", font_size: 0, bold: false, on_click: "ssh_switch" },
        Control { kind: Kind::Label, id: "ssh_line1", text: "เปิดเมื่อให้ผู้ช่วยเข้ามาดูแลเครื่อง เข้าได้ด้วยกุญแจเท่านั้น แล้วปิดเมื่อเสร็จ", bounds: [306, 100, 660, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "t_s1", text: "", bounds: [274, 142, 22, 22], anchor: 3, class: "tile tile-gray", image: "key", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ssh_host", text: "ลายนิ้วมือของเครื่อง: จะมีเมื่อเปิดครั้งแรก", bounds: [306, 140, 660, 26], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "sec_ssh_keys", text: "กุญแจที่เข้าเครื่องได้", bounds: [262, 190, 600, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "ssh_keys", text: "ยังไม่มีกุญแจ สร้างกุญแจใหม่ หรือเพิ่มจากไฟล์ .pub", bounds: [260, 216, 720, 150], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ssh_make", text: "สร้างกุญแจใหม่", bounds: [260, 378, 200, 38], anchor: 3, class: "primary", image: "key", font_size: 0, bold: false, on_click: "ssh_make" },
        Control { kind: Kind::Button, id: "ssh_add", text: "เพิ่มจากไฟล์", bounds: [470, 378, 180, 38], anchor: 3, class: "", image: "usb", font_size: 0, bold: false, on_click: "ssh_add" },
        Control { kind: Kind::Button, id: "ssh_remove", text: "เอาออก", bounds: [660, 378, 140, 38], anchor: 3, class: "", image: "delete", font_size: 0, bold: false, on_click: "ssh_remove" },
        Control { kind: Kind::Label, id: "sec_ssh_step", text: "ยืนยันด้วยรหัสผ่านของคุณ", bounds: [262, 190, 600, 22], anchor: 3, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ssh_what", text: "", bounds: [260, 216, 720, 48], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Combo, id: "ssh_drive", text: "ไม่พบ USB", bounds: [260, 216, 470, 34], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "ssh_pubs", text: "ไม่พบไฟล์ .pub ใน USB ที่เสียบอยู่", bounds: [260, 216, 720, 146], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "ssh_phrase", text: "รหัสผ่านของกุญแจ", bounds: [260, 262, 230, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "ssh_phrase2", text: "พิมพ์อีกครั้ง", bounds: [500, 262, 230, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "ssh_phrase_note", text: "ใช้เปิดกุญแจบน USB อย่างน้อย 8 ตัว กุญแจส่วนตัวไม่เก็บไว้ในเครื่องนี้ เก็บ USB ไว้ให้ดี", bounds: [260, 308, 720, 48], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "ssh_pass", text: "รหัสผ่านของคุณ", bounds: [260, 378, 230, 38], anchor: 3, class: "password", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "ssh_go", text: "ยืนยัน", bounds: [500, 378, 140, 38], anchor: 3, class: "primary", image: "ok", font_size: 0, bold: false, on_click: "ssh_go" },
        Control { kind: Kind::Button, id: "ssh_back", text: "ยกเลิก", bounds: [650, 378, 130, 38], anchor: 3, class: "", image: "back", font_size: 0, bold: false, on_click: "ssh_back" },
        Control { kind: Kind::Label, id: "ssh_note", text: "", bounds: [260, 428, 720, 48], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("apps.Text", "No programs"),
    ("ask_code.Text", "Type the number here"),
    ("ask_no.Text", "No, cancel"),
    ("ask_title.Text", "Pairing"),
    ("ask_yes.Text", "OK"),
    ("back.Text", "‹ System"),
    ("batt_pct.Text", "Mains power"),
    ("batt_state.Text", "This machine has no battery"),
    ("bios.Text", "Restart into BIOS"),
    ("bt_devices.Text", "No devices found yet"),
    ("bt_scan.Text", "Look for devices"),
    ("bt_title.Text", "Bluetooth"),
    ("btd_connect.Text", "Connect"),
    ("btd_disconnect.Text", "Disconnect"),
    ("btd_forget.Text", "Remove"),
    ("btd_pair.Text", "Pair"),
    ("button_ac.Text", "Sleep"),
    ("button_dc.Text", "Sleep"),
    ("critical_at.Text", "5%"),
    ("critical_do.Text", "Hibernate"),
    ("defaults.Text", "Restore defaults"),
    ("disk_back.Text", "Back"),
    ("disk_bkey.Text", "Make a recovery key"),
    ("disk_cancel.Text", "Cancel"),
    ("disk_go.Text", "Start encrypting"),
    ("disk_newkey.Text", "New recovery key"),
    ("disk_off.Text", "Turn off encryption"),
    ("disk_on.Text", "Turn on encryption"),
    ("disk_pass.Text", "Password"),
    ("disk_pass2.Text", "Type it again"),
    ("disk_qr.Text", "The recovery key's QR"),
    ("disk_restart.Text", "Restart"),
    ("door_cmd.Text", "ssh root@192.168.0.113"),
    ("door_host.Text", "The first time, ssh asks about a fingerprint: it must be SHA256:"),
    ("door_keys.Text", "Use SSH keys"),
    ("door_line0.Text", "Off"),
    ("door_line1.Text", "Turn it on to let a helper in: they ask, and you press Allow on this screen"),
    ("door_out.Text", "Put them out now"),
    ("door_tell.Text", "Tell the helper to type this on their own computer"),
    ("form.Title", "Phai Settings"),
    ("go_display.Text", "Display\nResolution, scale and text"),
    ("go_power.Text", "Power & battery\nSleep, screen off and battery"),
    ("go_programs.Text", "Installed programs\nInstall, remove and rename"),
    ("go_users.Text", "Users\nPeople on this computer and passwords"),
    ("h_net.Text", "Network\nNot connected"),
    ("h_themes.Text", "Personalize your device"),
    ("h_upd.Text", "Phai Update\nUp to date"),
    ("head_ac.Text", "Plugged in"),
    ("head_dc.Text", "On battery"),
    ("install_new.Text", "Install a program"),
    ("job_cancel.Text", "Cancel the chosen job"),
    ("jobs.Text", "No jobs waiting"),
    ("kb_layout.Text", "Kedmanee\nPattachote"),
    ("key_kept.Text", "I have kept it"),
    ("key_note.Text", "Write these digits down, photograph the QR or save it on a USB drive, and keep it apart from the machine: it opens the disk if the password is forgotten"),
    ("key_usb.Text", "Save to USB"),
    ("lbl_btbat.Text", "Battery"),
    ("lbl_button.Text", "Pressing the power button"),
    ("lbl_chime.Text", "System sounds"),
    ("lbl_color.Text", "Colour"),
    ("lbl_crit.Text", "At"),
    ("lbl_dim_first.Text", "Dim the screen before it turns off"),
    ("lbl_dock_hide.Text", "Hide the Dock when a window is maximized"),
    ("lbl_fonts.Text", "See, install and remove fonts"),
    ("lbl_ink.Text", "Ink"),
    ("lbl_kb.Text", "Thai keyboard"),
    ("lbl_keep_full.Text", "Keep the screen on for full screen"),
    ("lbl_lid.Text", "Closing the lid"),
    ("lbl_lk_accent.Text", "Accent colour"),
    ("lbl_lk_bg.Text", "Background"),
    ("lbl_lk_col.Text", "Colours"),
    ("lbl_lk_fit.Text", "Lay the picture"),
    ("lbl_lk_frompic.Text", "Accent from the background picture"),
    ("lbl_lk_glass.Text", "Glass see-through"),
    ("lbl_lk_kind.Text", "Background is"),
    ("lbl_lk_mode.Text", "Mode"),
    ("lbl_lk_pics.Text", "Pictures in your Pictures folder"),
    ("lbl_lk_plain.Text", "Plain colour"),
    ("lbl_lk_wind.Text", "The wallpaper moves"),
    ("lbl_lk_window.Text", "Window colour"),
    ("lbl_lock.Text", "Lock the screen after"),
    ("lbl_low.Text", "Warn at"),
    ("lbl_mode.Text", "Power mode"),
    ("lbl_mute.Text", "Mute"),
    ("lbl_off.Text", "Turn off the screen after"),
    ("lbl_often.Text", "Often used"),
    ("lbl_paper.Text", "Paper"),
    ("lbl_power.Text", "Shut down and sign out"),
    ("lbl_quality.Text", "Quality"),
    ("lbl_saver_at.Text", "Battery saver at"),
    ("lbl_saver_dim.Text", "Lower brightness in saver"),
    ("lbl_saver_now.Text", "Battery saver now"),
    ("lbl_scale.Text", "Scale"),
    ("lbl_shutdown.Text", "Sound at shutdown"),
    ("lbl_sides.Text", "Both sides"),
    ("lbl_size.Text", "Resolution and refresh rate"),
    ("lbl_sleep.Text", "Sleep after"),
    ("lbl_sound.Text", "Volume"),
    ("lbl_startup.Text", "Sound at start"),
    ("lbl_switch.Text", "Switch language: press ~ (left of 1) or click ไทย/EN on the menu bar"),
    ("lbl_text.Text", "Text size"),
    ("lbl_upd.Text", "Look for new versions and tell me"),
    ("lbl_wake_lock.Text", "Ask for the password on wake"),
    ("lbl_win.Text", "Windows opening and closing"),
    ("lbl_wine.Text", "Drawn on Phai's screen (Wayland)"),
    ("lid_ac.Text", "Sleep"),
    ("lid_dc.Text", "Sleep"),
    ("lk_a_auto.Text", "Theme's"),
    ("lk_back.Text", "‹ Personalize"),
    ("lk_fit.Text", "Fill\nFit\nStretch\nCentre"),
    ("lk_go_bg.Text", "Lake  ›"),
    ("lk_go_col.Text", "Dark · Bamboo Grove  ›"),
    ("lk_kind.Text", "Phai's\nYours\nPlain"),
    ("lk_mode.Text", "Light\nDark\nBy the time"),
    ("lk_nopics.Text", "No PNG or JPEG pictures in the Pictures folder"),
    ("lk_ours.Text", "Phai's pictures"),
    ("lk_sets.Text", "Choose a set"),
    ("lk_shown.Text", "On the screen"),
    ("lk_themes.Text", "Theme colours"),
    ("lk_tmode.Text", "Light\nDark\nBy the time"),
    ("lk_w_auto.Text", "Theme's"),
    ("lock.Text", "5 min"),
    ("logout.Text", "Sign out"),
    ("low_at.Text", "10%"),
    ("machine_newname.Text", "New name"),
    ("machine_rename.Text", "Rename"),
    ("machine_rename_no.Text", "Cancel"),
    ("machine_rename_ok.Text", "Rename"),
    ("mode_ac.Text", "Balanced"),
    ("mode_dc.Text", "Balanced"),
    ("new_name.Text", "New name"),
    ("off_ac.Text", "10 min"),
    ("off_dc.Text", "10 min"),
    ("office_addr.Text", "Or type the server's address"),
    ("office_find.Text", "Search again"),
    ("office_join.Text", "Join"),
    ("office_leave.Text", "Leave the office"),
    ("office_pin.Text", "6-digit PIN"),
    ("open_center.Text", "Install Windows programs"),
    ("open_fonts.Text", "Open Fonts"),
    ("open_keys.Text", "SSH keys"),
    ("open_update.Text", "See updates in the Program Center"),
    ("open_users.Text", "Manage this computer's users"),
    ("p_devices.Text", "Bluetooth & devices"),
    ("p_home.Text", "Home"),
    ("p_look.Text", "Personalize"),
    ("p_network.Text", "Network & internet"),
    ("p_programs.Text", "Programs"),
    ("p_system.Text", "System"),
    ("p_time.Text", "Time and language"),
    ("p_update.Text", "Phai Update"),
    ("p_users.Text", "Accounts and security"),
    ("person.Text", "User"),
    ("person_sub.Text", "Owner of this computer"),
    ("power_defaults.Text", "Restore defaults"),
    ("pr_color.Text", "-"),
    ("pr_default.Text", "Make default"),
    ("pr_paper.Text", "-"),
    ("pr_quality.Text", "-"),
    ("pr_remove.Text", "Remove"),
    ("pr_sides.Text", "-"),
    ("pr_test.Text", "Print a test page"),
    ("print_add.Text", "Add by address"),
    ("print_addr.Text", "Or type a printer's address, e.g. 192.168.1.40"),
    ("print_find.Text", "Look again"),
    ("printers.Text", "No printers yet: look again, or type a printer's address"),
    ("r_about.Text", "About\nName, model, memory and system version"),
    ("r_apps.Text", "Installed programs\nInstall, remove and rename"),
    ("r_bt.Text", "Bluetooth\nHeadphones, speakers, mice, keyboards and phones"),
    ("r_disk.Text", "Disk encryption\nKeep your data safe if the machine or its disk is lost"),
    ("r_display.Text", "Display\nResolution, scale and text"),
    ("r_office.Text", "Office\nJoin your workplace's Phai Server"),
    ("r_power.Text", "Power & battery\nSleep, screen off and battery"),
    ("r_print.Text", "Printers\nAdd printers, test pages and print jobs"),
    ("r_sound.Text", "Sound\nVolume and mute"),
    ("r_ssh.Text", "Let a helper in\nThey ask, and you press Allow on this screen"),
    ("r_users.Text", "Users\nPeople on this computer and passwords"),
    ("r_windows.Text", "Windows programs\nRun .exe programs on Phai with Saphan Phai"),
    ("refresh.Text", "Fit to screen"),
    ("rename.Text", "Rename"),
    ("restart.Text", "Restart"),
    ("saver_at.Text", "20%"),
    ("screen.Text", "Fit to screen"),
    ("search.Text", "Search settings"),
    ("sec_batt.Text", "Battery"),
    ("sec_bta.Text", "This computer's Bluetooth adapter"),
    ("sec_display.Text", "Display"),
    ("sec_dock.Text", "Dock"),
    ("sec_find.Text", "Servers on this network"),
    ("sec_jobs.Text", "Waiting to print"),
    ("sec_kb.Text", "Keyboard"),
    ("sec_key.Text", "Recovery key"),
    ("sec_pass.Text", "The disk's password"),
    ("sec_plan.Text", "Screen, sleep and buttons"),
    ("sec_prefs.Text", "This machine's printing"),
    ("sec_ssh_keys.Text", "Keys that may come in"),
    ("sec_ssh_step.Text", "Confirm with your password"),
    ("sec_text.Text", "Text"),
    ("sec_use.Text", "While in use"),
    ("sec_wifi.Text", "Wi-Fi"),
    ("servers.Text", "No server found on this network yet"),
    ("shutdown.Text", "Shut down"),
    ("sleep_ac.Text", "30 min"),
    ("sleep_dc.Text", "30 min"),
    ("ssh_add.Text", "Add from file"),
    ("ssh_back.Text", "Cancel"),
    ("ssh_drive.Text", "No USB drive"),
    ("ssh_go.Text", "Confirm"),
    ("ssh_home.Text", "Back"),
    ("ssh_host.Text", "This computer's fingerprint: made when first turned on"),
    ("ssh_keys.Text", "No keys yet: make a new one, or add one from a .pub file"),
    ("ssh_line0.Text", "Off: nobody can come into this computer by SSH"),
    ("ssh_line1.Text", "Turn it on while a helper looks after this computer: by key only. Turn it off when done"),
    ("ssh_make.Text", "Make a key"),
    ("ssh_pass.Text", "Your password"),
    ("ssh_phrase.Text", "Key's passphrase"),
    ("ssh_phrase2.Text", "Type it again"),
    ("ssh_phrase_note.Text", "Opens the key on the drive, 8 or more characters. Not kept here: keep the drive safe"),
    ("ssh_pubs.Text", "No .pub file on the USB drives in this computer"),
    ("ssh_remove.Text", "Remove"),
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
pub const OWN_CSS: &str = "#batt_pct { font-weight: bold }\n#pr_name { font-weight: bold }\n#bt_title { font-weight: bold }\n#btd_name { font-weight: bold }\n#ask_title { font-weight: bold }\n#ask_num { font-weight: bold }\n#key_text { font-weight: bold }\n#key_text2 { font-weight: bold }\n#door_line0 { font-weight: bold }\n#door_cmd { font-weight: bold }\n#ssh_line0 { font-weight: bold }\n";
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
    fn page_devices(&mut self, sender: &Control) {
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
    fn page_update(&mut self, sender: &Control) {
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
    fn machine_rename(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn machine_rename_ok(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_apps(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_display(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_people(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_power(&mut self, sender: &Control) {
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
    fn open_keys(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn wine_wayland(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_update(&mut self, sender: &Control) {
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
    fn dock_hide(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn volume_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_mute(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_chimes(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_startup(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn sound_shutdown(&mut self, sender: &Control) {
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
    fn bios(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn layout_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn update_look(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_fonts(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn windows_anim(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn look_pick(&mut self, sender: &Control) {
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
    fn saver_now(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn power_changed(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn power_defaults(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn print_find(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn print_add(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pr_default(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pr_test(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pr_remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pr_prefs(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn job_cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn bt_power(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn bt_scan(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn btd_pair(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn btd_connect(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn btd_disconnect(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn btd_forget(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ask_yes(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ask_no(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_sound(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_about(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_ssh(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_bt(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_print(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_windows(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_office(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn go_back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_disk(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_on(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_off(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_newkey(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_bkey(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn key_usb(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn key_kept(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_go(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn disk_back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn door_switch(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn door_out(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_keys_part(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_home(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_switch(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_make(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_add(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_remove(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_go(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn ssh_back(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ControlPanelEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page_home" => events.page_home(c),
        "page_system" => events.page_system(c),
        "page_devices" => events.page_devices(c),
        "page_network" => events.page_network(c),
        "page_look" => events.page_look(c),
        "page_programs" => events.page_programs(c),
        "page_users" => events.page_users(c),
        "page_time" => events.page_time(c),
        "page_update" => events.page_update(c),
        "wifi_power" => events.wifi_power(c),
        "wifi_scan" => events.wifi_scan(c),
        "wifi_join" => events.wifi_join(c),
        "wifi_leave" => events.wifi_leave(c),
        "wifi_forget" => events.wifi_forget(c),
        "machine_rename" => events.machine_rename(c),
        "machine_rename_ok" => events.machine_rename_ok(c),
        "page_apps" => events.page_apps(c),
        "page_display" => events.page_display(c),
        "page_people" => events.page_people(c),
        "page_power" => events.page_power(c),
        "install_new" => events.install_new(c),
        "uninstall" => events.uninstall(c),
        "rename" => events.rename(c),
        "open_users" => events.open_users(c),
        "open_keys" => events.open_keys(c),
        "wine_wayland" => events.wine_wayland(c),
        "open_update" => events.open_update(c),
        "defaults" => events.defaults(c),
        "screen_changed" => events.screen_changed(c),
        "refresh_changed" => events.refresh_changed(c),
        "scale_changed" => events.scale_changed(c),
        "text_size_changed" => events.text_size_changed(c),
        "dock_hide" => events.dock_hide(c),
        "volume_changed" => events.volume_changed(c),
        "sound_mute" => events.sound_mute(c),
        "sound_chimes" => events.sound_chimes(c),
        "sound_startup" => events.sound_startup(c),
        "sound_shutdown" => events.sound_shutdown(c),
        "restart" => events.restart(c),
        "shutdown" => events.shutdown(c),
        "logout" => events.logout(c),
        "bios" => events.bios(c),
        "layout_changed" => events.layout_changed(c),
        "update_look" => events.update_look(c),
        "open_fonts" => events.open_fonts(c),
        "windows_anim" => events.windows_anim(c),
        "look_pick" => events.look_pick(c),
        "office_find" => events.office_find(c),
        "office_join" => events.office_join(c),
        "office_leave" => events.office_leave(c),
        "saver_now" => events.saver_now(c),
        "power_changed" => events.power_changed(c),
        "power_defaults" => events.power_defaults(c),
        "print_find" => events.print_find(c),
        "print_add" => events.print_add(c),
        "pr_default" => events.pr_default(c),
        "pr_test" => events.pr_test(c),
        "pr_remove" => events.pr_remove(c),
        "pr_prefs" => events.pr_prefs(c),
        "job_cancel" => events.job_cancel(c),
        "bt_power" => events.bt_power(c),
        "bt_scan" => events.bt_scan(c),
        "btd_pair" => events.btd_pair(c),
        "btd_connect" => events.btd_connect(c),
        "btd_disconnect" => events.btd_disconnect(c),
        "btd_forget" => events.btd_forget(c),
        "ask_yes" => events.ask_yes(c),
        "ask_no" => events.ask_no(c),
        "page_sound" => events.page_sound(c),
        "page_about" => events.page_about(c),
        "page_ssh" => events.page_ssh(c),
        "page_bt" => events.page_bt(c),
        "page_print" => events.page_print(c),
        "page_windows" => events.page_windows(c),
        "page_office" => events.page_office(c),
        "go_back" => events.go_back(c),
        "page_disk" => events.page_disk(c),
        "disk_on" => events.disk_on(c),
        "disk_off" => events.disk_off(c),
        "disk_newkey" => events.disk_newkey(c),
        "disk_bkey" => events.disk_bkey(c),
        "disk_cancel" => events.disk_cancel(c),
        "key_usb" => events.key_usb(c),
        "key_kept" => events.key_kept(c),
        "disk_go" => events.disk_go(c),
        "disk_back" => events.disk_back(c),
        "door_switch" => events.door_switch(c),
        "door_out" => events.door_out(c),
        "ssh_keys_part" => events.ssh_keys_part(c),
        "ssh_home" => events.ssh_home(c),
        "ssh_switch" => events.ssh_switch(c),
        "ssh_make" => events.ssh_make(c),
        "ssh_add" => events.ssh_add(c),
        "ssh_remove" => events.ssh_remove(c),
        "ssh_go" => events.ssh_go(c),
        "ssh_back" => events.ssh_back(c),
        _ => {}
    }
}
