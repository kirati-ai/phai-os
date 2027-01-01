// Made by Phai Studio from server_manager.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "ServerManager",
    title: "จัดการเซิร์ฟเวอร์ไผ่ · Phai Server Manager",
    size: [860, 540],
    controls: &[
        Control { kind: Kind::Button, id: "overview", text: "ภาพรวม", bounds: [10, 16, 200, 38], anchor: 3, class: "nav", image: "ok", font_size: 0, bold: false, on_click: "page_overview" },
        Control { kind: Kind::Button, id: "perf", text: "ประสิทธิภาพ", bounds: [10, 60, 200, 38], anchor: 3, class: "nav", image: "memory", font_size: 0, bold: false, on_click: "page_perf" },
        Control { kind: Kind::Button, id: "services", text: "เพิ่มบริการ", bounds: [10, 104, 200, 38], anchor: 3, class: "nav", image: "add", font_size: 0, bold: false, on_click: "page_services" },
        Control { kind: Kind::Button, id: "network", text: "เครือข่าย", bounds: [10, 148, 200, 38], anchor: 3, class: "nav", image: "network", font_size: 0, bold: false, on_click: "page_network" },
        Control { kind: Kind::Button, id: "name_time", text: "ชื่อเครื่องและเวลา", bounds: [10, 192, 200, 38], anchor: 3, class: "nav", image: "clock", font_size: 0, bold: false, on_click: "page_name_time" },
        Control { kind: Kind::Button, id: "users", text: "ผู้ใช้และ SSH", bounds: [10, 236, 200, 38], anchor: 3, class: "nav", image: "user", font_size: 0, bold: false, on_click: "page_users" },
        Control { kind: Kind::Button, id: "backup", text: "สำรองข้อมูล", bounds: [10, 280, 200, 38], anchor: 3, class: "nav", image: "backup", font_size: 0, bold: false, on_click: "page_backup" },
        Control { kind: Kind::Button, id: "update", text: "อัปเดต", bounds: [10, 324, 200, 38], anchor: 3, class: "nav", image: "update", font_size: 0, bold: false, on_click: "page_update" },
        Control { kind: Kind::Button, id: "power", text: "พลังงาน", bounds: [10, 368, 200, 38], anchor: 3, class: "nav", image: "power", font_size: 0, bold: false, on_click: "page_power" },
        Control { kind: Kind::Button, id: "office", text: "ออฟฟิศ", bounds: [10, 412, 200, 38], anchor: 3, class: "nav", image: "share", font_size: 0, bold: false, on_click: "page_office" },
        Control { kind: Kind::Button, id: "shares", text: "แชร์ไฟล์", bounds: [10, 456, 200, 38], anchor: 3, class: "nav", image: "folder", font_size: 0, bold: false, on_click: "page_shares" },
        Control { kind: Kind::Panel, id: "divider", text: "", bounds: [220, 10, 1, 520], anchor: 11, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "title", text: "ภาพรวม", bounds: [236, 17, 600, 36], anchor: 7, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "page", text: "", bounds: [236, 70, 600, 460], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "intro", text: "", bounds: [236, 60, 600, 24], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "status", text: "", bounds: [236, 66, 600, 86], anchor: 7, class: "card flat", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "status_ok", text: "", bounds: [258, 97, 24, 24], anchor: 3, class: "success", image: "ok", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "status_warn", text: "", bounds: [258, 97, 24, 24], anchor: 3, class: "warning", image: "warning", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Picture, id: "status_bad", text: "", bounds: [258, 97, 24, 24], anchor: 3, class: "danger", image: "error", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "word_ok", text: "ปกติ", bounds: [294, 86, 150, 46], anchor: 3, class: "success", image: "", font_size: 24, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "word_warn", text: "เตือน", bounds: [294, 86, 150, 46], anchor: 3, class: "warning", image: "", font_size: 24, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "word_bad", text: "ไม่ทราบ", bounds: [294, 86, 150, 46], anchor: 3, class: "danger", image: "", font_size: 24, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "status_sub", text: "ทุกบริการทำงานตามปกติ", bounds: [450, 98, 370, 24], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "facts", text: "กำลังอ่านข้อมูลเครื่อง…", bounds: [236, 166, 600, 340], anchor: 15, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "rows", text: "ยังไม่มี", bounds: [236, 92, 600, 360], anchor: 15, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "name_rows", text: "", bounds: [236, 70, 600, 110], anchor: 7, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "roles", text: "ถาม phaid ไม่ได้", bounds: [236, 92, 600, 232], anchor: 7, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "role_toggle", text: "เปิดใช้", bounds: [236, 336, 220, 36], anchor: 3, class: "primary", image: "", font_size: 0, bold: false, on_click: "role_toggle" },
        Control { kind: Kind::Label, id: "share_how", text: "", bounds: [236, 86, 600, 24], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "shares_list", text: "ยังไม่มีโฟลเดอร์ที่แชร์", bounds: [236, 166, 600, 330], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "office_none", text: "phai-link ไม่ได้ทำงานบนเครื่องนี้ เครื่องอื่นจึงยังเข้าร่วมออฟฟิศไม่ได้", bounds: [236, 66, 600, 24], anchor: 7, class: "warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "pin_card", text: "", bounds: [236, 94, 600, 104], anchor: 7, class: "card flat", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pin", text: "000 000", bounds: [260, 102, 330, 54], anchor: 3, class: "success", image: "", font_size: 30, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "pin_left", text: "ใช้ได้อีก 10 นาที · ใช้ได้ครั้งเดียว", bounds: [260, 158, 300, 26], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pin_wrong", text: "", bounds: [566, 158, 250, 26], anchor: 6, class: "warning right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "pin_none", text: "ยังไม่ได้เปิดรับเครื่องใหม่", bounds: [260, 110, 560, 32], anchor: 7, class: "", image: "", font_size: 15, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "pin_how", text: "กด เปิดรับเครื่องใหม่ แล้วบอก PIN ที่ขึ้นตรงนี้กับคนที่เครื่องนั้น", bounds: [260, 150, 560, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "machines_head", text: "เครื่องในออฟฟิศ", bounds: [236, 262, 600, 28], anchor: 7, class: "", image: "", font_size: 11, bold: true, on_click: "" },
        Control { kind: Kind::List, id: "machines", text: "ยังไม่มีเครื่องเข้าร่วม", bounds: [236, 294, 600, 206], anchor: 15, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "cpu_card", text: "", bounds: [236, 64, 293, 213], anchor: 3, class: "card flat share-0-0-30-30", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "cpu_title", text: "ซีพียู", bounds: [252, 76, 120, 22], anchor: 3, class: "dim share-0-0-0-0", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "cpu_now", text: "-", bounds: [383, 74, 130, 30], anchor: 3, class: "right share-30-0-30-0", image: "", font_size: 18, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "cpu_sub", text: "", bounds: [252, 106, 261, 18], anchor: 3, class: "dim share-0-0-30-0", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Chart, id: "cpu_graph", text: "กำลังวัด…", bounds: [252, 126, 261, 139], anchor: 3, class: "share-0-0-30-30", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "mem_card", text: "", bounds: [543, 64, 293, 213], anchor: 3, class: "card flat share-30-0-60-30", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "mem_title", text: "หน่วยความจำ", bounds: [559, 76, 120, 22], anchor: 3, class: "dim share-30-0-30-0", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "mem_now", text: "-", bounds: [690, 74, 130, 30], anchor: 3, class: "right share-60-0-60-0", image: "", font_size: 18, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "mem_sub", text: "", bounds: [559, 106, 261, 18], anchor: 3, class: "dim share-30-0-60-0", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Chart, id: "mem_graph", text: "กำลังวัด…", bounds: [559, 126, 261, 139], anchor: 3, class: "share-30-0-60-30", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "net_card", text: "", bounds: [236, 291, 293, 213], anchor: 3, class: "card flat share-0-30-30-60", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "net_title", text: "เครือข่าย", bounds: [252, 303, 120, 22], anchor: 3, class: "dim share-0-30-0-30", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "net_now", text: "-", bounds: [383, 301, 130, 30], anchor: 3, class: "right share-30-30-30-30", image: "", font_size: 18, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "net_sub", text: "", bounds: [252, 333, 130, 18], anchor: 3, class: "dim share-0-30-15-30", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "net_sub2", text: "", bounds: [383, 333, 130, 18], anchor: 3, class: "dim share-15-30-30-30", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Chart, id: "net_graph", text: "กำลังวัด…", bounds: [252, 353, 261, 139], anchor: 3, class: "share-0-30-30-60", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Panel, id: "disk_card", text: "", bounds: [543, 291, 293, 213], anchor: 3, class: "card flat share-30-30-60-60", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk_title", text: "ดิสก์", bounds: [559, 303, 120, 22], anchor: 3, class: "dim share-30-30-30-30", image: "", font_size: 10, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "disk_now", text: "-", bounds: [690, 301, 130, 30], anchor: 3, class: "right share-60-30-60-30", image: "", font_size: 18, bold: true, on_click: "" },
        Control { kind: Kind::Label, id: "disk_sub", text: "", bounds: [559, 333, 130, 18], anchor: 3, class: "dim share-30-30-45-30", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "disk_sub2", text: "", bounds: [690, 333, 130, 18], anchor: 3, class: "dim share-45-30-60-30", image: "", font_size: 9, bold: false, on_click: "" },
        Control { kind: Kind::Chart, id: "disk_graph", text: "กำลังวัด…", bounds: [559, 353, 261, 139], anchor: 3, class: "share-30-30-60-60", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "note", text: "", bounds: [236, 512, 600, 22], anchor: 13, class: "warning", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "backup_now", text: "สำรองตอนนี้", bounds: [236, 464, 170, 38], anchor: 9, class: "primary", image: "", font_size: 0, bold: false, on_click: "backup_now" },
        Control { kind: Kind::Button, id: "restart", text: "เริ่มเครื่องใหม่", bounds: [236, 140, 200, 42], anchor: 3, class: "primary owner", image: "restart", font_size: 0, bold: false, on_click: "restart" },
        Control { kind: Kind::Button, id: "shutdown", text: "ปิดเครื่อง", bounds: [456, 140, 200, 42], anchor: 3, class: "owner", image: "power", font_size: 0, bold: false, on_click: "shutdown" },
        Control { kind: Kind::Button, id: "bios", text: "เริ่มใหม่เข้า BIOS", bounds: [236, 198, 200, 42], anchor: 3, class: "owner", image: "settings", font_size: 0, bold: false, on_click: "bios" },
        Control { kind: Kind::Label, id: "bios_note", text: "เครื่องจะรอที่หน้า BIOS จนมีคนกดออกที่เครื่อง ระหว่างนั้นทุกบริการหยุด", bounds: [236, 246, 600, 22], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "pin_new", text: "เปิดรับเครื่องใหม่", bounds: [236, 212, 200, 38], anchor: 3, class: "primary", image: "add", font_size: 0, bold: false, on_click: "pin_new" },
        Control { kind: Kind::Button, id: "pin_cancel", text: "ปิดรับ", bounds: [446, 212, 130, 38], anchor: 3, class: "", image: "close", font_size: 0, bold: false, on_click: "pin_cancel" },
        Control { kind: Kind::Button, id: "share_toggle", text: "เปิดแชร์ไฟล์", bounds: [236, 116, 190, 36], anchor: 3, class: "primary", image: "folder", font_size: 0, bold: false, on_click: "share_toggle" },
        Control { kind: Kind::Label, id: "tools", text: "โปรแกรมจัดการของแต่ละบริการ", bounds: [236, 392, 600, 26], anchor: 9, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "open_dhcp", text: "แจกที่อยู่ไผ่", bounds: [236, 424, 136, 38], anchor: 9, class: "", image: "share", font_size: 0, bold: false, on_click: "open_dhcp" },
        Control { kind: Kind::Button, id: "open_dns", text: "ชื่อเครื่องไผ่", bounds: [380, 424, 136, 38], anchor: 9, class: "", image: "list", font_size: 0, bold: false, on_click: "open_dns" },
        Control { kind: Kind::Button, id: "open_web", text: "เว็บเซิร์ฟเวอร์ไผ่", bounds: [524, 424, 168, 38], anchor: 9, class: "", image: "web", font_size: 0, bold: false, on_click: "open_web" },
        Control { kind: Kind::Button, id: "open_sql", text: "ฐานข้อมูลไผ่", bounds: [700, 424, 136, 38], anchor: 9, class: "", image: "disk", font_size: 0, bold: false, on_click: "open_sql" },
        Control { kind: Kind::Button, id: "open_mail", text: "จดหมายไผ่", bounds: [236, 470, 136, 38], anchor: 9, class: "", image: "mail", font_size: 0, bold: false, on_click: "open_mail" },
        Control { kind: Kind::Button, id: "open_vpn", text: "ทางเข้าออฟฟิศ", bounds: [380, 470, 168, 38], anchor: 9, class: "", image: "home", font_size: 0, bold: false, on_click: "open_vpn" },
        Control { kind: Kind::Button, id: "open_print", text: "งานพิมพ์ไผ่", bounds: [556, 470, 136, 38], anchor: 9, class: "", image: "printer", font_size: 0, bold: false, on_click: "open_print" },
        Control { kind: Kind::Button, id: "open_cert", text: "ใบรับรองไผ่", bounds: [700, 470, 136, 38], anchor: 9, class: "", image: "key", font_size: 0, bold: false, on_click: "open_cert" },
        Control { kind: Kind::Button, id: "open_net", text: "เครือข่ายไผ่", bounds: [236, 470, 200, 38], anchor: 9, class: "", image: "network", font_size: 0, bold: false, on_click: "open_net" },
        Control { kind: Kind::Button, id: "open_fw", text: "ไฟร์วอลล์ไผ่", bounds: [448, 470, 200, 38], anchor: 9, class: "", image: "shield", font_size: 0, bold: false, on_click: "open_fw" },
        Control { kind: Kind::Button, id: "open_clock", text: "นาฬิกาไผ่", bounds: [236, 470, 200, 38], anchor: 9, class: "", image: "clock", font_size: 0, bold: false, on_click: "open_clock" },
        Control { kind: Kind::Button, id: "open_ssh", text: "รีโมทคำสั่งไผ่", bounds: [448, 470, 200, 38], anchor: 9, class: "", image: "people", font_size: 0, bold: false, on_click: "open_ssh" },
        Control { kind: Kind::Button, id: "open_cron", text: "ตั้งเวลาไผ่", bounds: [448, 470, 200, 38], anchor: 9, class: "", image: "clock", font_size: 0, bold: false, on_click: "open_cron" },
        Control { kind: Kind::Button, id: "open_dir", text: "ไดเรกทอรีไผ่", bounds: [436, 116, 190, 36], anchor: 3, class: "", image: "people", font_size: 0, bold: false, on_click: "open_dir" },
        Control { kind: Kind::Button, id: "open_keys", text: "กุญแจ SSH", bounds: [236, 470, 200, 38], anchor: 9, class: "owner", image: "key", font_size: 0, bold: false, on_click: "open_keys" },
        Control { kind: Kind::Label, id: "rename_title", text: "เปลี่ยนชื่อเครื่อง", bounds: [236, 196, 600, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Edit, id: "new_hostname", text: "ภาษาอังกฤษตัวเล็ก ตัวเลข และ - เช่น office-2", bounds: [236, 226, 340, 36], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "rename_host", text: "เปลี่ยนชื่อ", bounds: [586, 226, 150, 36], anchor: 3, class: "primary", image: "edit", font_size: 0, bold: false, on_click: "rename_host" },
        Control { kind: Kind::Label, id: "rename_hint", text: "โปรแกรมและเครื่องในออฟฟิศที่ใช้ชื่อเดิมต้องเปลี่ยนเป็นชื่อใหม่ด้วย", bounds: [236, 272, 600, 26], anchor: 7, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("backup.Text", "Backup"),
    ("backup_now.Text", "Back up now"),
    ("bios.Text", "Restart into BIOS"),
    ("bios_note.Text", "The machine waits there until someone leaves its setup; every service stops meanwhile"),
    ("cpu_graph.Text", "Measuring…"),
    ("cpu_title.Text", "CPU"),
    ("disk_graph.Text", "Measuring…"),
    ("disk_title.Text", "Disk"),
    ("facts.Text", "Reading the machine…"),
    ("form.Title", "Phai Server Manager"),
    ("machines.Text", "No machine has joined yet"),
    ("machines_head.Text", "Machines in the office"),
    ("mem_graph.Text", "Measuring…"),
    ("mem_title.Text", "Memory"),
    ("name_time.Text", "Name and time"),
    ("net_graph.Text", "Measuring…"),
    ("net_title.Text", "Network"),
    ("network.Text", "Network"),
    ("new_hostname.Text", "Lower-case letters, digits and -, e.g. office-2"),
    ("office.Text", "Office"),
    ("office_none.Text", "phai-link is not running here, so other machines cannot join the office yet"),
    ("open_cert.Text", "Certificates"),
    ("open_clock.Text", "Phai Clock"),
    ("open_cron.Text", "Phai Schedule"),
    ("open_dhcp.Text", "Phai DHCP"),
    ("open_dir.Text", "Phai Directory"),
    ("open_dns.Text", "Phai DNS"),
    ("open_fw.Text", "Phai Firewall"),
    ("open_keys.Text", "SSH keys"),
    ("open_mail.Text", "Phai Mail"),
    ("open_net.Text", "Phai Network"),
    ("open_print.Text", "Phai Print"),
    ("open_sql.Text", "Phai SQL"),
    ("open_ssh.Text", "Phai SSH"),
    ("open_vpn.Text", "Phai VPN"),
    ("open_web.Text", "Phai Web"),
    ("overview.Text", "Overview"),
    ("perf.Text", "Performance"),
    ("pin.Text", "000 000"),
    ("pin_cancel.Text", "Stop accepting"),
    ("pin_how.Text", "Press Take new machines, then tell the person at that machine the PIN shown here"),
    ("pin_left.Text", "Good for 10 more minutes · once only"),
    ("pin_new.Text", "Accept new machines"),
    ("pin_none.Text", "Not taking new machines"),
    ("power.Text", "Power"),
    ("rename_hint.Text", "Programs and machines that use the old name must change to the new one"),
    ("rename_host.Text", "Rename"),
    ("rename_title.Text", "Rename this machine"),
    ("restart.Text", "Restart"),
    ("role_toggle.Text", "Turn on"),
    ("roles.Text", "Cannot ask phaid"),
    ("rows.Text", "None yet"),
    ("services.Text", "Add services"),
    ("share_toggle.Text", "Turn on file sharing"),
    ("shares.Text", "File sharing"),
    ("shares_list.Text", "No folder is shared yet"),
    ("shutdown.Text", "Shut down"),
    ("status_sub.Text", "Every service is running"),
    ("title.Text", "Overview"),
    ("tools.Text", "Each service's own program"),
    ("update.Text", "Updates"),
    ("users.Text", "Users and SSH"),
    ("word_bad.Text", "Unknown"),
    ("word_ok.Text", "OK"),
    ("word_warn.Text", "Warning"),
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
pub const OWN_CSS: &str = "#word_ok { font-weight: bold }\n#word_warn { font-weight: bold }\n#word_bad { font-weight: bold }\n#pin { font-weight: bold }\n#pin_none { font-weight: bold }\n#machines_head { font-weight: bold }\n#cpu_title { font-weight: bold }\n#cpu_now { font-weight: bold }\n#mem_title { font-weight: bold }\n#mem_now { font-weight: bold }\n#net_title { font-weight: bold }\n#net_now { font-weight: bold }\n#disk_title { font-weight: bold }\n#disk_now { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait ServerManagerEvents {
    fn page_overview(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_perf(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_services(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_network(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_name_time(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_users(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_backup(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_update(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_power(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_office(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn page_shares(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn role_toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn backup_now(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn restart(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn shutdown(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn bios(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pin_new(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn pin_cancel(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn share_toggle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_dhcp(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_dns(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_web(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_sql(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_mail(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_vpn(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_print(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_cert(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_net(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_fw(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_clock(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_ssh(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_cron(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_dir(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn open_keys(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn rename_host(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ServerManagerEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "page_overview" => events.page_overview(c),
        "page_perf" => events.page_perf(c),
        "page_services" => events.page_services(c),
        "page_network" => events.page_network(c),
        "page_name_time" => events.page_name_time(c),
        "page_users" => events.page_users(c),
        "page_backup" => events.page_backup(c),
        "page_update" => events.page_update(c),
        "page_power" => events.page_power(c),
        "page_office" => events.page_office(c),
        "page_shares" => events.page_shares(c),
        "role_toggle" => events.role_toggle(c),
        "backup_now" => events.backup_now(c),
        "restart" => events.restart(c),
        "shutdown" => events.shutdown(c),
        "bios" => events.bios(c),
        "pin_new" => events.pin_new(c),
        "pin_cancel" => events.pin_cancel(c),
        "share_toggle" => events.share_toggle(c),
        "open_dhcp" => events.open_dhcp(c),
        "open_dns" => events.open_dns(c),
        "open_web" => events.open_web(c),
        "open_sql" => events.open_sql(c),
        "open_mail" => events.open_mail(c),
        "open_vpn" => events.open_vpn(c),
        "open_print" => events.open_print(c),
        "open_cert" => events.open_cert(c),
        "open_net" => events.open_net(c),
        "open_fw" => events.open_fw(c),
        "open_clock" => events.open_clock(c),
        "open_ssh" => events.open_ssh(c),
        "open_cron" => events.open_cron(c),
        "open_dir" => events.open_dir(c),
        "open_keys" => events.open_keys(c),
        "rename_host" => events.rename_host(c),
        _ => {}
    }
}
