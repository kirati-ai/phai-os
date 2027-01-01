//! ControlPanel (แผงควบคุม): what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in control_panel_ui.rs, which Phai Studio writes from control_panel.phf.
//!
//! A click becomes what phai-display does ([`Cp`]); main.rs carries it out. What the form shows
//! (the page, its words, the chosen options, the programs) is set on its [`Live`] by [`refresh`].

use crate::control_panel_ui::{clicked, ControlPanelEvents, FORM};
use phai_surface::{Control, Live, Rect, Row};

/// What a click asks phai-display to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cp {
    Page(usize),
    /// เกี่ยวกับเครื่องนี้, a window of its own (about.phf).
    About,
    Size(u16, u16),
    /// The screen's own size, followed when it changes (a VM's window, a monitor plugged in).
    SizeAuto,
    /// How large everything is drawn, in percent; None: from the screen's own size.
    Scale(Option<u16>),
    /// The combo of screen sizes changed: main reads its choice (`Live::chosen_index("screen")`).
    ScreenChanged,
    /// The refresh combo's choice changed (read it from the form).
    RefreshChanged,
    /// The combo of text sizes changed (`Live::chosen_index("text_scale")`).
    ScaleChanged,
    /// Windows open and close: false fading, true pouring into the dock.
    Pour(bool),
    /// The segmented choice of how windows open and close changed (`chosen_index("win_anim")`).
    WinAnim,
    /// The segmented choice of the Thai keyboard changed (`chosen_index("kb_layout")`).
    LayoutChanged,
    /// The text size's slider moved (`Live::value["text_size"]`, 0 is 11 px, 1 is 24 px).
    TextSize,
    /// The sound's slider moved (`Live::value["volume"]`, 0 to 1).
    Volume,
    Layout(u8),
    Mute,
    /// เสียงของระบบ's switch pressed: the person's system sounds on or off (phai-sound on|off).
    Chimes,
    /// เสียงตอนเปิดเครื่อง's switch pressed (phai-sound startup on|off).
    StartupSound,
    /// เสียงตอนปิดเครื่อง's switch pressed (phai-sound shutdown on|off).
    ShutdownSound,
    Users,
    /// กุญแจ SSH ไผ่, the person's own keys
    Keys,
    /// ฟอนต์ (phai-font-manager): the machine's fonts.
    Fonts,
    /// เครือข่ายไผ่ (phai-roles net): each card from DHCP or at a fixed address.
    Network,
    WineWayland,
    /// ซ่อนแถบบนและ Dock เมื่อหน้าต่างเต็มจอ switched.
    DockHide,
    UpdateLook,
    /// The software centre at its update page.
    Update,
    Restart,
    Shutdown,
    /// A restart that stops at the machine's own setup (phai_install::efi::setup_next).
    Bios,
    Logout,
    Defaults,
    /// พลังงานและแบตเตอรี่: a choice or a switch changed (read the page with [`power_from`]); the
    /// battery saver's switch; the page's defaults back.
    PowerChanged,
    SaverNow,
    PowerDefaults,
    /// เครื่องพิมพ์: look on the LAN again; add the address typed; a printer chosen in the list
    /// (ask it how it is); make it the default; print the test page on it; take it away; its
    /// choices changed (read with [`print_prefs_from`]); cancel the job chosen.
    PrintFind,
    PrintAdd,
    PrinterChosen,
    PrintDefault,
    PrintTest,
    PrintRemove,
    PrintPrefs,
    JobCancel,
    /// Wi-Fi: the device on or off, look again, join the chosen network (with the password typed),
    /// leave, forget the chosen network.
    WifiPower,
    WifiScan,
    WifiJoin,
    WifiLeave,
    /// ออฟฟิศ: look for Servers again, join the chosen one (or the address typed) with the PIN,
    /// leave the office.
    OfficeFind,
    OfficeJoin,
    OfficeLeave,
    WifiForget,
    /// บลูทูธ: the adapter on or off (the switch's state read from the form); look for devices or
    /// stop; a device chosen in the list; pair, connect, disconnect or remove the chosen one; the
    /// pairing question answered yes (with the number typed) or no.
    BtPower,
    BtScan,
    BtChosen,
    BtPair,
    BtConnect,
    BtDisconnect,
    BtForget,
    AskYes,
    AskNo,
    /// The page's group, from one of its pages (‹ ระบบ): main reads which from its view ([`parent`]).
    Back,
    /// หน้าแรก's เปลี่ยนชื่อ: the box for the new name shown or put away; the name typed given.
    MachineRename,
    MachineRenameOk,
    /// เข้ารหัสดิสก์: turn it on (a recovery key made and shown first), off (the password asked),
    /// a new recovery key, call a start off, save the key on a USB drive, the key kept, the
    /// password given, a step back.
    DiskOn,
    DiskOff,
    DiskNewKey,
    /// A recovery key for the backups alone, when the disk is not encrypted (docs/backup-format.md 6).
    DiskBackupKey,
    DiskCancel,
    DiskUsb,
    DiskKept,
    DiskGo,
    DiskBack,
    /// การเข้าดูแลเครื่องทาง SSH's buttons (ssh_page.rs carries them out).
    Ssh(crate::ssh_page::SshAct),
    /// ให้ช่างเข้าดูแล (helper_ask.rs).
    Door(crate::helper_ask::DoorAct),
    /// A click spent on a combo (its list opened or closed): nothing more to do.
    Nothing,
    /// One of ปรับแต่ง's controls (personalize.rs carries it out in [`click`] and [`drag`]; main sees
    /// Nothing).
    Look(&'static str),
}

/// The pages: their nav row and name, and the words a search finds them by.
pub const PAGES: [(&str, &str, &str); 21] = [
    ("p_home", "หน้าแรก", "เครื่อง ชื่อ เปลี่ยนชื่อ ธีม"),
    ("r_display", "จอ", "จอ ขนาด ความละเอียด ตัวอักษร ใหญ่ เล็ก ชัด scale dpi รีเฟรช refresh hz display"),
    ("p_network", "เครือข่ายและอินเทอร์เน็ต", "เครือข่าย อินเทอร์เน็ต ไอพี ip wifi สาย network"),
    ("p_look", "ปรับแต่ง", "หน้าตา ธีม theme พื้นหลัง wallpaper ภาพ รูป สี สีหลัก accent มืด สว่าง dark light โหมด กระจก โปร่งใส ป่าไผ่ หน้าต่าง จาง ไหล dock ฟอนต์ font แบบอักษร ตัวหนังสือ"),
    ("r_apps", "โปรแกรมที่ติดตั้ง", "โปรแกรม ติดตั้ง ถอน ลบ แอป app"),
    ("r_users", "ผู้ใช้", "ผู้ใช้ บัญชี รหัสผ่าน คน user"),
    ("p_time", "เวลาและภาษา", "วัน เวลา แป้นพิมพ์ เกษมณี ปัตตะโชติ ภาษา ไทย"),
    ("r_windows", "โปรแกรม Windows", "wine exe วินโดวส์ สะพานไผ่"),
    ("p_update", "อัปเดตไผ่", "อัปเดต ปรับปรุง รุ่น update"),
    ("r_office", "ออฟฟิศ", "เข้าร่วม เซิร์ฟเวอร์ server PIN โดเมน domain ออกจาก องค์กร บริษัท"),
    ("r_power", "พลังงานและแบตเตอรี่", "แบต แบตเตอรี่ พัก พักเครื่อง sleep ปิดจอ จอดับ ฝา ฝาจอ พับจอ ปุ่มเปิดปิด ประหยัด saver โหมด ไฮเบอร์เนต hibernate ชาร์จ"),
    ("r_print", "เครื่องพิมพ์", "พิมพ์ printer print หมึก โทนเนอร์ toner กระดาษ หน้าทดสอบ คิว งานพิมพ์ สองหน้า ipp"),
    ("r_bt", "บลูทูธ", "bluetooth ไร้สาย หูฟัง ลำโพง เมาส์ คีย์บอร์ด แป้นพิมพ์ จอย จอยเกม โทรศัพท์ จับคู่ pair อุปกรณ์"),
    ("r_sound", "เสียง", "เสียง ดัง เบา ปิดเสียง ลำโพง volume sound mute"),
    ("r_about", "เกี่ยวกับเครื่อง", "เกี่ยวกับ ชื่อเครื่อง รุ่น หน่วยความจำ แรม ram ซีพียู cpu หน่วยประมวลผล เวอร์ชัน version linux about"),
    // the groups (Windows Settings' order in the side bar): their pages are rows that lead on
    ("p_system", "ระบบ", "ระบบ ปิดเครื่อง เริ่มใหม่ เริ่มเครื่องใหม่ ออกจากระบบ system"),
    ("p_devices", "บลูทูธและอุปกรณ์", "อุปกรณ์ devices"),
    ("p_programs", "โปรแกรม", "programs"),
    ("p_users", "บัญชีและความปลอดภัย", "บัญชี ความปลอดภัย accounts security"),
    ("r_disk", "เข้ารหัสดิสก์", "เข้ารหัส ดิสก์ ล็อก ปลอดภัย ความปลอดภัย กุญแจ กู้คืน กุญแจกู้คืน รหัสผ่าน encrypt encryption disk recovery luks"),
    ("r_ssh", "ให้ช่างเข้าดูแล", "การเข้าดูแลเครื่องทาง ssh อนุญาต ผู้ช่วย ช่าง ดูแล เข้าเครื่อง รีโมท กุญแจ ลายนิ้วมือ พอร์ต 22 key helper remote root"),
];

/// The groups' pages.
pub const SYSTEM: usize = 15;
pub const DEVICES: usize = 16;
pub const PROGRAMS: usize = 17;
pub const ACCOUNTS: usize = 18;
/// เข้ารหัสดิสก์ (under บัญชีและความปลอดภัย).
pub const DISK: usize = 19;
/// การเข้าดูแลเครื่องทาง SSH (under ระบบ; ssh_page.rs).
pub const SSH: usize = 20;

/// The group a page is in (the side bar's row lit, the title's first part, ‹ back): a page of a
/// group's, its group; a group's or one alone (หน้าแรก, ปรับแต่ง...), itself. One set for both
/// editions (the owner, 2026-12-21: "ต้องเป็นชุดเดียวกัน"): the Server's printers are in บลูทูธและอุปกรณ์ too.
pub fn parent(page: usize, _server: bool) -> usize {
    match page {
        1 | 10 | 13 | 14 | SSH => SYSTEM,
        11 | 12 => DEVICES,
        4 | 7 => PROGRAMS,
        5 | 9 | DISK => ACCOUNTS,
        p => p.min(PAGES.len() - 1),
    }
}

/// Each group's rows (its page's controls besides): a card and its link for each page.
fn rows(ids: &'static [&'static str]) -> impl Iterator<Item = String> {
    ids.iter().flat_map(|r| [format!("c_{}", &r[2..]), r.to_string()])
}
const SYSTEM_ROWS: [&str; 5] = ["r_display", "r_sound", "r_power", "r_about", "r_ssh"];
const DEVICE_ROWS: [&str; 2] = ["r_bt", "r_print"];
const PROGRAM_ROWS: [&str; 2] = ["r_apps", "r_windows"];
const ACCOUNT_ROWS: [&str; 3] = ["r_users", "r_office", "r_disk"];


/// Each page's own controls (the rest of the form is hidden while it shows).
const ON_PAGE: [&[&str]; 21] = [
    &["machine_card", "machine_wall", "machine_name", "machine_model", "machine_rename", "machine_note", "c_net", "h_net", "c_upd", "h_upd", "lbl_often", "c_often0", "c_often1", "c_often2", "c_often3", "go_programs", "go_display", "go_users", "go_power", "h_themes", "h_t0", "h_t1", "h_t2", "h_t3", "h_t4", "h_t5", "defaults"],
    // Look 2 (desktop/docs/look2.md): groups of rows, a slider for the text size, a switch for mute
    &["sec_display", "g_display", "t_res", "lbl_size", "screen", "refresh", "l_display", "t_scale", "lbl_scale", "text_scale", "sec_text", "g_text", "t_text", "lbl_text", "text_now", "text_size", "text_sample", "sec_dock", "g_dock", "t_dock", "lbl_dock_hide", "dock_hide"],
    &["g_net", "t_n0", "t_n1", "t_n2", "line0", "line1", "line2", "open_net", "sec_wifi", "wifi_power", "wifi_scan", "wifi", "wifi_pass", "wifi_join", "wifi_leave", "wifi_forget"],
    // ปรับแต่ง: its three parts' controls are personalize.rs's (MAIN, BACKGROUND, COLOURS)
    &[],
    &["apps_find", "apps"],
    &["g_users", "t_u0", "t_u1", "line0", "line1", "open_users", "open_keys"],
    &["g_time", "t_t0", "t_t1", "line0", "line1", "sec_kb", "g_kb", "t_kb", "lbl_kb", "kb_layout", "lbl_switch"],
    &["g_win", "t_w", "lbl_wine", "wine_wayland", "line3", "open_center"],
    &["g_upd", "t_up0", "t_up1", "t_up2", "line0", "line1", "lbl_upd", "update_look", "open_update"],
    &["g_off", "t_o0", "t_o1", "line0", "line1", "sec_find", "office_find", "servers", "office_addr", "office_pin", "office_join", "office_leave", "office_note"],
    POWER,
    PRINT,
    BT,
    &["g_sound", "t_vol", "lbl_sound", "volume", "l_sound", "t_mute", "lbl_mute", "mute", "l_chime", "t_chime", "lbl_chime", "chimes", "l_startup", "t_startup", "lbl_startup", "startup_sound", "l_shutdown", "t_shutdown", "lbl_shutdown", "shutdown_sound"],
    // was เกี่ยวกับเครื่อง, a window of its own since 2026-12-22 (about.phf)
    &[],
    // the groups: their rows (rows()), and ระบบ's way out
    &["lbl_power", "restart", "shutdown", "logout", "bios"],
    &[],
    &[],
    &[],
    DISK_PAGE,
    crate::ssh_page::PAGE,
];

/// เข้ารหัสดิสก์'s controls ([`disk_refresh`] hides those its state and step do not use).
const DISK_PAGE: &[&str] = &[
    "g_disk", "t_d0", "t_d1", "line0", "line1", "disk_bar", "disk_on", "disk_off", "disk_newkey", "disk_bkey", "disk_restart", "disk_cancel", "sec_key", "disk_qr", "key_text", "key_text2", "key_note", "key_usb", "key_kept", "sec_pass", "disk_pass", "disk_pass2", "disk_go", "disk_back", "disk_note",
];

/// What the disk's encryption is for, while its steps are gone through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskFor {
    Encrypt,
    Decrypt,
    NewKey,
    /// The backups' recovery key (the disk not encrypted): no password, set when kept.
    Backups,
}

/// Where เข้ารหัสดิสก์ is: its buttons, the recovery key shown, the password asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiskStep {
    #[default]
    Start,
    Key(DiskFor),
    Password(DiskFor),
}

/// The system disk's encryption as phaid's `disk-state` says it, and the page's own state.
#[derive(Debug, Clone, Default)]
pub struct Disk {
    /// off, on, restart, working; empty: not asked yet
    pub state: String,
    pub permille: u32,
    pub seconds_left: u64,
    pub decrypting: bool,
    /// Why the last try was called off.
    pub failed: String,
    pub step: DiskStep,
    /// The recovery key shown (48 digits in groups), while a step needs it.
    pub key: String,
    /// What is being done or was just done, in words.
    pub note: String,
    /// phaid is asked something now: the buttons wait.
    pub busy: bool,
    /// The person may change it (one of the machine's owners).
    pub may: bool,
    /// On a machine with a TPM (ข6): "sealed" (it opens the disk by itself), "next" (sealed at
    /// the next boot's password); empty: no TPM.
    pub tpm: String,
    /// The backups have a recovery key (docs/backup-format.md 6.1); None: phaid did not say.
    pub backup_key: Option<bool>,
}

/// `disk-state`'s answer into [`Disk`] (the page's step, key and note kept).
pub fn disk_state(d: &mut Disk, v: &phai_json::Value) {
    let num = |k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0).max(0.0);
    d.state = v.get("state").and_then(|x| x.as_str()).unwrap_or("off").to_string();
    d.permille = num("permille").min(1000.0) as u32;
    d.seconds_left = num("seconds_left") as u64;
    d.decrypting = v.get("direction").and_then(|x| x.as_str()) == Some("decrypt");
    d.failed = v.get("failed").and_then(|x| x.as_str()).unwrap_or("").to_string();
    d.tpm = v.get("tpm").and_then(|x| x.as_str()).unwrap_or("").to_string();
    d.backup_key = v.get("backup_recovery").and_then(|x| x.as_bool());
}

/// How long is left, as people say it.
pub fn time_left(s: u64) -> String {
    match s {
        0 => String::new(),
        1..=59 => " · เหลือไม่ถึงนาที".into(),
        60..=5399 => format!(" · เหลือราว {} นาที", s.div_ceil(60)),
        _ => format!(" · เหลือราว {} ชั่วโมง", (s + 1800) / 3600),
    }
}

/// The page's two lines: where the disk stands, and what it means.
/// What the page says once the recovery key is on a USB drive: the drive's name (its folder under
/// /media/PERSON), not the whole path, which ran out of key_note's one line (seen on QEMU
/// 2026-12-16); a name longer than a FAT or ext4 label is cut with "…".
pub fn saved_note(file: &str) -> String {
    let mut parts = file.rsplit('/');
    let _file = parts.next();
    let drive: String = parts.next().filter(|d| !d.is_empty()).unwrap_or("").chars().collect();
    let drive = if drive.chars().count() > 16 { format!("{}…", drive.chars().take(15).collect::<String>()) } else { drive };
    if drive.is_empty() {
        "บันทึกลง USB แล้ว เก็บไว้แยกจากเครื่อง แล้วกด เก็บแล้ว".into()
    } else {
        format!("บันทึกลง USB {drive} แล้ว เก็บไว้แยกจากเครื่อง แล้วกด เก็บแล้ว")
    }
}

pub fn disk_lines(d: &Disk) -> Vec<String> {
    let first = match d.state.as_str() {
        "on" if d.tpm == "sealed" => "เปิดอยู่: ชิป TPM ของเครื่องนี้เปิดดิสก์ให้เอง ถ้าตัวบูตไม่ถูกแก้".to_string(),
        "on" => "เปิดอยู่: ข้อมูลในดิสก์อ่านได้เฉพาะเมื่อใส่รหัสผ่านตอนเปิดเครื่อง".to_string(),
        "restart" => "พร้อมแล้ว: จะทำต่อเมื่อเริ่มเครื่องใหม่ และขอรหัสผ่านตอนเปิดเครื่อง".to_string(),
        "working" if d.decrypting => format!("กำลังถอดการเข้ารหัส {} %{}", d.permille / 10, time_left(d.seconds_left)),
        "working" => format!("กำลังเข้ารหัส {} %{}", d.permille / 10, time_left(d.seconds_left)),
        "off" => "ปิดอยู่: ถ้าเครื่องหรือดิสก์หายไป คนอื่นอ่านข้อมูลในดิสก์ได้".to_string(),
        _ => "กำลังดูสถานะของดิสก์".to_string(),
    };
    let second = if !d.failed.is_empty() {
        format!("ครั้งก่อนไม่สำเร็จ ยังไม่ได้เปลี่ยนอะไร ({})", d.failed)
    } else {
        match d.state.as_str() {
            "working" => "ใช้เครื่องต่อได้ ปิดเครื่องกลางทางได้ เปิดใหม่ก็ทำต่อจากที่ค้าง".into(),
            "on" if d.tpm == "sealed" => "บูตถูกแก้หรือดิสก์ย้ายไปเครื่องอื่น ต้องใส่รหัสผ่านหรือกุญแจกู้คืน".into(),
            "on" if d.tpm == "next" => "ใส่รหัสอีกครั้งตอนเปิดเครื่องครั้งหน้า หลังจากนั้นชิป TPM เปิดให้เอง".into(),
            // one key for the disk and the backups: a disk encrypted before the backups were sealed
            // gives its key to them by a new one
            "on" if d.backup_key == Some(false) => "ไฟล์สำรองยังไม่มีกุญแจกู้คืน กด ทำกุญแจกู้คืนใหม่ ใช้ร่วมกับดิสก์".into(),
            "on" => "ลืมรหัสผ่าน ใช้กุญแจกู้คืนเปิดแทนได้".into(),
            "off" if d.backup_key == Some(false) => "ไฟล์สำรองยังไม่มีกุญแจกู้คืน ถ้าเครื่องเสียจะเปิดไฟล์สำรองไม่ได้".into(),
            "off" => "เปิดแล้วจะขอรหัสผ่านทุกครั้งที่เปิดเครื่อง".into(),
            "restart" if !d.decrypting => "ยกเลิกได้ ตราบที่ยังไม่ได้เริ่มเครื่องใหม่".into(),
            _ => String::new(),
        }
    };
    vec![first, second]
}

/// What the recovery key is for, beside it.
const KEY_NOTE: &str = "จดตัวเลขนี้ ถ่ายรูป QR หรือบันทึกลง USB แล้วเก็บไว้แยกจากเครื่อง ใช้เปิดดิสก์เมื่อลืมรหัสผ่าน";
/// The same, when it is for the backups alone.
const KEY_NOTE_BACKUPS: &str = "จดตัวเลขนี้ ถ่ายรูป QR หรือบันทึกลง USB แล้วเก็บไว้แยกจากเครื่อง ใช้เปิดไฟล์สำรองบนเครื่องใหม่";

/// เข้ารหัสดิสก์'s parts shown for its state and step (the rest of DISK_PAGE hidden).
fn disk_refresh(l: &mut Live, d: &Disk) {
    let mut show: Vec<&str> = vec!["g_disk", "t_d0", "t_d1", "line0", "line1", "disk_note"];
    if d.state == "working" {
        show.push("disk_bar");
        l.value.insert("disk_bar".into(), d.permille as f32 / 1000.0);
    }
    if d.may && !d.busy {
        match (d.step, d.state.as_str()) {
            (DiskStep::Start, "off") => {
                show.push("disk_on");
                if d.backup_key == Some(false) {
                    show.push("disk_bkey");
                }
            }
            (DiskStep::Start, "on") => show.extend(["disk_off", "disk_newkey"]),
            (DiskStep::Start, "restart") => show.extend(["disk_restart", "disk_cancel"]),
            (DiskStep::Key(_), _) => show.extend(["disk_back", "sec_key", "disk_qr", "key_text", "key_text2", "key_note", "key_usb", "key_kept"]),
            (DiskStep::Password(f), _) => {
                show.extend(["disk_back", "sec_pass", "disk_pass", "disk_go"]);
                if f == DiskFor::Encrypt {
                    show.push("disk_pass2");
                }
                l.set_text(
                    "disk_go",
                    match f {
                        DiskFor::Encrypt => "เริ่มเข้ารหัส",
                        DiskFor::Decrypt => "ปิดการเข้ารหัส",
                        DiskFor::NewKey | DiskFor::Backups => "ใช้กุญแจนี้",
                    },
                );
            }
            _ => {}
        }
    } else if d.busy && matches!(d.step, DiskStep::Key(_)) {
        // the key stays in sight while it is saved
        show.extend(["sec_key", "disk_qr", "key_text", "key_text2", "key_note"]);
    }
    // all 48 digits in sight: four groups a line
    let groups: Vec<&str> = d.key.split('-').collect();
    let (a, b) = if groups.len() == 8 { (groups[..4].join("-"), groups[4..].join("-")) } else { (d.key.clone(), String::new()) };
    l.set_text("key_text", a);
    l.set_text("key_text2", b);
    let note = if d.may || !d.note.is_empty() { d.note.as_str() } else { "เฉพาะเจ้าของเครื่อง (กลุ่ม wheel) เปลี่ยนการเข้ารหัสได้" };
    // while the key shows, what was just done is said beside it (the line above is the step's buttons)
    let key_step = matches!(d.step, DiskStep::Key(_));
    let what_for = if d.step == DiskStep::Key(DiskFor::Backups) { KEY_NOTE_BACKUPS } else { KEY_NOTE };
    l.set_text("key_note", if key_step && !note.is_empty() { note } else { what_for });
    l.set_text("disk_note", note);
    for id in DISK_PAGE {
        if !show.contains(id) {
            l.hidden.insert(id.to_string());
        }
    }
    if (d.note.is_empty() && d.may) || key_step {
        l.hidden.insert("disk_note".into());
    }
}

/// บลูทูธ's controls.
const BT: &[&str] = &[
    "g_bt", "bt_pic", "bt_title", "bt_sub", "bt_power", "bt_scan", "bt_note", "bt_devices", "g_btd", "btd_pic", "btd_pic_keyboard", "btd_pic_mouse", "btd_pic_headphones", "btd_pic_phone", "btd_pic_gamepad", "btd_pic_window", "btd_pic_printer", "btd_name", "btd_state", "btd_where", "btd_signal", "lbl_btbat", "btbat", "btbat_p", "btd_pair", "btd_connect", "btd_disconnect", "btd_forget", "g_ask", "ask_pic", "ask_title",
    "ask_text", "ask_num", "ask_code", "ask_yes", "ask_no", "sec_bta", "g_bta", "bta_0", "bta_1", "bta_2", "bta_3",
];
/// The chosen device's: hidden while none is chosen.
const BT_DEVICE: &[&str] = &["g_btd", "btd_pic", "btd_pic_keyboard", "btd_pic_mouse", "btd_pic_headphones", "btd_pic_phone", "btd_pic_gamepad", "btd_pic_window", "btd_pic_printer", "btd_name", "btd_state", "btd_where", "btd_signal", "lbl_btbat", "btbat", "btbat_p", "btd_pair", "btd_connect", "btd_disconnect", "btd_forget"];
/// A pairing question's: hidden while none waits.
const BT_ASK: &[&str] = &["g_ask", "ask_pic", "ask_title", "ask_text", "ask_num", "ask_code", "ask_yes", "ask_no"];
/// This machine's adapter: in the question's place while none waits.
const BT_ADAPTER: &[&str] = &["sec_bta", "g_bta", "bta_0", "bta_1", "bta_2", "bta_3"];

/// เครื่องพิมพ์'s controls.
const PRINT: &[&str] = &[
    "print_find", "print_addr", "print_add", "print_note", "printers", "g_pr", "pr_pic", "pr_name", "pr_state", "pr_where", "lbl_ink", "ink_l0", "ink0", "ink_p0", "ink_l1", "ink1", "ink_p1", "ink_l2", "ink2", "ink_p2", "ink_l3", "ink3", "ink_p3", "pr_default", "pr_test", "pr_remove",
    "sec_prefs", "g_prefs", "lbl_paper", "pr_paper", "l_pr0", "lbl_color", "pr_color", "l_pr1", "lbl_sides", "pr_sides", "l_pr2", "lbl_quality", "pr_quality", "sec_jobs", "jobs", "job_cancel",
];
/// The chosen printer's: hidden while the list has none.
const PRINTER_ONLY: &[&str] = &[
    "g_pr", "pr_pic", "pr_name", "pr_state", "pr_where", "lbl_ink", "ink_l0", "ink0", "ink_p0", "ink_l1", "ink1", "ink_p1", "ink_l2", "ink2", "ink_p2", "ink_l3", "ink3", "ink_p3", "pr_default", "pr_test", "pr_remove", "sec_prefs", "g_prefs", "lbl_paper", "pr_paper", "l_pr0",
    "lbl_color", "pr_color", "l_pr1", "lbl_sides", "pr_sides", "l_pr2", "lbl_quality", "pr_quality", "sec_jobs", "jobs", "job_cancel",
];

/// พลังงานและแบตเตอรี่'s controls.
const POWER: &[&str] = &[
    "g_batt", "t_batt", "batt_pct", "batt_state", "batt_health", "lbl_saver_now", "saver_now", "sec_plan", "head_ac", "head_dc", "g_plan", "t_mode", "lbl_mode", "mode_ac", "mode_dc", "l_plan0", "t_lock", "lbl_lock", "lock", "l_plan4", "t_off", "lbl_off", "off_ac", "off_dc", "l_plan1", "t_sleep", "lbl_sleep", "sleep_ac",
    "sleep_dc", "l_plan2", "t_lid", "lbl_lid", "lid_ac", "lid_dc", "l_plan3", "t_button", "lbl_button", "button_ac", "button_dc", "sec_use", "g_use", "lbl_dim_first", "dim_first", "l_use0", "lbl_keep_full", "keep_full", "l_use1", "lbl_wake_lock", "wake_lock", "l_use2", "power_defaults",
    "sec_batt", "g_battery", "lbl_saver_at", "saver_at", "l_bat0", "lbl_saver_dim", "saver_dim", "l_bat1", "lbl_low", "low_at", "l_bat2", "lbl_crit", "critical_at", "critical_do",
];

/// What the battery side of the page is: hidden on a machine with no battery.
const BATTERY_ONLY: &[&str] = &[
    "batt_health", "lbl_saver_now", "saver_now", "head_dc", "mode_dc", "off_dc", "sleep_dc", "lid_dc", "button_dc", "sec_batt", "g_battery", "lbl_saver_at", "saver_at", "l_bat0", "lbl_saver_dim", "saver_dim", "l_bat1", "lbl_low", "low_at", "l_bat2", "lbl_crit", "critical_at", "critical_do",
];

/// Always shown: the person, the pages, the search, the page's name.
const ALWAYS: [&str; 6] = ["person_pic", "person", "person_sub", "divider", "search", "title"];

/// What the panel shows, gathered by phai-display.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// This machine's firmware can be asked for its setup at the next start.
    pub bios: bool,
    pub page: usize,
    /// Phai Server: no บลูทูธและอุปกรณ์ (its printers in ระบบ).
    pub server: bool,
    /// หน้าแรก's เปลี่ยนชื่อ open (the box for the new name shown), and what it said.
    pub renaming: bool,
    pub machine_note: String,
    pub person: String,
    pub machine: String,
    pub model: String,
    pub net: String,
    pub update: String,
    /// The page's lines of words (network, time, users...).
    pub lines: Vec<String>,
    /// The screen's size now, as the card lists it.
    pub size: (u16, u16),
    /// The size the screen itself asks for.
    pub best: Option<(u16, u16)>,
    /// The size follows the screen (no size chosen).
    pub auto: bool,
    pub pour: bool,
    pub layout: u8,
    pub wine_wayland: bool,
    pub update_look: bool,
    /// The dock hides while a window is maximized (its switch on หน้าจอ).
    pub dock_hide: bool,
    pub volume: Option<(u8, bool)>,
    /// The person's system sounds (sign-in, lock, unlock) are on: phai-sound's switch.
    pub chimes: bool,
    /// The startup and shutdown sounds' own switches (phai-sound's, on unless turned off).
    pub startup_sound: bool,
    pub shutdown_sound: bool,
    /// The scale drawn now, in percent, and whether it was chosen (false: from the screen).
    pub scale: u16,
    pub scale_chosen: bool,
    /// The screen's sizes, largest first (its modes), for the combo of sizes.
    pub modes: Vec<(u16, u16)>,
    /// The refreshes the screen offers at its size, highest first; the one now; the one chosen.
    pub rates: Vec<u32>,
    pub hz: u32,
    pub hz_chosen: Option<u32>,
    /// The programs on this machine.
    pub programs: Vec<ProgramRow>,
    /// Wi-Fi: None when the machine has no Wi-Fi device (its controls hidden), else whether it is on.
    pub wifi_on: Option<bool>,
    /// The networks in range: an id (iwd's path), the name, a second line, an icon.
    pub wifi: Vec<(String, String, String, String)>,
    /// ออฟฟิศ: the office this machine is in (its Server's name), none when in none.
    pub office: Option<String>,
    /// The Servers found on the network: an id (the address), the name, a second line.
    pub servers: Vec<(String, String, String)>,
    /// What is being done or was just done, in words.
    pub office_note: String,
    /// The person may join and leave (one of the machine's owners, not an office person).
    pub office_may: bool,
    /// พลังงานและแบตเตอรี่: the settings, what the machine can do, the battery now, the saver on.
    pub power: crate::power::Settings,
    pub power_caps: crate::power::Caps,
    /// The office's policy for the person logged in: the screen locked after at most this many minutes.
    pub lock_most: Option<u32>,
    pub battery: Option<crate::power::Reading>,
    pub saver: bool,
    /// เครื่องพิมพ์: the machine's printers; what the chosen one said of itself (its address and
    /// what it said), None while it has not answered; its jobs; what is being done, in words.
    pub printers: phai_print::printers::Printers,
    pub printer_status: Option<(String, Result<phai_print::printers::Status, String>)>,
    pub jobs: Vec<phai_print::printers::Job>,
    pub print_note: String,
    /// บลูทูธ: the link to its owner (None: not asked yet; an error: why it cannot be reached);
    /// the adapters and their devices; the pairing question waiting; what is being done, in words.
    pub bt: Option<Result<(), String>>,
    pub bt_adapters: Vec<phai_bluetooth::client::AdapterLine>,
    pub bt_devices: Vec<phai_bluetooth::client::DeviceLine>,
    pub bt_ask: Option<(u16, phai_bluetooth::Address, phai_bluetooth::client::Ask)>,
    pub bt_note: String,
    /// เข้ารหัสดิสก์.
    pub disk: Disk,
    /// การเข้าดูแลเครื่องทาง SSH, as ssh_page.rs shows it.
    pub ssh: crate::ssh_page::Shown,
}

/// The choices each of the page's combos offers on this machine, in their order (what is shown
/// and what a choice reads back as).
pub mod power_lists {
    use crate::power::*;

    pub fn acts(caps: &Caps, of: &[Act]) -> Vec<Act> {
        caps.offered(of)
    }

    pub fn lid(caps: &Caps) -> Vec<Act> {
        acts(caps, &LID_ACTS)
    }

    pub fn button(caps: &Caps) -> Vec<Act> {
        acts(caps, &BUTTON_ACTS)
    }

    pub fn critical(caps: &Caps) -> Vec<Act> {
        acts(caps, &CRITICAL_ACTS)
    }

    pub fn saver_words(p: u8, en: bool) -> String {
        match (p, en) {
            (0, false) => "ไม่เปิดเอง".into(),
            (0, true) => "Never".into(),
            (100, false) => "ตลอดเวลา".into(),
            (100, true) => "Always".into(),
            (p, _) => format!("{p}%"),
        }
    }
}

/// Why a printer could not be reached, in words (phai-print's errors are io's and HTTP's).
pub fn print_error(e: &str) -> String {
    let has = |k: &str| e.contains(k);
    if has("TimedOut") || has("WouldBlock") || has("timed out") {
        "ไม่ตอบภายใน 10 วินาที (ปิดอยู่ หรืออยู่คนละเครือข่าย?)".into()
    } else if has("UnexpectedEof") || has("ConnectionReset") || has("ConnectionAborted") || has("BrokenPipe") {
        "เครื่องตัดการเชื่อมต่อก่อนตอบ (งานอาจไปถึงแล้ว ดูในคิวงาน)".into()
    } else if has("ConnectionRefused") {
        "เครื่องปฏิเสธการเชื่อมต่อ (ไม่ได้เปิด IPP?)".into()
    } else if has("HostUnreachable") || has("NetworkUnreachable") || has("Unreachable") {
        "ไปไม่ถึงเครื่องนั้นจากเครือข่ายนี้".into()
    } else if has("failed to lookup") || has("Name or service") || has("NotFound") {
        "ไม่รู้จักชื่อเครื่องนี้".into()
    } else if let Some(code) = e.strip_prefix("HTTP ") {
        format!("เครื่องตอบ HTTP {code} (ที่อยู่อาจผิด เช่น /ipp/print)")
    } else {
        e.chars().take(80).collect()
    }
}

/// Why an address typed cannot be used, in words.
pub fn print_address_trouble(typed: &str) -> String {
    let t = typed.trim().to_ascii_lowercase();
    if t.starts_with("ipps://") || t.starts_with("https://") {
        "ยังพิมพ์ผ่าน ipps:// (เข้ารหัส) ไม่ได้ ใช้ ipp:// ที่อยู่เดียวกันแทน".into()
    } else if t.contains(char::is_whitespace) {
        "ที่อยู่ต้องไม่มีช่องว่าง เช่น 192.168.1.40 หรือ ipp://printer.local/ipp/print".into()
    } else {
        "ที่อยู่นี้ใช้ไม่ได้ พิมพ์เช่น 192.168.1.40 หรือ ipp://printer.local/ipp/print".into()
    }
}

/// The device chosen in บลูทูธ's list: its adapter and address (the row's id is "N ADDR").
pub fn chosen_bt(l: &Live) -> Option<(u16, phai_bluetooth::Address)> {
    let id = &l.chosen("bt_devices")?.id;
    let (i, a) = id.split_once(' ')?;
    Some((i.parse().ok()?, phai_bluetooth::Address::parse(a)?))
}

/// An action's word (a request's or a `failed` event's) in Thai.
pub fn bt_action_th(w: &str) -> &'static str {
    match w {
        "power" => "เปิดหรือปิดบลูทูธ",
        "scan" => "ค้นหาอุปกรณ์",
        "pair" => "จับคู่",
        "forget" => "เลิกจับคู่",
        "connect" | "reconnect" => "เชื่อมต่อ",
        "disconnect" => "ตัดการเชื่อมต่อ",
        "confirm" | "passkey" | "pin" | "reply" => "ตอบการจับคู่",
        "discoverable" => "ให้เครื่องอื่นมองเห็น",
        "connectable" => "ให้อุปกรณ์เชื่อมต่อเข้ามา",
        "name" => "เปลี่ยนชื่อเครื่อง",
        "setup" => "เตรียมตัวรับส่งบลูทูธ",
        "load-keys" => "โหลดกุญแจที่จับคู่ไว้",
        _ => "บลูทูธ",
    }
}

/// A device kind's icon.
fn bt_icon(k: phai_bluetooth::Kind) -> &'static str {
    use phai_bluetooth::Kind::*;
    match k {
        Keyboard => "keyboard",
        Mouse | Pen => "mouse",
        Headphones | Speaker => "headphones",
        Phone | Tablet | Watch => "phone",
        GameController => "gamepad",
        Computer | Display => "window",
        Printer => "printer",
        _ => "bluetooth",
    }
}

/// A device's state in words: connected (and its input's state), paired, or only seen.
pub fn bt_state(d: &phai_bluetooth::client::DeviceLine, en: bool) -> String {
    let input = |w: &str| match (w, en) {
        ("connecting", false) => "กำลังเชื่อมต่อ…",
        ("connecting", true) => "Connecting…",
        ("waiting", false) => "จะลองเชื่อมต่ออีกครั้ง",
        ("waiting", true) => "Will try again",
        ("lost", false) => "อุปกรณ์ลืมการจับคู่แล้ว เลิกจับคู่แล้วจับคู่ใหม่",
        ("lost", true) => "The device forgot the pairing: remove it and pair again",
        _ => "",
    };
    let mut s = if d.connected {
        (if en { "Connected" } else { "เชื่อมต่ออยู่" }).to_string()
    } else if let Some(w) = d.input.as_deref().map(input).filter(|w| !w.is_empty()) {
        w.to_string()
    } else if d.paired {
        (if en { "Paired" } else { "จับคู่แล้ว" }).to_string()
    } else {
        (if en { "Not paired" } else { "ยังไม่ได้จับคู่" }).to_string()
    };
    if let Some(b) = d.battery {
        s += &format!(" · {} {b}%", if en { "battery" } else { "แบตเตอรี่" });
    }
    s
}

/// A signal's strength in words (RSSI in dBm, as Windows' bars).
fn bt_signal(rssi: i8, en: bool) -> &'static str {
    match (rssi, en) {
        (r, false) if r >= -60 => "สัญญาณแรง",
        (r, true) if r >= -60 => "Strong signal",
        (r, false) if r >= -75 => "สัญญาณดี",
        (r, true) if r >= -75 => "Good signal",
        (_, false) => "สัญญาณอ่อน อยู่ใกล้ขึ้นอีกหน่อย",
        (_, true) => "Weak signal: come closer",
    }
}

fn bt_page(l: &mut Live, v: &View) {
    let en = !l.language.is_empty() && l.language != "th";
    let adapter = v.bt_adapters.iter().find(|a| a.power).or(v.bt_adapters.first());
    // the top: on or off, the name others see, or why there is none
    let sub = match (&v.bt, adapter) {
        (None, _) => (if en { "Asking Bluetooth..." } else { "กำลังถามบลูทูธ..." }).to_string(),
        (Some(Err(e)), _) => e.clone(),
        (Some(Ok(())), None) => (if en { "This computer has no Bluetooth adapter (plug one in, and it shows here)" } else { "เครื่องนี้ไม่มีตัวรับส่งบลูทูธ (เสียบเข้ามา แล้วจะแสดงที่นี่)" }).to_string(),
        (Some(Ok(())), Some(a)) if a.rfkill == "hard" => (if en { "Off by a switch on the computer" } else { "ปิดอยู่ด้วยสวิตช์บนเครื่อง เปิดที่สวิตช์ก่อน" }).to_string(),
        (Some(Ok(())), Some(a)) if a.rfkill == "soft" => (if en { "Off: airplane mode" } else { "ปิดอยู่ด้วยโหมดเครื่องบิน" }).to_string(),
        (Some(Ok(())), Some(a)) if !a.power => (if en { "Off" } else { "ปิดอยู่" }).to_string(),
        (Some(Ok(())), Some(a)) if a.visible => format!("{} “{}”", if en { "On · others see this computer as" } else { "เปิดอยู่ · เครื่องอื่นเห็นเครื่องนี้ในชื่อ" }, a.name),
        (Some(Ok(())), Some(_)) => (if en { "On" } else { "เปิดอยู่" }).to_string(),
    };
    l.set_text("bt_sub", &sub);
    let on = adapter.is_some_and(|a| a.power);
    if on {
        l.checked.insert("bt_power".into());
    } else {
        l.checked.remove("bt_power");
    }
    if adapter.is_none() || adapter.is_some_and(|a| a.rfkill == "hard") {
        l.hidden.insert("bt_power".into());
    }
    if !on {
        l.hidden.insert("bt_scan".into());
    }
    let scanning = adapter.is_some_and(|a| a.scan);
    l.set_text("bt_scan", if scanning { if en { "Stop looking" } else { "หยุดค้นหา" } } else if en { "Look for devices" } else { "ค้นหาอุปกรณ์" });
    let note = if !v.bt_note.is_empty() {
        v.bt_note.clone()
    } else if scanning {
        (if en { "Looking nearby: make the device ready to pair" } else { "กำลังค้นหา ให้อุปกรณ์อยู่ในโหมดพร้อมจับคู่" }).to_string()
    } else {
        String::new()
    };
    l.set_text("bt_note", &note);
    // the devices: the owner's order (connected, paired, named, strong), the chosen one kept
    let list = l.lists.entry("bt_devices".into()).or_default();
    let was = list.chosen.and_then(|i| list.rows.get(i)).map(|r| r.id.clone());
    list.rows = v
        .bt_devices
        .iter()
        .map(|d| {
            let name = if en { d.label.clone() } else { d.label_th() };
            Row::new(&format!("{} {}", d.index, d.address), &name).more(&bt_state(d, en)).icon(bt_icon(d.kind))
        })
        .collect();
    list.chosen = was.and_then(|w| list.rows.iter().position(|r| r.id == w));
    // the question waiting picks its device
    if let Some((i, a, _)) = &v.bt_ask {
        let id = format!("{i} {a}");
        if let Some(k) = list.rows.iter().position(|r| r.id == id) {
            list.chosen = Some(k);
        }
    }
    // the chosen device
    let chosen = chosen_bt(l).and_then(|(i, a)| v.bt_devices.iter().find(|d| d.index == i && d.address == a));
    match chosen {
        None => l.hidden.extend(BT_DEVICE.iter().map(|s| s.to_string())),
        Some(d) => {
            l.set_text("btd_name", &if en { d.label.clone() } else { d.label_th() });
            l.set_text("btd_state", &bt_state(d, en));
            // the kind's picture shows, the others' are hidden (each designed in the form)
            let pic = match bt_icon(d.kind) {
                "bluetooth" => "btd_pic".to_string(),
                i => format!("btd_pic_{i}"),
            };
            for id in BT_DEVICE.iter().filter(|c| c.starts_with("btd_pic") && **c != pic) {
                l.hidden.insert(id.to_string());
            }
            let how = match d.kind_of_address {
                phai_bluetooth::AddressType::BrEdr => if en { "classic" } else { "แบบคลาสสิก" },
                _ => if en { "low energy" } else { "แบบพลังงานต่ำ (LE)" },
            };
            let kind = if en { let k = d.kind.english(); format!("{}{}", k[..1].to_uppercase(), &k[1..]) } else { d.kind.thai().to_string() };
            l.set_text("btd_where", &format!("{kind} · {} · {how}", d.address));
            match d.rssi {
                Some(r) => l.set_text("btd_signal", &format!("{} ({r} dBm)", bt_signal(r, en))),
                None if d.connected => l.set_text("btd_signal", ""),
                None => l.set_text("btd_signal", if en { "Not in range now" } else { "ไม่อยู่ในระยะตอนนี้" }),
            }
            match d.battery {
                Some(b) => {
                    l.value.insert("btbat".into(), b as f32 / 100.0);
                    l.set_text("btbat_p", &format!("{b}%"));
                }
                None => l.hidden.extend(["lbl_btbat", "btbat", "btbat_p"].map(String::from)),
            }
            // its buttons: pair one not paired; connect or disconnect one paired (connect only
            // what phai-bluetooth keeps connected: keyboards, mice and the like); remove one paired
            if d.paired {
                l.hidden.insert("btd_pair".into());
                if d.connected {
                    l.hidden.insert("btd_connect".into());
                } else {
                    l.hidden.insert("btd_disconnect".into());
                    if d.input.is_none() {
                        l.hidden.insert("btd_connect".into());
                    }
                }
            } else {
                for id in ["btd_connect", "btd_disconnect", "btd_forget"] {
                    l.hidden.insert(id.into());
                }
                if !on {
                    l.hidden.insert("btd_pair".into());
                }
            }
        }
    }
    // a pairing question, or this machine's adapter in its place
    match &v.bt_ask {
        Some((_, a, ask)) => {
            l.hidden.extend(BT_ADAPTER.iter().map(|s| s.to_string()));
            let name = v.bt_devices.iter().find(|d| d.address == *a).map(|d| if en { d.label.clone() } else { d.label_th() }).unwrap_or_else(|| a.to_string());
            l.set_text("ask_text", &ask.words(&name, en));
            match ask.number() {
                Some(n) => l.set_text("ask_num", &n),
                None => {
                    l.hidden.insert("ask_num".into());
                }
            }
            if !ask.typed() {
                l.hidden.insert("ask_code".into());
            }
            use phai_bluetooth::client::Ask;
            let (yes, no) = match ask {
                Ask::Confirm(_) => (if en { "Yes, they match" } else { "ตรงกัน จับคู่" }, if en { "No" } else { "ไม่ตรง ยกเลิก" }),
                Ask::JustWorks => (if en { "Allow" } else { "อนุญาต" }, if en { "Don't allow" } else { "ไม่อนุญาต" }),
                _ => (if en { "OK" } else { "ตกลง" }, if en { "Cancel" } else { "ยกเลิก" }),
            };
            l.set_text("ask_yes", yes);
            l.set_text("ask_no", no);
            // a number shown to type on the device: only cancel here
            if ask.told() {
                l.hidden.insert("ask_yes".into());
            }
        }
        None => {
            l.hidden.extend(BT_ASK.iter().map(|s| s.to_string()));
            match adapter {
                None => l.hidden.extend(BT_ADAPTER.iter().map(|s| s.to_string())),
                Some(a) => {
                    // an adapter with no name of its own (a USB dongle, the test's /dev/vhci): its kernel name
                    let name = if a.name.trim().is_empty() { format!("{} hci{}", if en { "Adapter" } else { "ตัวรับส่ง" }, a.index) } else { a.name.clone() };
                    l.set_text("bta_0", &name);
                    l.set_text("bta_1", &format!("{} {} · Bluetooth {}", if en { "Address" } else { "ที่อยู่" }, a.address, a.version));
                    let mut can = vec![];
                    if a.connectable {
                        can.push(if en { "devices may connect" } else { "อุปกรณ์เชื่อมต่อเข้ามาได้" });
                    }
                    can.push(if a.visible { if en { "visible to others" } else { "เครื่องอื่นมองเห็น" } } else if en { "hidden from others" } else { "เครื่องอื่นมองไม่เห็น" });
                    l.set_text("bta_2", &can.join(" · "));
                    let others = v.bt_adapters.len().saturating_sub(1);
                    l.set_text(
                        "bta_3",
                        &if others > 0 {
                            format!("{} {others} {}", if en { "and" } else { "และอีก" }, if en { "more adapters" } else { "ตัว" })
                        } else if en {
                            "Paired keyboards and mice reconnect at every start".into()
                        } else {
                            "คีย์บอร์ดและเมาส์ที่จับคู่แล้ว เชื่อมต่อเองทุกครั้งที่เปิดเครื่อง".into()
                        },
                    );
                }
            }
        }
    }
}

/// The printer chosen in เครื่องพิมพ์'s list (its address).
pub fn chosen_printer(l: &Live) -> Option<String> {
    l.chosen("printers").map(|r| r.id.clone())
}

/// The job chosen in the queue, when it can still be cancelled (its id).
pub fn chosen_job(l: &Live, v: &View) -> Option<i32> {
    let id: i32 = l.chosen("jobs")?.id.parse().ok()?;
    v.jobs.iter().find(|j| j.id == id && j.open()).map(|j| j.id)
}

/// The choices each of a printer's combos offers, in order: what the printer said it takes (its
/// paper, colour or not, sides, qualities), the one kept first among them when it is not.
pub mod print_lists {
    use phai_print::printers::*;

    pub fn papers(p: &Printer, s: Option<&Status>) -> Vec<String> {
        let mut v: Vec<String> = s.map(|s| s.media.iter().filter(|m| paper_size(m).is_some()).cloned().collect()).unwrap_or_default();
        if !v.contains(&p.paper) {
            v.insert(0, p.paper.clone());
        }
        v
    }

    pub fn colors(s: Option<&Status>) -> Vec<bool> {
        if s.is_none_or(|s| s.color) { vec![true, false] } else { vec![false] }
    }

    pub fn sides(p: &Printer, s: Option<&Status>) -> Vec<Sides> {
        let mut v = s.map(|s| s.sides.clone()).unwrap_or_else(|| vec![p.sides]);
        if !v.contains(&p.sides) {
            v.insert(0, p.sides);
        }
        v
    }

    pub fn qualities(p: &Printer, s: Option<&Status>) -> Vec<Quality> {
        let mut v = s.map(|s| s.qualities.clone()).unwrap_or_else(|| vec![p.quality]);
        if !v.contains(&p.quality) {
            v.insert(0, p.quality);
        }
        v
    }
}

/// The chosen printer's choices read back from its combos; what cannot be read keeps `old`'s.
pub fn print_prefs_from(l: &Live, s: Option<&phai_print::printers::Status>, old: &phai_print::printers::Printer) -> phai_print::printers::Printer {
    let mut p = old.clone();
    if let Some(x) = l.chosen_index("pr_paper").and_then(|i| print_lists::papers(old, s).get(i).cloned()) {
        p.paper = x;
    }
    if let Some(x) = l.chosen_index("pr_color").and_then(|i| print_lists::colors(s).get(i).copied()) {
        p.color = x;
    }
    if let Some(x) = l.chosen_index("pr_sides").and_then(|i| print_lists::sides(old, s).get(i).copied()) {
        p.sides = x;
    }
    if let Some(x) = l.chosen_index("pr_quality").and_then(|i| print_lists::qualities(old, s).get(i).copied()) {
        p.quality = x;
    }
    p
}

/// เครื่องพิมพ์: the printers (the default marked), the chosen one's card (its state, ink, what
/// it is, the buttons) and choices, its queue; while it has not answered, what is known of it.
fn print_page(l: &mut Live, v: &View) {
    use phai_print::printers::*;
    let en = !l.language.is_empty() && l.language != "th";
    let default = v.printers.default_printer().map(|p| p.uri.clone());
    let said = |uri: &str| v.printer_status.as_ref().filter(|(u, _)| u == uri).map(|(_, s)| s);
    let list = l.lists.entry("printers".into()).or_default();
    let was = list.chosen.and_then(|i| list.rows.get(i)).map(|r| r.id.clone());
    list.rows = v
        .printers
        .list
        .iter()
        .map(|p| {
            let more = match said(&p.uri) {
                Some(Ok(s)) => s.summary(en),
                Some(Err(_)) => (if en { "Not answering" } else { "ติดต่อไม่ได้" }).to_string(),
                None if !p.location.is_empty() => p.location.clone(),
                None => p.uri.clone(),
            };
            let mut row = Row::new(&p.uri, &p.name).more(&more).icon("printer");
            if Some(&p.uri) == default.as_ref() {
                row.cells = vec![(if en { "Default" } else { "เครื่องหลัก" }).into()];
            }
            row
        })
        .collect();
    // the one chosen stays chosen; none: the default
    list.chosen = was.or(default.clone()).and_then(|w| list.rows.iter().position(|r| r.id == w));
    if list.chosen.is_none() && !list.rows.is_empty() {
        list.chosen = Some(0);
    }
    l.set_text("print_note", &v.print_note);
    let Some(p) = chosen_printer(l).and_then(|u| v.printers.find(&u).cloned()) else {
        l.hidden.extend(PRINTER_ONLY.iter().map(|s| s.to_string()));
        return;
    };
    let st = said(&p.uri);
    let ok = st.and_then(|s| s.as_ref().ok());
    l.set_text("pr_name", &p.name);
    l.set_text(
        "pr_state",
        &match st {
            None => (if en { "Asking the printer..." } else { "กำลังถามเครื่องพิมพ์..." }).to_string(),
            Some(Ok(s)) => s.summary(en),
            Some(Err(e)) => format!("{} ({e})", if en { "Not answering" } else { "ติดต่อไม่ได้" }),
        },
    );
    let model = ok.map(|s| s.model.as_str()).filter(|m| !m.is_empty() && *m != p.name);
    let place = ok.map(|s| s.location.as_str()).filter(|x| !x.is_empty()).unwrap_or(&p.location);
    let mut where_: Vec<&str> = vec![];
    where_.extend(model);
    if !place.is_empty() {
        where_.push(place);
    }
    where_.push(&p.uri);
    l.set_text("pr_where", &where_.join(" · "));
    // the inks: four rows at most; a level it cannot tell is said so, its bar empty
    let markers = ok.map(|s| s.markers.as_slice()).unwrap_or(&[]);
    if markers.is_empty() {
        l.set_text("lbl_ink", if ok.is_some() { if en { "Ink: the printer does not say" } else { "หมึก: เครื่องไม่ได้บอกระดับ" } } else if en { "Ink" } else { "หมึก" });
    } else {
        l.set_text("lbl_ink", if en { "Ink" } else { "หมึก" });
    }
    for i in 0..4 {
        match markers.get(i) {
            Some(m) => {
                l.set_text(&format!("ink_l{i}"), &m.name);
                l.value.insert(format!("ink{i}"), m.level.max(0) as f32 / 100.0);
                let words = match m.level {
                    -3 => (if en { "some" } else { "ยังมี" }).to_string(),
                    x if x < 0 => "?".to_string(),
                    x => format!("{x}%"),
                };
                l.set_text(&format!("ink_p{i}"), &words);
            }
            None => l.hidden.extend([format!("ink_l{i}"), format!("ink{i}"), format!("ink_p{i}")]),
        }
    }
    if Some(&p.uri) == default.as_ref() {
        l.hidden.insert("pr_default".into());
    }
    // its choices, from what it takes
    let papers = print_lists::papers(&p, ok);
    l.set_items("pr_paper", papers.iter().map(|m| paper_words(m, en)).collect());
    l.choose("pr_paper", papers.iter().position(|m| m == &p.paper));
    let colors = print_lists::colors(ok);
    l.set_items("pr_color", colors.iter().map(|&c| (if c { if en { "Colour" } else { "สี" } } else if en { "Black and white" } else { "ขาวดำ" }).to_string()).collect());
    l.choose("pr_color", Some(colors.iter().position(|&c| c == p.color).unwrap_or(0)));
    let sides = print_lists::sides(&p, ok);
    l.set_items("pr_sides", sides.iter().map(|s| s.words(en).to_string()).collect());
    l.choose("pr_sides", sides.iter().position(|&s| s == p.sides));
    let qs = print_lists::qualities(&p, ok);
    l.set_items("pr_quality", qs.iter().map(|q| q.words(en).to_string()).collect());
    l.choose("pr_quality", qs.iter().position(|&q| q == p.quality));
    // its queue: what is still to print, the chosen job kept
    let jobs = l.lists.entry("jobs".into()).or_default();
    let was = jobs.chosen.and_then(|i| jobs.rows.get(i)).map(|r| r.id.clone());
    jobs.rows = v
        .jobs
        .iter()
        .map(|j| {
            let name = if j.name.is_empty() { format!("{} #{}", if en { "Job" } else { "งาน" }, j.id) } else { j.name.clone() };
            let more = if j.user.is_empty() { j.state_words(en).to_string() } else { format!("{} · {}", j.state_words(en), j.user) };
            Row::new(&j.id.to_string(), &name).more(&more)
        })
        .collect();
    jobs.chosen = was.and_then(|w| jobs.rows.iter().position(|r| r.id == w));
    if chosen_job(l, v).is_none() {
        l.hidden.insert("job_cancel".into());
    }
}

/// The page's choices read back into settings: what was chosen in each combo and switch; what
/// cannot be read (a combo the machine does not offer) keeps `old`.
pub fn power_from(l: &Live, caps: &crate::power::Caps, most: Option<u32>, old: &crate::power::Settings) -> crate::power::Settings {
    use crate::power::*;
    let mut s = old.clone();
    let pick = |id: &str| l.chosen_index(id);
    let locks = lock_offered(most);
    for (src, sfx) in [(Source::Plugged, "ac"), (Source::Battery, "dc")] {
        let e = s.each_mut(src);
        if caps.modes.any() {
            if let Some(m) = pick(&format!("mode_{sfx}")).and_then(|i| Mode::ALL.get(i)) {
                e.mode = *m;
            }
        }
        if let Some(m) = pick(&format!("off_{sfx}")).and_then(|i| MINUTES.get(i)) {
            e.screen_off = *m;
        }
        if caps.sleep.is_some() {
            if let Some(m) = pick(&format!("sleep_{sfx}")).and_then(|i| MINUTES.get(i)) {
                e.sleep = *m;
            }
        }
        if caps.lid {
            if let Some(a) = pick(&format!("lid_{sfx}")).and_then(|i| power_lists::lid(caps).get(i).copied()) {
                e.lid = a;
            }
        }
        if let Some(a) = pick(&format!("button_{sfx}")).and_then(|i| power_lists::button(caps).get(i).copied()) {
            e.button = a;
        }
    }
    if let Some(m) = pick("lock").and_then(|i| locks.get(i)) {
        s.lock = *m;
    }
    if let Some(p) = pick("saver_at").and_then(|i| SAVER_AT.get(i)) {
        s.saver_at = *p;
    }
    if let Some(p) = pick("low_at").and_then(|i| LOW_AT.get(i)) {
        s.low_at = *p;
    }
    if let Some(p) = pick("critical_at").and_then(|i| CRITICAL_AT.get(i)) {
        s.critical_at = *p;
    }
    if let Some(a) = pick("critical_do").and_then(|i| power_lists::critical(caps).get(i).copied()) {
        s.critical = a;
    }
    s.saver_dim = l.checked.contains("saver_dim");
    s.dim_first = l.checked.contains("dim_first");
    s.keep_full = l.checked.contains("keep_full");
    s.wake_lock = l.checked.contains("wake_lock");
    // through the file's rules (the critical level under the warning's)
    Settings::parse(&s.to_text(), caps.server)
}

/// พลังงานและแบตเตอรี่ filled from `v`.
fn power_page(l: &mut Live, v: &View) {
    use crate::power::*;
    let en = phai_surface::words::language() == "en";
    let (set, caps) = (&v.power, &v.power_caps);
    // the card: the battery, or the mains alone
    match v.battery {
        Some(b) => {
            l.set_text("batt_pct", format!("{}%", b.percent));
            // the saver is the switch beside it: not said twice
            l.set_text("batt_state", status_words(&b, false, en));
            match b.health {
                Some(h) => l.set_text("batt_health", if en { format!("Capacity {h}% of new") } else { format!("ความจุ {h}% ของตอนใหม่") }),
                None => {
                    l.hidden.insert("batt_health".into());
                }
            }
        }
        None => {
            l.set_text("batt_pct", if en { "Mains power" } else { "ใช้ไฟบ้าน" });
            l.set_text("batt_state", if en { "This machine has no battery" } else { "เครื่องนี้ไม่มีแบตเตอรี่" });
            l.hidden.extend(BATTERY_ONLY.iter().map(|s| s.to_string()));
        }
    }
    // the grid, each source's column
    let modes: Vec<String> = if caps.modes.any() { Mode::ALL.iter().map(|m| m.words(en).to_string()).collect() } else { vec![if en { "Set by the machine" } else { "ตามเครื่อง" }.to_string()] };
    // the lock: under an office's policy only what it allows, and the row says so
    let locks = lock_offered(v.lock_most);
    let lock_words: Vec<String> = locks.iter().map(|&m| minutes_words(m, if en { "Never" } else { "ไม่ล็อก" }, en)).collect();
    if let Some(m) = v.lock_most.filter(|&m| m > 0) {
        let most = minutes_words(m, "", en);
        l.set_text("lbl_lock", if en { format!("Lock after (office: at most {most})") } else { format!("ล็อกหน้าจอ (ออฟฟิศกำหนดไม่เกิน {most})") });
    } else {
        // the form's own words again (another person, with no policy, logged in since)
        l.text.remove("lbl_lock");
    }
    l.set_items("lock", lock_words);
    let lock = lock_minutes(set.lock, v.lock_most);
    l.choose("lock", locks.iter().position(|&m| m == lock).or(Some(0)));
    let offs: Vec<String> = MINUTES.iter().map(|&m| minutes_words(m, if en { "Never" } else { "ไม่ปิด" }, en)).collect();
    let sleeps: Vec<String> = if caps.sleep.is_some() { MINUTES.iter().map(|&m| minutes_words(m, if en { "Never" } else { "ไม่พัก" }, en)).collect() } else { vec![if en { "Cannot sleep" } else { "พักเครื่องไม่ได้" }.to_string()] };
    let words = |v: &[Act]| v.iter().map(|a| a.words(en).to_string()).collect::<Vec<_>>();
    for (src, sfx) in [(Source::Plugged, "ac"), (Source::Battery, "dc")] {
        let e = set.each(src);
        l.set_items(&format!("mode_{sfx}"), modes.clone());
        l.choose(&format!("mode_{sfx}"), Some(if caps.modes.any() { Mode::ALL.iter().position(|m| *m == e.mode).unwrap_or(1) } else { 0 }));
        l.set_items(&format!("off_{sfx}"), offs.clone());
        l.choose(&format!("off_{sfx}"), MINUTES.iter().position(|&m| m == e.screen_off));
        l.set_items(&format!("sleep_{sfx}"), sleeps.clone());
        l.choose(&format!("sleep_{sfx}"), Some(if caps.sleep.is_some() { MINUTES.iter().position(|&m| m == e.sleep).unwrap_or(0) } else { 0 }));
        let lid = power_lists::lid(caps);
        l.set_items(&format!("lid_{sfx}"), words(&lid));
        l.choose(&format!("lid_{sfx}"), lid.iter().position(|a| *a == caps.can(e.lid)).or(Some(0)));
        let button = power_lists::button(caps);
        l.set_items(&format!("button_{sfx}"), words(&button));
        l.choose(&format!("button_{sfx}"), button.iter().position(|a| *a == caps.can(e.button)).or(Some(0)));
    }
    // no lid: the row says so, nothing to choose
    if !caps.lid {
        l.set_text("lbl_lid", if en { "Closing the lid (this machine has none)" } else { "เมื่อพับจอ (เครื่องนี้ไม่มีฝาจอ)" });
        l.hidden.insert("lid_ac".into());
        l.hidden.insert("lid_dc".into());
    }
    // the battery's group
    l.set_items("saver_at", SAVER_AT.iter().map(|&p| power_lists::saver_words(p, en)).collect());
    l.choose("saver_at", SAVER_AT.iter().position(|&p| p == set.saver_at));
    l.set_items("low_at", LOW_AT.iter().map(|p| format!("{p}%")).collect());
    l.choose("low_at", LOW_AT.iter().position(|&p| p == set.low_at));
    l.set_items("critical_at", CRITICAL_AT.iter().map(|p| format!("{p}%")).collect());
    l.choose("critical_at", CRITICAL_AT.iter().position(|&p| p == set.critical_at));
    let crit = power_lists::critical(caps);
    l.set_items("critical_do", words(&crit));
    l.choose("critical_do", crit.iter().position(|a| *a == caps.can(set.critical)).or(Some(0)));
    for (id, on) in [("saver_now", v.saver), ("saver_dim", set.saver_dim), ("dim_first", set.dim_first), ("keep_full", set.keep_full), ("wake_lock", set.wake_lock)] {
        if on {
            l.checked.insert(id.to_string());
        } else {
            l.checked.remove(id);
        }
    }
}


/// The form's Live made to show `v`; what the person typed and chose stays.
pub fn refresh(l: &mut Live, v: &View) {
    refresh_in(l, v, &phai_surface::words::language());
}

/// [`refresh`] in the language `lang` (the desktop's, or a test's).
pub fn refresh_in(l: &mut Live, v: &View, lang: &str) {
    let page = v.page.min(PAGES.len() - 1);
    let up = parent(page, v.server);
    // in the language the desktop shows (control_panel.en.phs, Phai Studio); the page's title is
    // its row's words in that language
    if l.language != lang {
        crate::control_panel_ui::set_language(l, lang);
    }
    l.check_nav(&FORM, PAGES[up].0);
    // the title: the page's name in the desktop's language (its row's first line); a group's page
    // after its group's (ระบบ › เสียง), the way back to the group at the right (‹ ระบบ)
    let name = |l: &Live, i: usize| FORM.get(PAGES[i].0).and_then(|c| l.designed(c).lines().next().map(|t| t.trim().to_string())).unwrap_or_else(|| PAGES[i].1.to_string());
    let title = if up == page { name(l, page) } else { format!("{} › {}", name(l, up), name(l, page)) };
    l.set_text("title", title);
    l.set_text("back", format!("‹ {}", name(l, up)));
    let group_rows: Vec<String> = match page {
        SYSTEM => rows(&SYSTEM_ROWS).collect(),
        DEVICES => rows(&DEVICE_ROWS).collect(),
        PROGRAMS => rows(&PROGRAM_ROWS).collect(),
        ACCOUNTS => rows(&ACCOUNT_ROWS).collect(),
        _ => Vec::new(),
    };
    l.set_text("person", if v.person.is_empty() { "ผู้ใช้" } else { &v.person });
    l.hidden.clear();
    for c in FORM.controls.iter() {
        let keep = c.id.starts_with("p_") || ALWAYS.contains(&c.id) || ON_PAGE[page].contains(&c.id) || (page == 3 && crate::personalize::MAIN.contains(&c.id)) || group_rows.iter().any(|r| r == c.id) || (c.id == "back" && up != page);
        let line_empty = c.id.starts_with("line") && c.id[4..].parse::<usize>().ok().and_then(|k| v.lines.get(k)).is_none_or(|t| t.is_empty());
        // a line with no words is hidden too
        if !keep || line_empty {
            l.hidden.insert(c.id.to_string());
        }
    }
    for (k, t) in v.lines.iter().enumerate() {
        l.set_text(&format!("line{k}"), t);
    }
    if page == DISK {
        disk_refresh(l, &v.disk);
    }
    if page == SSH {
        crate::ssh_page::refresh(l, &v.ssh, l.english());
    }
    // a machine started by an old BIOS, or a firmware that cannot be asked: no such button
    if !v.bios {
        l.hidden.insert("bios".into());
    }
    // โปรแกรม Windows only where Wine is installed (off the CDs since 2026-12-14, the owner: "เอาออกด้วย")
    if !crate::shell::wine_here() {
        l.hidden.insert("r_windows".into());
    }
    l.set_text("machine_name", &v.machine);
    l.set_text("machine_model", &v.model);
    // เปลี่ยนชื่อ: the box for the new name and its buttons in its place while it is open
    if page == 0 {
        let open = ["machine_newname", "machine_rename_ok", "machine_rename_no"];
        if v.renaming {
            l.hidden.insert("machine_rename".into());
            for id in open {
                l.hidden.remove(id);
            }
        } else {
            l.hidden.extend(open.map(String::from));
        }
    }
    l.set_text("machine_note", &v.machine_note);
    if v.machine_note.is_empty() {
        l.hidden.insert("machine_note".into());
    }
    // the rows' second lines: what each is now, in the desktop's language
    let en = l.english();
    row_line(l, "h_net", &v.net);
    row_line(l, "h_upd", &v.update);
    let px = crate::shell::text_px();
    row_line(l, "r_display", &format!("{} × {} · {}% · {} {px} px", v.size.0, v.size.1, v.scale, if en { "text" } else { "ตัวอักษร" }));
    let sound = match (v.volume, en) {
        (Some((_, true)), false) => "ปิดเสียงอยู่".to_string(),
        (Some((_, true)), true) => "Muted".to_string(),
        (Some((p, false)), false) => format!("ความดัง {p}%"),
        (Some((p, false)), true) => format!("Volume {p}%"),
        (None, false) => "ไม่มีเสียงออก".to_string(),
        (None, true) => "No sound output".to_string(),
    };
    row_line(l, "r_sound", &sound);
    let battery = v.battery.as_ref().map(|b| match (b.charging, en) {
        (true, false) => format!("แบตเตอรี่ {}% · กำลังชาร์จ", b.percent),
        (false, false) => format!("แบตเตอรี่ {}%", b.percent),
        (true, true) => format!("Battery {}%, charging", b.percent),
        (false, true) => format!("Battery {}%", b.percent),
    });
    row_line(l, "r_power", battery.as_deref().unwrap_or(""));
    row_line(l, "r_about", &v.model);
    if page == 0 {
        crate::personalize::fill_home(l, en);
    }
    // the two combos (Phai Studio's combo; the owner: "ใส่ไปให้หมด ใน display ทำเป็น combobox"): ตามจอ
    // first, with what it gives now, then every size the screen has, every scale Windows offers
    let screens: Vec<String> = std::iter::once(if v.auto { format!("ตามจอ ({} × {})", v.size.0, v.size.1) } else { "ตามจอ".to_string() }).chain(v.modes.iter().map(|&(w, h)| format!("{w} × {h}{}", if v.best != Some((w, h)) { "" } else if en { " (recommended)" } else { " (แนะนำ)" }))).collect();
    l.set_items("screen", screens);
    l.choose("screen", Some(if v.auto { 0 } else { v.modes.iter().position(|&m| m == v.size).map(|i| i + 1).unwrap_or(0) }));
    // the refresh (the owner, 2026-12-07: "สามารถลด refresh rate ได้ถ้าต้องการ"): ตามจอ (the highest,
    // 60 with the battery saver) first, then each the screen has at its size
    let hzs: Vec<String> = std::iter::once(if v.hz_chosen.is_none() && v.hz > 0 { format!("ตามจอ ({} Hz)", v.hz) } else { "ตามจอ".to_string() }).chain(v.rates.iter().map(|r| format!("{r} Hz"))).collect();
    l.set_items("refresh", hzs);
    l.choose("refresh", Some(v.hz_chosen.and_then(|c| v.rates.iter().position(|&r| r == c)).map(|i| i + 1).unwrap_or(0)));
    let scales: Vec<String> = std::iter::once(if v.scale_chosen { "ตามจอ".to_string() } else { format!("ตามจอ ({}%)", v.scale) }).chain(crate::shell::scale_choices().iter().map(|p| format!("{p}%"))).collect();
    l.set_items("text_scale", scales);
    // the text size: its slider from 11 (0) to 24 pixels (1), and the size in words
    let (lo, hi) = (*crate::shell::TEXT_SIZES.start(), *crate::shell::TEXT_SIZES.end());
    l.value.insert("text_size".into(), (crate::shell::text_px() - lo) as f32 / (hi - lo) as f32);
    l.set_text("text_now", &format!("{} px", crate::shell::text_px()));
    l.choose("text_scale", Some(if v.scale_chosen { crate::shell::scale_choices().iter().position(|&p| p == v.scale).map(|i| i + 1).unwrap_or(0) } else { 0 }));
    // Look 2's segmented choices and switches
    // their items the form's, in the desktop's language (they stayed Thai in English)
    let designed = |l: &Live, id: &str| FORM.get(id).map(|c| l.designed(c).lines().map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>()).unwrap_or_default();
    let items = designed(l, "win_anim");
    l.set_items("win_anim", items);
    l.choose("win_anim", Some(v.pour as usize));
    let items = designed(l, "kb_layout");
    l.set_items("kb_layout", items);
    l.choose("kb_layout", Some(v.layout.min(1) as usize));
    let mut check = |id: &str, on: bool| {
        if on {
            l.checked.insert(id.to_string());
        } else {
            l.checked.remove(id);
        }
    };
    check("wine_wayland", v.wine_wayland);
    check("dock_hide", v.dock_hide);
    check("update_look", v.update_look);
    if page == 3 {
        crate::personalize::fill(l, l.english());
    }
    if page == 10 {
        power_page(l, v);
    }
    if page == 11 {
        print_page(l, v);
    }
    if page == 12 {
        bt_page(l, v);
    }
    // the sound: its slider, and the switch on when it is muted
    match v.volume {
        Some((p, muted)) => {
            l.value.insert("volume".into(), p as f32 / 100.0);
            if muted {
                l.checked.insert("mute".into());
            } else {
                l.checked.remove("mute");
            }
            l.set_text("lbl_sound", &format!("ระดับเสียง {p}%"));
        }
        None => {
            l.set_text("lbl_sound", "ไม่มีเสียงออก");
            for id in ["volume", "t_mute", "lbl_mute", "mute", "l_sound", "l_chime", "t_chime", "lbl_chime", "chimes", "l_startup", "t_startup", "lbl_startup", "startup_sound", "l_shutdown", "t_shutdown", "lbl_shutdown", "shutdown_sound"] {
                l.hidden.insert(id.to_string());
            }
        }
    }
    if v.chimes {
        l.checked.insert("chimes".into());
    } else {
        l.checked.remove("chimes");
    }
    // each its own switch; with the system sounds off neither plays, so both are shown off and greyed
    for (id, on) in [("startup_sound", v.startup_sound), ("shutdown_sound", v.shutdown_sound)] {
        if on && v.chimes {
            l.checked.insert(id.into());
        } else {
            l.checked.remove(id);
        }
        if v.chimes {
            l.off.remove(id);
        } else {
            l.off.insert(id.into());
        }
    }
    // the programs that ค้นหาโปรแกรม's words find (Thai or English, best first; all while it is empty) and the Wi-Fi networks,
    // the chosen one kept by its id
    let asked = l.edits.get("apps_find").map(|e| e.text.trim().to_string()).unwrap_or_default();
    // a program by its own picture, as in the dock (one whose picture cannot be read: a plain window); a network by its line icon
    let program = |p: &ProgramRow| {
        let row = Row::new(&p.id, &p.name).more(&p.more).program_icon(if p.icon.is_empty() { "window" } else { &p.icon });
        let row = if p.size.is_empty() { row } else { row.cells([p.size.as_str()]) };
        if p.removable { row.menu([crate::removing::WORDS]) } else { row }
    };
    let programs: Vec<Row> = programs_found(&v.programs, &asked).into_iter().map(program).collect();
    let wifi: Vec<Row> = v.wifi.iter().map(|(id, name, more, icon)| Row::new(id, name).more(more).icon(icon)).collect();
    for (id, rows) in [("apps", programs), ("wifi", wifi)] {
        let was = l.chosen(id).map(|r| r.id.clone());
        let list = l.lists.entry(id.into()).or_default();
        list.rows = rows;
        list.chosen = was.and_then(|w| list.rows.iter().position(|r| r.id == w));
    }
    // ออฟฟิศ: joining while in none, leaving while in one; only the machine's owners do either
    let servers = l.lists.entry("servers".into()).or_default();
    let was = servers.chosen.and_then(|i| servers.rows.get(i)).map(|r| r.id.clone());
    servers.rows = v.servers.iter().map(|(id, name, more)| Row::new(id, name).more(more).icon("share")).collect();
    servers.chosen = was.and_then(|w| servers.rows.iter().position(|r| r.id == w)).or(if servers.rows.len() == 1 { Some(0) } else { None });
    // someone who may not: told why there is nothing to press
    let note = if v.office_may || !v.office_note.is_empty() { v.office_note.as_str() } else { "เฉพาะเจ้าของเครื่อง (กลุ่ม wheel) เข้าร่วมหรือออกจากออฟฟิศได้" };
    l.set_text("office_note", note);
    let joining = ["sec_find", "office_find", "servers", "office_addr", "office_pin", "office_join"];
    if v.office.is_some() || !v.office_may {
        l.hidden.extend(joining.map(String::from));
    }
    if v.office.is_none() || !v.office_may {
        l.hidden.insert("office_leave".into());
    }
    match v.wifi_on {
        // no Wi-Fi device: line0 says so, nothing of Wi-Fi to press
        None => {
            for id in ["sec_wifi", "wifi_power", "wifi_scan", "wifi", "wifi_pass", "wifi_join", "wifi_leave", "wifi_forget"] {
                l.hidden.insert(id.to_string());
            }
        }
        Some(on) => {
            l.set_text("wifi_power", if on { "ปิด Wi-Fi" } else { "เปิด Wi-Fi" });
            // a switch: on while Wi-Fi is
            if on {
                l.checked.insert("wifi_power".into());
            } else {
                l.checked.remove("wifi_power");
            }
            if !on {
                for id in ["wifi_scan", "wifi", "wifi_pass", "wifi_join", "wifi_leave", "wifi_forget"] {
                    l.hidden.insert(id.to_string());
                }
            }
        }
    }
}

/// A row's words: its name (the form's first line, in the desktop's language) and under it `more`,
/// what it is now; none, the form's own second line.
fn row_line(l: &mut Live, id: &str, more: &str) {
    let Some(c) = FORM.get(id) else { return };
    if more.trim().is_empty() {
        l.text.remove(id);
        return;
    }
    let head = l.designed(c).lines().next().unwrap_or("").trim().to_string();
    l.set_text(id, format!("{head}\n{more}"));
}

/// What ออฟฟิศ says while phaid works: looking for Servers (None), joining (true) or leaving
/// (false) the office named.
pub fn office_doing(job: Option<(bool, &str)>) -> String {
    match job {
        None => "กำลังค้นหาเซิร์ฟเวอร์ในเครือข่ายนี้…".into(),
        Some((true, n)) => format!("กำลังติดต่อ {n} ตรวจกุญแจของเซิร์ฟเวอร์ และตรวจ PIN…"),
        Some((false, n)) => format!("กำลังบอก {n} ว่าเครื่องนี้ออกจากออฟฟิศ…"),
    }
}

/// phaid's `office-find` answer as the list's rows: the address (the row's id), the name, a
/// second line with the address and the Server's version.
pub fn servers_found(v: &phai_json::Value) -> Vec<(String, String, String)> {
    v.get("servers")
        .and_then(|a| a.as_array())
        .unwrap_or(&[])
        .iter()
        .filter_map(|s| {
            let a = s.get("address")?.as_str()?;
            let n = s.get("name")?.as_str()?;
            let ver = s.get("version").and_then(|x| x.as_str()).unwrap_or("");
            Some((a.to_string(), n.to_string(), if ver.is_empty() { a.to_string() } else { format!("{a} · เซิร์ฟเวอร์ไผ่ {ver}") }))
        })
        .collect()
}

/// What a fault of `office-join`, `office-leave` or `office-find` means, in words people read.
pub fn office_error(e: &str) -> String {
    // the Server's own refusals first (phai-link's codes), then the way there
    let said = [
        ("refused (wrong-pin)", "PIN ไม่ถูกต้อง ดู PIN อีกครั้งที่ จัดการเซิร์ฟเวอร์ไผ่ > ออฟฟิศ"),
        ("refused (no-pin)", "เซิร์ฟเวอร์ยังไม่ได้เปิดรับเครื่องใหม่ หรือ PIN หมดเวลาแล้ว กด เปิดรับเครื่องใหม่ ที่เซิร์ฟเวอร์ก่อน"),
        ("refused (pin-used)", "PIN นี้ใช้ไปแล้ว ขอ PIN ใหม่ที่เซิร์ฟเวอร์"),
        ("refused (too-fast)", "ลองบ่อยเกินไป รอสักครู่แล้วลองใหม่"),
        ("refused (bad-name)", "ชื่อของเครื่องนี้ใช้ในออฟฟิศไม่ได้ เปลี่ยนชื่อเครื่องแล้วลองใหม่"),
        ("refused (stranger)", "เซิร์ฟเวอร์ไม่รู้จักเครื่องนี้"),
        ("server-changed", "ที่อยู่นี้ตอบด้วยกุญแจอื่น ไม่ใช่เซิร์ฟเวอร์ที่เครื่องนี้รู้จัก ตรวจว่าเป็นเครื่องที่ถูกต้อง"),
        ("the PIN is 6 digits", "PIN มี 6 หลัก"),
        ("not-joined", "เครื่องนี้ไม่ได้อยู่ในออฟฟิศใด"),
        ("mDNS", "ค้นหาในเครือข่ายไม่ได้ พิมพ์ที่อยู่ของเซิร์ฟเวอร์แทน"),
        ("phai-link is not running", "phai-link ไม่ได้ทำงานบนเครื่องนี้"),
    ];
    if let Some((_, t)) = said.iter().find(|(k, _)| e.contains(k)) {
        return t.to_string();
    }
    let lower = e.to_lowercase();
    if ["refused", "timed out", "unreachable", "no address", "failed to lookup", "name or service", "os error"].iter().any(|k| lower.contains(k)) {
        return "ติดต่อเซิร์ฟเวอร์ไม่ได้ ตรวจว่าเปิดเครื่องอยู่ อยู่ในเครือข่ายเดียวกัน และที่อยู่ถูกต้อง".into();
    }
    if lower.contains("phaid") || lower.contains("socket") || lower.contains("connect") {
        return "ตัวดูแลระบบของเครื่อง (phaid) ไม่ตอบ ลองใหม่อีกครั้ง".into();
    }
    format!("ทำไม่สำเร็จ: {}", phai_sys::words::said(e))
}

/// A program on โปรแกรมที่ติดตั้ง: its id (a command, or a Windows program's id), its name, the line under it, its size at the
/// row's right (the owner, 2026-12-29: "file size เอาไว้ขวาสุด"; empty when not known) and its picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgramRow {
    pub id: String,
    pub name: String,
    pub more: String,
    pub size: String,
    pub icon: String,
    /// It has ถอนโปรแกรม, by its "…" and by the right button (a program of the system has none).
    pub removable: bool,
}

/// The programs ค้นหาโปรแกรม finds, as the program panel's search finds them: by either name, or by the command.
fn programs_found<'a>(programs: &'a [ProgramRow], asked: &str) -> Vec<&'a ProgramRow> {
    if asked.is_empty() {
        return programs.iter().collect();
    }
    let names: std::collections::HashMap<&str, [&str; 2]> = crate::shell::apps().iter().map(|a| (a.cmd, [a.th, a.en])).collect();
    let words = programs.iter().map(|p| [p.name.as_str(), p.id.as_str()].into_iter().chain(names.get(p.id.as_str()).copied().into_iter().flatten()));
    phai_surface::find::find(asked, words).into_iter().map(|i| &programs[i]).collect()
}

/// The page a search finds: the first whose name or words hold what was typed.
pub fn search(q: &str, server: bool) -> Option<usize> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    // every page, a group's pages too (ระบบ › เสียง), the same on both editions
    let _ = server;
    PAGES.iter().position(|(id, name, words)| !(*id == "r_windows" && !crate::shell::wine_here()) && (name.to_lowercase().contains(&q) || words.to_lowercase().contains(&q))).map(|i| {
        // เกี่ยวกับเครื่อง is a window of its own: its row on ระบบ leads there
        if PAGES[i].0 == "r_about" { SYSTEM } else { i }
    })
}

/// What the form's methods asked for (a click, or a combo's new choice by the keys).
#[derive(Default)]
pub struct Asked(pub Option<Cp>);

impl ControlPanelEvents for Asked {
    fn page_home(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(0));
    }
    fn page_system(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(SYSTEM));
    }
    fn page_devices(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(DEVICES));
    }
    fn page_display(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(1));
    }
    fn page_sound(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(13));
    }
    fn page_about(&mut self, _: &Control) {
        self.0 = Some(Cp::About);
    }
    fn page_apps(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(4));
    }
    fn page_people(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(5));
    }
    fn go_back(&mut self, _: &Control) {
        self.0 = Some(Cp::Back);
    }
    fn machine_rename(&mut self, _: &Control) {
        self.0 = Some(Cp::MachineRename);
    }
    fn machine_rename_ok(&mut self, _: &Control) {
        self.0 = Some(Cp::MachineRenameOk);
    }
    fn page_network(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(2));
    }
    fn page_look(&mut self, _: &Control) {
        crate::personalize::open();
        self.0 = Some(Cp::Page(3));
    }
    fn look_pick(&mut self, c: &Control) {
        // the form's own control (static), by the id of the one clicked
        self.0 = FORM.get(c.id).map(|f| Cp::Look(f.id));
    }
    fn page_programs(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(PROGRAMS));
    }
    fn page_users(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(ACCOUNTS));
    }
    fn page_time(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(6));
    }
    fn page_windows(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(7));
    }
    fn page_update(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(8));
    }
    fn page_office(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(9));
    }
    fn page_power(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(10));
    }
    fn power_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::PowerChanged);
    }
    fn saver_now(&mut self, _: &Control) {
        self.0 = Some(Cp::SaverNow);
    }
    fn power_defaults(&mut self, _: &Control) {
        self.0 = Some(Cp::PowerDefaults);
    }
    fn page_print(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(11));
    }
    fn print_find(&mut self, _: &Control) {
        self.0 = Some(Cp::PrintFind);
    }
    fn print_add(&mut self, _: &Control) {
        self.0 = Some(Cp::PrintAdd);
    }
    fn pr_default(&mut self, _: &Control) {
        self.0 = Some(Cp::PrintDefault);
    }
    fn pr_test(&mut self, _: &Control) {
        self.0 = Some(Cp::PrintTest);
    }
    fn pr_remove(&mut self, _: &Control) {
        self.0 = Some(Cp::PrintRemove);
    }
    fn pr_prefs(&mut self, _: &Control) {
        self.0 = Some(Cp::PrintPrefs);
    }
    fn job_cancel(&mut self, _: &Control) {
        self.0 = Some(Cp::JobCancel);
    }
    fn page_bt(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(12));
    }
    fn bt_power(&mut self, _: &Control) {
        self.0 = Some(Cp::BtPower);
    }
    fn bt_scan(&mut self, _: &Control) {
        self.0 = Some(Cp::BtScan);
    }
    fn btd_pair(&mut self, _: &Control) {
        self.0 = Some(Cp::BtPair);
    }
    fn btd_connect(&mut self, _: &Control) {
        self.0 = Some(Cp::BtConnect);
    }
    fn btd_disconnect(&mut self, _: &Control) {
        self.0 = Some(Cp::BtDisconnect);
    }
    fn btd_forget(&mut self, _: &Control) {
        self.0 = Some(Cp::BtForget);
    }
    fn ask_yes(&mut self, _: &Control) {
        self.0 = Some(Cp::AskYes);
    }
    fn ask_no(&mut self, _: &Control) {
        self.0 = Some(Cp::AskNo);
    }
    fn office_find(&mut self, _: &Control) {
        self.0 = Some(Cp::OfficeFind);
    }
    fn office_join(&mut self, _: &Control) {
        self.0 = Some(Cp::OfficeJoin);
    }
    fn office_leave(&mut self, _: &Control) {
        self.0 = Some(Cp::OfficeLeave);
    }
    fn page_disk(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(DISK));
    }
    fn page_ssh(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(SSH));
    }
    fn ssh_switch(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Switch));
    }
    fn ssh_make(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Make));
    }
    fn ssh_add(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Add));
    }
    fn ssh_remove(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Remove));
    }
    fn ssh_go(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Go));
    }
    fn ssh_keys_part(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Keys));
    }
    fn ssh_home(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Home));
    }
    fn door_switch(&mut self, _: &Control) {
        self.0 = Some(Cp::Door(crate::helper_ask::DoorAct::Switch));
    }
    fn door_out(&mut self, _: &Control) {
        self.0 = Some(Cp::Door(crate::helper_ask::DoorAct::Out));
    }
    fn ssh_back(&mut self, _: &Control) {
        self.0 = Some(Cp::Ssh(crate::ssh_page::SshAct::Back));
    }
    fn disk_on(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskOn);
    }
    fn disk_off(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskOff);
    }
    fn disk_newkey(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskNewKey);
    }
    fn disk_bkey(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskBackupKey);
    }
    fn disk_cancel(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskCancel);
    }
    fn key_usb(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskUsb);
    }
    fn key_kept(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskKept);
    }
    fn disk_go(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskGo);
    }
    fn disk_back(&mut self, _: &Control) {
        self.0 = Some(Cp::DiskBack);
    }
    fn screen_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::ScreenChanged);
    }
    fn refresh_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::RefreshChanged);
    }
    fn scale_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::ScaleChanged);
    }
    fn text_size_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::TextSize);
    }
    fn volume_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::Volume);
    }
    fn sound_mute(&mut self, _: &Control) {
        self.0 = Some(Cp::Mute);
    }
    fn sound_startup(&mut self, _: &Control) {
        self.0 = Some(Cp::StartupSound);
    }
    fn sound_shutdown(&mut self, _: &Control) {
        self.0 = Some(Cp::ShutdownSound);
    }
    fn sound_chimes(&mut self, _: &Control) {
        self.0 = Some(Cp::Chimes);
    }
    fn restart(&mut self, _: &Control) {
        self.0 = Some(Cp::Restart);
    }
    fn bios(&mut self, _: &Control) {
        self.0 = Some(Cp::Bios);
    }
    fn shutdown(&mut self, _: &Control) {
        self.0 = Some(Cp::Shutdown);
    }
    fn logout(&mut self, _: &Control) {
        self.0 = Some(Cp::Logout);
    }
    fn windows_anim(&mut self, _: &Control) {
        self.0 = Some(Cp::WinAnim);
    }
    fn open_users(&mut self, _: &Control) {
        self.0 = Some(Cp::Users);
    }
    fn open_keys(&mut self, _: &Control) {
        self.0 = Some(Cp::Keys);
    }
    fn open_net(&mut self, _: &Control) {
        self.0 = Some(Cp::Network);
    }
    fn open_fonts(&mut self, _: &Control) {
        self.0 = Some(Cp::Fonts);
    }
    fn layout_changed(&mut self, _: &Control) {
        self.0 = Some(Cp::LayoutChanged);
    }
    fn update_look(&mut self, _: &Control) {
        self.0 = Some(Cp::UpdateLook);
    }

    fn open_update(&mut self, _: &Control) {
        self.0 = Some(Cp::Update);
    }

    fn wine_wayland(&mut self, _: &Control) {
        self.0 = Some(Cp::WineWayland);
    }
    fn dock_hide(&mut self, _: &Control) {
        self.0 = Some(Cp::DockHide);
    }
    fn defaults(&mut self, _: &Control) {
        self.0 = Some(Cp::Defaults);
    }
    fn wifi_power(&mut self, _: &Control) {
        self.0 = Some(Cp::WifiPower);
    }
    fn wifi_scan(&mut self, _: &Control) {
        self.0 = Some(Cp::WifiScan);
    }
    fn wifi_join(&mut self, _: &Control) {
        self.0 = Some(Cp::WifiJoin);
    }
    fn wifi_leave(&mut self, _: &Control) {
        self.0 = Some(Cp::WifiLeave);
    }
    fn wifi_forget(&mut self, _: &Control) {
        self.0 = Some(Cp::WifiForget);
    }
}

/// What a click at (x, y) on a button asks for, the form filling `r`.
pub fn click(r: Rect, l: &mut Live, x: i32, y: i32) -> Option<Cp> {
    let asked = click_in(r, l, x, y);
    look_done(asked, l)
}

/// ปรับแต่ง's control: carried out here (personalize.rs), Nothing left for main.
fn look_done(asked: Option<Cp>, l: &mut Live) -> Option<Cp> {
    match asked {
        Some(Cp::Look(id)) => {
            let en = l.english();
            crate::personalize::act(id, l, en);
            Some(Cp::Nothing)
        }
        other => other,
    }
}

fn click_in(r: Rect, l: &mut Live, x: i32, y: i32) -> Option<Cp> {
    // a switch turns, a slider takes the pointer's place (Look 2), each calls its method
    if let Some(c) = FORM.click_check(r, l, x, y).or_else(|| FORM.slide(r, l, x, y, None).map(|(c, _)| c)) {
        let mut a = Asked::default();
        clicked(&mut a, c);
        return a.0.or(Some(Cp::Nothing));
    }
    if let Some(cc) = FORM.click_combo(r, l, x, y) {
        // opened or closed: the click is spent; a new choice calls its method
        let phai_surface::ComboClick::Chose(c, _, true) = cc else { return Some(Cp::Nothing) };
        let mut a = Asked::default();
        clicked(&mut a, c);
        return a.0.or(Some(Cp::Nothing));
    }
    let c = FORM.hit(r, l, x, y)?;
    let mut a = Asked::default();
    clicked(&mut a, c);
    a.0
}

/// A slider held and dragged: its new value and what it asks for.
pub fn drag(r: Rect, l: &mut Live, x: i32, y: i32, held: &str) -> Option<Cp> {
    let (c, _) = FORM.slide(r, l, x, y, Some(held))?;
    let mut a = Asked::default();
    clicked(&mut a, c);
    look_done(a.0, l)
}

/// Whether (x, y) is on a slider (a press there holds it).
pub fn slider_at(r: Rect, l: &Live, x: i32, y: i32) -> Option<&'static str> {
    FORM.controls.iter().zip(FORM.layout(r)).find(|(c, b)| c.kind == phai_surface::Kind::Slider && !l.hidden.contains(c.id) && b.contains(x, y)).map(|(c, _)| c.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// แผงควบคุม maximized fills the window as Server Manager does (the owner, 2026-12-21: "ด้านในมันน่าจะขยายตาม"):
    /// each page's groups and rows reach the right margin, what sits at a row's right (switches, choices, values)
    /// keeps to it, the home page's two columns of tiles take half the growth each, the pages down the left and the
    /// rows' own words stay; at the designed size nothing moved.
    #[test]
    fn the_control_panel_fills_the_window() {
        let [fw, fh] = FORM.size;
        for (w, h) in [(fw, fh), (1280, 800), (1920, 1080), (2560, 1440)] {
            let area = Rect::new(0, 0, w, h);
            let r = |id: &str| FORM.rect(area, id).unwrap();
            let margin = fw - FORM.get("g_display").unwrap().bounds[0] - FORM.get("g_display").unwrap().bounds[2];
            for g in ["g_display", "g_net", "g_sound", "g_users", "g_time", "g_upd"] {
                assert_eq!((r(g).x, r(g).right()), (260, w - margin), "{w}: {g} across the page");
            }
            for (switch, label) in [("dock_hide", "lbl_dock_hide"), ("chimes", "lbl_chime"), ("mute", "lbl_mute")] {
                assert_eq!(r(switch).right(), w - 1000 + FORM.get(switch).unwrap().bounds[0] + FORM.get(switch).unwrap().bounds[2], "{w}: {switch} at its row's right");
                assert_eq!(r(label).x, FORM.get(label).unwrap().bounds[0], "{w}: {label} where it was");
            }
            // a choice beside another at a row's right moves with it, the gap kept
            assert_eq!(r("refresh").x - r("screen").right(), 8, "{w}: the screen's two choices together");
            let (a, b, c, d) = (r("c_often0"), r("c_often1"), r("c_often2"), r("c_often3"));
            assert_eq!((a.x, b.right(), b.x - a.right()), (260, w - margin, 8), "{w}: two columns with their gap");
            assert!((a.w - b.w).abs() <= 1 && c.w == a.w && d.w == b.w, "{w}: halves {a:?} {b:?}");
            assert_eq!((r("go_programs"), r("go_display")), (a, b), "{w}: the tiles on their cards");
            assert_eq!(r("p_home").x, FORM.get("p_home").unwrap().bounds[0], "{w}: the pages down the left stay");
            // the home page's row of looks stays whole at the left
            assert_eq!(r("h_t5").x, FORM.get("h_t5").unwrap().bounds[0], "{w}: the looks in one row");
        }
    }

    /// Every page has its row in the form, a click on it asks for it, each page shows its own
    /// controls and hides the others', the chosen options are marked, a search finds a page.
    /// The control panel in English (`language = en`; control_panel.en.phs, built in by Phai
    /// Studio): its rows, its labels and its menu's words; Thai again with its own words.
    #[test]
    fn the_control_panel_in_english() {
        let mut l = Live::default();
        crate::control_panel_ui::set_language(&mut l, "en");
        assert!(l.english());
        for (id, en) in [("p_system", "System"), ("p_look", "Personalize"), ("restart", "Restart"), ("search", "Search settings")] {
            assert_eq!(l.designed(FORM.get(id).unwrap()), en, "{id}");
        }
        assert_eq!(crate::control_panel_ui::title_in(l.words), "Phai Settings");
        // the segmented choices refresh fills take the form's words in the language (the machine's
        // language is global: refresh itself is seen in English in the preview, lang=en)
        assert_eq!(l.designed(FORM.get("win_anim").unwrap()), "Fade\nFlow into the dock");
        assert_eq!(l.designed(FORM.get("kb_layout").unwrap()), "Kedmanee\nPattachote");
        crate::control_panel_ui::set_language(&mut l, "");
        assert_eq!(l.designed(FORM.get("p_system").unwrap()), "ระบบ");
        assert!(crate::control_panel_ui::words("lo").is_none(), "no Lao table: its own words");
    }

    /// An adapter with no name of its own (a USB dongle, the test's /dev/vhci, seen on QEMU on
    /// 2026-12-12 as an empty first line) is shown by its kernel name.
    #[test]
    fn an_unnamed_adapter_shows_its_kernel_name() {
        let line = r#"adapter hci0 02:50:48:41:49:00 power=on scan=off visible=off connectable=on rfkill=no version=4.2 """#;
        let a = phai_bluetooth::client::adapter_line(line).expect("an adapter line");
        let mut l = Live::default();
        refresh(&mut l, &View { page: 12, bt: Some(Ok(())), bt_adapters: vec![a.clone()], ..View::default() });
        assert_eq!(l.text.get("bta_0").map(String::as_str), Some("ตัวรับส่ง hci0"));
        let named = phai_bluetooth::client::AdapterLine { name: "โน้ตบุ๊กไผ่".into(), ..a };
        refresh(&mut l, &View { page: 12, bt: Some(Ok(())), bt_adapters: vec![named], ..View::default() });
        assert_eq!(l.text.get("bta_0").map(String::as_str), Some("โน้ตบุ๊กไผ่"));
    }

    /// The side bar's groups as Windows Settings' (the owner, 2026-12-12: "เราควร จัดกลุ่มให้เหมือนๆ กับ
    /// windows"): a group's page is its rows, each row leads to its page, whose title says its
    /// group (ระบบ › เสียง) with the way back; Phai Server has no บลูทูธและอุปกรณ์ and no hole for it.
    #[test]
    fn the_groups() {
        let r = Rect::new(0, 0, 1000, 640);
        let mut l = Live::default();
        refresh(&mut l, &View { page: SYSTEM, ..View::default() });
        assert_eq!(l.text["title"], "ระบบ");
        assert!(l.hidden.contains("back"), "a group's own page: no way back");
        // เริ่มใหม่เข้า BIOS only where the firmware can be asked, and on no other page
        assert!(l.hidden.contains("bios"));
        let mut b = Live::default();
        refresh(&mut b, &View { page: SYSTEM, bios: true, ..View::default() });
        assert!(!b.hidden.contains("bios"));
        let mut b = Live::default();
        refresh(&mut b, &View { page: 0, bios: true, ..View::default() });
        assert!(b.hidden.contains("bios"));
        for id in ["r_display", "r_sound", "r_power", "r_about", "c_display", "restart", "shutdown", "logout"] {
            assert!(!l.hidden.contains(id), "{id} on ระบบ");
        }
        assert!(!l.hidden.contains("p_devices"), "printers under บลูทูธและอุปกรณ์");
        let row = FORM.rect(r, "r_sound").unwrap();
        assert_eq!(click(r, &mut l, row.x + 300, row.y + 20), Some(Cp::Page(13)));
        // its page: ระบบ › เสียง, ‹ ระบบ back, the side bar's ระบบ lit
        let v = View { page: 13, volume: Some((40, false)), ..View::default() };
        refresh(&mut l, &v);
        assert_eq!(l.text["title"], "ระบบ › เสียง");
        assert_eq!(l.text["back"], "‹ ระบบ");
        assert!(!l.hidden.contains("back") && !l.hidden.contains("volume") && l.hidden.contains("r_sound"));
        assert!(l.checked.contains("p_system"));
        let back = FORM.rect(r, "back").unwrap();
        assert_eq!(click(r, &mut l, back.x + 10, back.y + 10), Some(Cp::Back));
        assert_eq!((parent(13, false), parent(12, false), parent(11, false), parent(11, true), parent(9, false), parent(7, false), parent(3, false)), (SYSTEM, DEVICES, DEVICES, DEVICES, ACCOUNTS, PROGRAMS, 3));
        // the rows say what each is now
        assert_eq!(l.text["r_sound"], "เสียง\nความดัง 40%");
        // Phai Server: the same pages, the same places (one set: "ต้องเป็นชุดเดียวกัน")
        let mut s = Live::default();
        refresh(&mut s, &View { page: SYSTEM, server: true, ..View::default() });
        let mut d = Live::default();
        refresh(&mut d, &View { page: SYSTEM, server: false, ..View::default() });
        assert_eq!(s.hidden, d.hidden, "ระบบ shows the same on both editions");
        assert_eq!((search("หูฟัง", false), search("หูฟัง", true), search("ดัง", false)), (Some(12), Some(12), Some(13)));
        // in English
        let mut e = Live::default();
        crate::control_panel_ui::set_language(&mut e, "en");
        refresh_in(&mut e, &View { page: 13, volume: Some((40, true)), ..View::default() }, "en");
        assert_eq!(e.text["title"], "System › Sound");
        assert_eq!(e.text["r_sound"], "Sound\nMuted");
    }

    /// หน้าแรก: เปลี่ยนชื่อ opens a box for the name in its place; what it said under the card; the
    /// network and the update as cards that lead to their pages.
    #[test]
    fn the_home_page() {
        let r = Rect::new(0, 0, 1000, 640);
        let mut l = Live::default();
        refresh(&mut l, &View { page: 0, net: "eth0 · 10.0.2.15".into(), ..View::default() });
        assert!(!l.hidden.contains("machine_rename") && l.hidden.contains("machine_newname") && l.hidden.contains("machine_note"));
        assert_eq!(l.text["h_net"], "เครือข่าย\neth0 · 10.0.2.15");
        let b = FORM.rect(r, "machine_rename").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(Cp::MachineRename));
        let h = FORM.rect(r, "h_net").unwrap();
        assert_eq!(click(r, &mut l, h.x + 100, h.y + 20), Some(Cp::Page(2)));
        refresh(&mut l, &View { page: 0, renaming: true, machine_note: "พิมพ์ชื่อใหม่ของเครื่องก่อน".into(), ..View::default() });
        assert!(l.hidden.contains("machine_rename") && !l.hidden.contains("machine_newname") && !l.hidden.contains("machine_rename_ok") && !l.hidden.contains("machine_note"));
        let ok = FORM.rect(r, "machine_rename_ok").unwrap();
        assert_eq!(click(r, &mut l, ok.x + 5, ok.y + 5), Some(Cp::MachineRenameOk));
        for k in 0..6 {
            assert!(l.images.contains_key(&format!("h_t{k}")) && !l.hidden.contains(&format!("h_t{k}")), "theme {k}");
        }
        assert!(l.images.contains_key("machine_wall"));
    }

    #[test]
    fn the_pages_and_their_controls() {
        let r = Rect::new(50, 40, 1000, 640);
        for (i, (id, name, _)) in PAGES.iter().enumerate() {
            let c = FORM.get(id).expect("a row for each page");
            assert_eq!(c.text.lines().next(), Some(*name));
            // its row: in the side bar, or on its group's page
            let mut l = Live::default();
            refresh(&mut l, &View { page: parent(i, false), ..View::default() });
            // โปรแกรม Windows: hidden where Wine is not installed, and its words find no page
            if *id == "r_windows" && !crate::shell::wine_here() {
                assert!(l.hidden.contains("r_windows"));
                assert_eq!(search("wine", false), None);
                continue;
            }
            let b = FORM.rect(r, id).unwrap();
            assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(if *id == "r_about" { Cp::About } else { Cp::Page(i) }), "{id}");
            for own in ON_PAGE[i] {
                assert!(FORM.get(own).is_some(), "{own} is in the form");
            }
        }
        // the screen's sizes in a combo: ตามจอ (with what it gives) first, then every mode
        let mut l = Live::default();
        let modes = vec![(2880, 1800), (1920, 1200), (1280, 800)];
        refresh(&mut l, &View { page: 1, size: (2880, 1800), auto: true, modes: modes.clone(), scale: 200, ..View::default() });
        assert!(!l.hidden.contains("screen") && l.hidden.contains("apps") && l.hidden.contains("win_anim"));
        // ซ่อนแถบบนและ Dock เมื่อหน้าต่างเต็มจอ: a switch on หน้าจอ, as the setting is, under the text group
        assert!(!l.hidden.contains("dock_hide") && !l.checked.contains("dock_hide"));
        let r = Rect::new(0, 0, FORM.size[0] as i32, FORM.size[1] as i32);
        assert!(FORM.rect(r, "g_dock").unwrap().y >= FORM.rect(r, "g_text").unwrap().bottom() + 8);
        let mut on = Live::default();
        refresh(&mut on, &View { page: 1, dock_hide: true, ..View::default() });
        assert!(on.checked.contains("dock_hide"));
        let b = FORM.rect(r, "dock_hide").unwrap();
        assert_eq!(click(r, &mut on, b.x + 5, b.y + 5), Some(Cp::DockHide));
        assert_eq!(l.combos["screen"].items, ["ตามจอ (2880 × 1800)", "2880 × 1800", "1920 × 1200", "1280 × 800"]);
        assert_eq!(l.chosen_index("screen"), Some(0));
        // the scale: ตามจอ with what it gives, then every size Windows offers
        assert_eq!(l.combos["text_scale"].items.len(), 1 + crate::shell::scale_choices().len());
        assert_eq!(l.combos["text_scale"].items[0], "ตามจอ (200%)");
        assert_eq!(l.chosen_index("text_scale"), Some(0));
        // a click opens it (spent, nothing more), a click on an item chooses it and says so
        let b = FORM.rect(r, "text_scale").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(Cp::Nothing));
        let list = phai_surface::combo::list_rect(b, &l.combos["text_scale"], r);
        let y = list.y + 4 + phai_surface::combo::ROW * 3 + 5;
        assert_eq!(click(r, &mut l, b.x + 20, y), Some(Cp::ScaleChanged));
        assert_eq!(l.chosen_index("text_scale"), Some(3), "100% (after ตามจอ, 80% and 90%)");
        // the size chosen is marked when it is not ตามจอ
        refresh(&mut l, &View { page: 1, size: (1920, 1200), auto: false, modes, scale: 150, scale_chosen: true, ..View::default() });
        assert_eq!((l.chosen_index("screen"), l.chosen_index("text_scale")), (Some(2), Some(5)), "150%");
        assert_eq!(l.combos["text_scale"].items[0], "ตามจอ");
        // the one the screen itself asks for says so, wherever it is in the list
        refresh(&mut l, &View { page: 1, size: (1920, 1200), best: Some((1920, 1200)), modes: vec![(2880, 1800), (1920, 1200)], ..View::default() });
        assert_eq!(l.combos["screen"].items, ["ตามจอ", "2880 × 1800", "1920 × 1200 (แนะนำ)"]);
        // the refresh: ตามจอ with the rate now, then each the screen has at its size; one chosen
        refresh(&mut l, &View { page: 1, rates: vec![90, 60], hz: 90, ..View::default() });
        assert!(!l.hidden.contains("refresh"));
        assert_eq!(l.combos["refresh"].items, ["ตามจอ (90 Hz)", "90 Hz", "60 Hz"]);
        assert_eq!(l.chosen_index("refresh"), Some(0));
        refresh(&mut l, &View { page: 1, rates: vec![90, 60], hz: 60, hz_chosen: Some(60), ..View::default() });
        assert_eq!(l.combos["refresh"].items[0], "ตามจอ", "chosen: ตามจอ without a rate");
        assert_eq!(l.chosen_index("refresh"), Some(2));
        // a button of another page is hidden, and so not clicked
        let b = FORM.rect(r, "wifi_scan").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), None);
        let v = View { page: 4, programs: vec![ProgramRow { id: "calc".into(), name: "เครื่องคิดเลข".into(), more: "โปรแกรมของไผ่".into(), size: "6.4 MB".into(), icon: "calc".into(), removable: true }], ..View::default() };
        refresh(&mut l, &v);
        assert_eq!(l.lists.get("apps").map(|x| x.rows.len()), Some(1));
        assert!(l.lists["apps"].rows[0].program, "its own picture, as in the dock");
        assert_eq!(l.lists["apps"].rows[0].cells, ["6.4 MB"], "its size at the right");
        assert_eq!(l.lists["apps"].rows[0].menu, ["ถอนโปรแกรม"], "its one thing to do");
        // ค้นหาโปรแกรม: by the Thai name, by the English one, by neither; empty again: all of them
        let p = |id: &str, name: &str, icon: &str| ProgramRow { id: id.into(), name: name.into(), icon: icon.into(), ..Default::default() };
        let v = View { page: 4, programs: vec![p("phai-view", "ดูรูปไผ่", "photos"), p("phai-music", "เพลงไผ่", "music"), p("app firefox", "Firefox ESR", "")], ..View::default() };
        for (asked, ids) in [("เพลง", vec!["phai-music"]), ("photos", vec!["phai-view"]), ("FIRE", vec!["app firefox"]), ("ไม่มีแน่", vec![]), ("  ", vec!["phai-view", "phai-music", "app firefox"])] {
            l.edits.entry("apps_find".into()).or_default().text = asked.into();
            refresh(&mut l, &v);
            assert_eq!(l.lists["apps"].rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ids, "{asked}");
        }
        assert_eq!(l.lists["apps"].rows[2].icon, "window", "no picture of its own that can be read");
        l.edits.clear();
        assert_eq!(search("แรม", false), Some(SYSTEM), "the row that opens เกี่ยวกับเครื่องนี้");
        assert_eq!((search("เกษมณี", false), search("ถอน", false), search("จอ", false), search("", false)), (Some(6), Some(4), Some(1), None));
    }

    /// ปรับแต่ง: the page shows its main part (the six colour families with their pictures, the rows), a row
    /// opens พื้นหลัง or สี and ‹ ปรับแต่ง comes back, each part only its own controls, every one
    /// inside the window; a theme clicked is the look drawn and is marked; nothing is written (tried
    /// on only).
    #[test]
    fn the_personalize_page() {
        use crate::personalize::{self as p, Sub};
        use phai_surface::look::{Look, Wallpaper};
        let _one = p::trying();
        let r = Rect::new(0, 0, 1000, 640);
        p::try_on(Look::default());
        p::open();
        let mut l = Live::default();
        let v = View { page: 3, ..View::default() };
        refresh(&mut l, &v);
        for id in p::all() {
            let c = FORM.get(id).unwrap_or_else(|| panic!("{id} is in the form"));
            let b = FORM.rect(r, c.id).unwrap();
            assert!(b.x >= 250 && b.right() <= r.right() && b.y >= 14 && b.bottom() <= r.bottom(), "{id} {b:?} inside");
        }
        for id in p::MAIN {
            assert!(!l.hidden.contains(*id), "{id} on ปรับแต่ง");
        }
        for id in ["lk_back", "lk_kind", "lk_mode", "lk_a0", "g_lkb", "g_lkc"] {
            assert!(l.hidden.contains(id), "{id} not on ปรับแต่ง");
        }
        assert_eq!(l.images.get("lk_t0").map(|i| (i.w, i.h)), Some(p::TILE));
        assert_eq!(l.images.get("lk_set0").map(|i| (i.w, i.h)), Some(p::SET_TILE));
        assert!(l.images.contains_key("lk_preview"));
        // light, dark or by the time beside the themes, on the main part only
        assert_eq!(l.chosen_index("lk_tmode"), Some(1));
        // พื้นหลัง and back
        let b = FORM.rect(r, "lk_go_bg").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(Cp::Nothing));
        assert_eq!(p::sub(), Sub::Background);
        assert!(!l.hidden.contains("lk_kind") && l.hidden.contains("lk_set0") && l.hidden.contains("lk_mode"));
        assert_eq!(l.text["title"], "ปรับแต่ง › พื้นหลัง");
        assert_eq!(l.chosen_index("lk_kind"), Some(0));
        // Phai's own wallpapers: a click wears one, and a theme chosen later keeps it
        assert!(l.checked.contains("lk_g0") && !l.hidden.contains("lk_g3"));
        assert_eq!(l.text["lk_g2"], "หมอกเช้า");
        let b = FORM.rect(r, "lk_g2").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert_eq!(p::look().wallpaper, Wallpaper::Dawn);
        assert!(l.checked.contains("lk_g2") && !l.checked.contains("lk_g0"));
        assert_eq!(p::look().choose("ocean").wallpaper, Wallpaper::Dawn);
        let b = FORM.rect(r, "lk_g0").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert_eq!(p::look().wallpaper, Wallpaper::Grove);
        let b = FORM.rect(r, "lk_back").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(Cp::Nothing));
        assert_eq!(p::sub(), Sub::Main);
        // สี
        let b = FORM.rect(r, "lk_go_col").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert!(!l.hidden.contains("lk_mode") && !l.hidden.contains("lk_w3") && l.hidden.contains("lk_kind"));
        assert!(l.checked.contains("lk_a_auto") && l.checked.contains("lk_w_auto"));
        assert!(l.off.contains("lk_frompic"), "the picture's colour only with a picture");
        // a colour of the accents: chosen and marked
        let b = FORM.rect(r, "lk_a2").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert_eq!(p::look().accent, Some(phai_surface::look::ACCENTS[2]));
        assert!(l.checked.contains("lk_a2") && !l.checked.contains("lk_a_auto"));
        // a theme's colours: the look, marked, its accent its own again, the picture kept
        // (the second of the six families: blue)
        let b = FORM.rect(r, "lk_t1").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert_eq!(p::look().theme, "ocean");
        assert_eq!(p::look().accent, None);
        assert!(l.checked.contains("lk_t1") && !l.checked.contains("lk_t0"));
        assert_eq!(p::look().wallpaper, Wallpaper::Grove);
        // a set on the main part: the picture and the colours together
        p::open();
        refresh(&mut l, &v);
        let b = FORM.rect(r, "lk_set3").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert_eq!((p::look().wallpaper, p::look().theme.as_str()), (Wallpaper::Lake, "ocean"));
        let b = FORM.rect(r, "lk_set0").unwrap();
        click(r, &mut l, b.x + 5, b.y + 5);
        assert_eq!((p::look().wallpaper, p::look().theme.as_str()), (Wallpaper::Grove, "grove"));
        assert!(l.checked.contains("lk_set0"));
        // another page: none of ปรับแต่ง's
        refresh(&mut l, &View { page: 1, ..View::default() });
        for id in p::all() {
            assert!(l.hidden.contains(id), "{id} hidden on another page");
        }
        p::try_on(Look::default());
        phai_surface::look::set(None, 12, None);
    }

    /// พลังงานและแบตเตอรี่: every choice filled from the settings and read back the same; what the
    /// machine cannot do is not offered (hibernate), and a choice it cannot do falls back (a lid set
    /// to hibernate shows sleep); with no battery its column and group are hidden, with no lid the
    /// row says so; inside the window, nothing over another.
    /// เสียงตอนเปิดเครื่อง and เสียงตอนปิดเครื่อง: each its own switch on เสียง, on by default, the same on both
    /// editions; with the system sounds off both show off and cannot be pressed.
    #[test]
    fn the_startup_and_shutdown_sounds_switches() {
        let r = Rect::new(0, 0, 1000, 640);
        for server in [false, true] {
            let mut l = Live::default();
            let v = View { page: 13, server, volume: Some((40, false)), chimes: true, startup_sound: true, shutdown_sound: false, ..View::default() };
            refresh(&mut l, &v);
            assert!(l.checked.contains("startup_sound") && !l.checked.contains("shutdown_sound"));
            assert!(!l.hidden.contains("startup_sound") && !l.hidden.contains("shutdown_sound"), "server {server}");
            assert_eq!(FORM.get("lbl_startup").map(|c| c.text), Some("เสียงตอนเปิดเครื่อง"));
            let sw = FORM.rect_live(r, &l, "startup_sound").unwrap();
            assert_eq!(click(r, &mut l, sw.x + 10, sw.y + 10), Some(Cp::StartupSound));
            let sw = FORM.rect_live(r, &l, "shutdown_sound").unwrap();
            assert_eq!(click(r, &mut l, sw.x + 10, sw.y + 10), Some(Cp::ShutdownSound));
            refresh(&mut l, &View { chimes: false, ..v });
            assert!(!l.checked.contains("startup_sound") && l.off.contains("startup_sound") && l.off.contains("shutdown_sound"));
        }
    }

    #[test]
    fn the_power_page() {
        use crate::power::*;
        let r = Rect::new(0, 0, 1000, 640);
        let caps = Caps { lid: true, battery: true, sleep: Some("mem"), hibernate: true, modes: ModeHow { prefs: vec!["power".into(), "balance_performance".into(), "performance".into()], ..ModeHow::default() }, backlight: true, server: false };
        let mut set = Settings::default();
        set.ac.screen_off = 45;
        set.dc.sleep = 0;
        set.dc.lid = Act::Hibernate;
        set.ac.button = Act::Ask;
        set.dc.mode = Mode::Efficiency;
        set.saver_at = 100;
        set.critical = Act::Shutdown;
        set.keep_full = false;
        let battery = Some(Reading { percent: 76, plugged: false, charging: false, minutes: Some(195), health: Some(91), unread: false });
        let v = View { page: 10, power: set.clone(), power_caps: caps.clone(), battery, saver: true, ..View::default() };
        let mut l = Live::default();
        refresh(&mut l, &v);
        assert_eq!((l.text["batt_pct"].as_str(), l.text["batt_state"].as_str()), ("76%", "ใช้แบตเตอรี่ · ใช้ได้อีกประมาณ 3 ชม. 15 นาที"));
        assert_eq!(l.text["batt_health"], "ความจุ 91% ของตอนใหม่");
        assert!(l.checked.contains("saver_now") && !l.checked.contains("keep_full") && l.checked.contains("wake_lock"));
        assert_eq!(l.combos["lid_dc"].items, ["ไม่ต้องทำอะไร", "พักเครื่อง", "ไฮเบอร์เนต", "ปิดเครื่อง", "ปิดจอ"]);
        assert_eq!(l.chosen_index("lid_dc"), Some(2));
        assert_eq!(l.combos["off_ac"].items[l.chosen_index("off_ac").unwrap()], "45 นาที");
        assert_eq!(l.combos["sleep_dc"].items[l.chosen_index("sleep_dc").unwrap()], "ไม่พัก");
        assert_eq!(l.combos["saver_at"].items[l.chosen_index("saver_at").unwrap()], "ตลอดเวลา");
        assert_eq!(power_from(&l, &caps, None, &Settings::default()), set, "read back the same");
        assert_eq!(l.combos["lock"].items[l.chosen_index("lock").unwrap()], "10 นาที");
        assert_eq!(l.combos["lock"].items[0], "ไม่ล็อก");
        // a choice changed in the form is read
        l.choose("button_dc", Some(2));
        l.choose("lock", Some(0));
        assert_eq!(power_from(&l, &caps, None, &set).lock, 0, "never");
        // the office's 10 minutes: only up to them, the row says so, and a later choice shows as theirs
        let mut set30 = set.clone();
        set30.lock = 30;
        let mut lo = Live::default();
        refresh(&mut lo, &View { page: 10, power: set30.clone(), power_caps: caps.clone(), battery, lock_most: Some(10), ..View::default() });
        assert_eq!(lo.text["lbl_lock"], "ล็อกหน้าจอ (ออฟฟิศกำหนดไม่เกิน 10 นาที)");
        assert_eq!(lo.combos["lock"].items, ["1 นาที", "2 นาที", "3 นาที", "5 นาที", "10 นาที"]);
        assert_eq!(lo.chosen_index("lock"), Some(4));
        lo.choose("lock", Some(1));
        assert_eq!(power_from(&lo, &caps, Some(10), &set30).lock, 2);
        // the policy gone (another person): the form's own words back
        refresh(&mut lo, &View { page: 10, power: set30, power_caps: caps.clone(), battery, ..View::default() });
        assert!(!lo.text.contains_key("lbl_lock") && lo.combos["lock"].items[0] == "ไม่ล็อก");
        // no battery: no battery column, the lock's too
        let mut lm = Live::default();
        refresh(&mut lm, &View { page: 10, power: set.clone(), power_caps: caps.clone(), ..View::default() });
        assert!(lm.hidden.contains("off_dc") && !lm.hidden.contains("lock"));
        assert_eq!(power_from(&l, &caps, None, &set).dc.button, Act::Shutdown, "{:?}", l.combos["button_dc"].items);
        // nothing over another and all inside, among what shows
        let shown: Vec<_> = FORM.controls.iter().filter(|c| POWER.contains(&c.id) && !l.hidden.contains(c.id)).collect();
        for a in &shown {
            let ra = FORM.rect(r, a.id).unwrap();
            assert!(ra.x >= 240 && ra.right() <= 1000 && ra.bottom() <= 640, "{} {ra:?}", a.id);
            for b in &shown {
                let rb = FORM.rect(r, b.id).unwrap();
                let holder = |c: &str| c.starts_with("g_") || c.starts_with("l_");
                if a.id < b.id && !holder(a.id) && !holder(b.id) {
                    assert!(!ra.intersects(&rb), "{} over {}", a.id, b.id);
                }
            }
        }
        // no hibernate here: not offered; the lid's hibernate shows as sleep
        let small = Caps { hibernate: false, lid: false, battery: false, ..caps.clone() };
        let mut l = Live::default();
        refresh(&mut l, &View { page: 10, power: set.clone(), power_caps: small.clone(), battery: None, ..View::default() });
        assert!(!l.combos["critical_do"].items.contains(&"ไฮเบอร์เนต".to_string()));
        assert!(l.hidden.contains("lid_ac") && l.text["lbl_lid"].contains("ไม่มีฝาจอ"));
        assert!(BATTERY_ONLY.iter().all(|id| l.hidden.contains(*id)), "no battery: its side hidden");
        assert_eq!(l.text["batt_pct"], "ใช้ไฟบ้าน");
        assert_eq!(power_from(&l, &small, None, &set).dc.lid, Act::Hibernate, "a lid not shown is not read");
        // a machine that cannot sleep says so in its combo
        let mut l = Live::default();
        refresh(&mut l, &View { page: 10, power: set, power_caps: Caps { sleep: None, ..caps }, ..View::default() });
        assert_eq!(l.combos["sleep_ac"].items, ["พักเครื่องไม่ได้"]);
    }

    /// เครื่องพิมพ์: the printers with the default marked and chosen first, the chosen one's card
    /// (its state, the inks it says, what it is), its choices from what it takes and read back,
    /// its queue; with none, only the search; a printer that does not answer says so; inside the
    /// window, nothing over another.
    #[test]
    fn the_printers_page() {
        use phai_print::printers::*;
        let r = Rect::new(0, 0, 1000, 640);
        let mut list = Printers::default();
        let mut a = Printer::new("Brother HL-L2350DW", "ipp://192.168.1.40/ipp/print");
        a.location = "ห้องบัญชี".into();
        list.add(a.clone());
        let mut b = Printer::new("HP Color LaserJet", "ipp://192.168.1.41/ipp/print");
        b.color = false;
        b.sides = Sides::Long;
        list.add(b.clone());
        list.default = Some(b.uri.clone());
        let st = Status {
            model: "HP Color LaserJet MFP M283fdw".into(),
            state: State::Busy,
            reasons: vec!["toner-low-warning".into()],
            markers: vec![Marker { name: "Black".into(), color: "#000000".into(), level: 12, low: 15 }, Marker { name: "Cyan".into(), color: "#00FFFF".into(), level: -3, low: 15 }],
            media: vec![A4.into(), "na_letter_8.5x11in".into()],
            color: true,
            sides: Sides::ALL.to_vec(),
            qualities: vec![Quality::Normal, Quality::High],
            raster: true,
            ..Status::default()
        };
        let jobs = vec![Job { id: 7, name: "รายงาน.pdf".into(), user: "ไผ่".into(), state: 5, pages: None }, Job { id: 8, name: String::new(), user: String::new(), state: 3, pages: None }];
        let v = View { page: 11, printers: list.clone(), printer_status: Some((b.uri.clone(), Ok(st.clone()))), jobs: jobs.clone(), ..View::default() };
        let mut l = Live::default();
        refresh(&mut l, &v);
        let rows = &l.lists["printers"].rows;
        assert_eq!(rows.iter().map(|r| r.words.as_str()).collect::<Vec<_>>(), ["Brother HL-L2350DW", "HP Color LaserJet"]);
        assert_eq!((rows[0].more.as_str(), rows[1].cells.clone()), ("ห้องบัญชี", vec!["เครื่องหลัก".to_string()]));
        assert_eq!(chosen_printer(&l).as_deref(), Some(b.uri.as_str()), "the default chosen first");
        assert_eq!(l.text["pr_state"], "กำลังพิมพ์ · หมึกใกล้หมด");
        assert_eq!(l.text["pr_where"], "HP Color LaserJet MFP M283fdw · ipp://192.168.1.41/ipp/print");
        assert_eq!((l.text["ink_l0"].as_str(), l.text["ink_p0"].as_str(), l.text["ink_p1"].as_str()), ("Black", "12%", "ยังมี"));
        assert!(l.hidden.contains("ink_l2") && l.hidden.contains("ink3") && !l.hidden.contains("ink1"), "two inks, two rows");
        assert!(l.hidden.contains("pr_default"), "it is the default already");
        assert_eq!(l.combos["pr_paper"].items, ["A4 (210 × 297 มม.)", "Letter (8.5 × 11 นิ้ว)"]);
        assert_eq!((l.chosen_index("pr_color"), l.chosen_index("pr_sides")), (Some(1), Some(1)), "ขาวดำ, long edge");
        assert_eq!(l.lists["jobs"].rows.iter().map(|r| (r.words.as_str(), r.more.as_str())).collect::<Vec<_>>(), [("รายงาน.pdf", "กำลังพิมพ์ · ไผ่"), ("งาน #8", "รอพิมพ์")]);
        assert!(l.hidden.contains("job_cancel"), "no job chosen: nothing to cancel");
        l.lists.get_mut("jobs").unwrap().chosen = Some(1);
        assert_eq!(chosen_job(&l, &v), Some(8));
        assert_eq!(print_prefs_from(&l, Some(&st), &b), b, "read back the same");
        l.choose("pr_paper", Some(1));
        l.choose("pr_quality", Some(1));
        let p = print_prefs_from(&l, Some(&st), &b);
        assert_eq!((p.paper.as_str(), p.quality), ("na_letter_8.5x11in", Quality::High));
        // nothing over another and all inside, among what shows
        let shown: Vec<_> = FORM.controls.iter().filter(|c| PRINT.contains(&c.id) && !l.hidden.contains(c.id)).collect();
        for x in &shown {
            let rx = FORM.rect(r, x.id).unwrap();
            assert!(rx.x >= 240 && rx.right() <= 1000 && rx.bottom() <= 640, "{} {rx:?}", x.id);
            for y in &shown {
                let ry = FORM.rect(r, y.id).unwrap();
                let holder = |c: &str| c.starts_with("g_") || c.starts_with("l_");
                if x.id < y.id && !holder(x.id) && !holder(y.id) {
                    assert!(!rx.intersects(&ry), "{} over {}", x.id, y.id);
                }
            }
        }
        // the other printer chosen, not answered yet: what is known of it, its choices as kept
        l.lists.get_mut("printers").unwrap().chosen = Some(0);
        refresh(&mut l, &v);
        assert_eq!((l.text["pr_state"].as_str(), l.text["pr_where"].as_str()), ("กำลังถามเครื่องพิมพ์...", "ห้องบัญชี · ipp://192.168.1.40/ipp/print"));
        assert_eq!(l.combos["pr_paper"].items, ["A4 (210 × 297 มม.)"]);
        assert!(l.hidden.contains("ink_l0") && !l.hidden.contains("pr_default"));
        // it does not answer
        let v2 = View { printer_status: Some((a.uri.clone(), Err("ไม่ตอบภายใน 10 วินาที".into()))), ..v };
        refresh(&mut l, &v2);
        assert_eq!(l.text["pr_state"], "ติดต่อไม่ได้ (ไม่ตอบภายใน 10 วินาที)");
        assert_eq!(l.lists["printers"].rows[0].more, "ติดต่อไม่ได้");
        // none at all: only the search and the note
        let mut l = Live::default();
        refresh(&mut l, &View { page: 11, print_note: "กำลังค้นหาเครื่องพิมพ์ในเครือข่าย...".into(), ..View::default() });
        assert!(PRINTER_ONLY.iter().all(|id| l.hidden.contains(*id)));
        assert!(!l.hidden.contains("print_find") && !l.hidden.contains("printers"));
        assert_eq!(l.text["print_note"], "กำลังค้นหาเครื่องพิมพ์ในเครือข่าย...");
        // why, in words
        assert_eq!(print_error("Os { code: 111, kind: ConnectionRefused, message: \"x\" }"), "เครื่องปฏิเสธการเชื่อมต่อ (ไม่ได้เปิด IPP?)");
        assert_eq!(print_error("Io(Kind(UnexpectedEof))"), "เครื่องตัดการเชื่อมต่อก่อนตอบ (งานอาจไปถึงแล้ว ดูในคิวงาน)");
        assert_eq!(print_error("HTTP 404"), "เครื่องตอบ HTTP 404 (ที่อยู่อาจผิด เช่น /ipp/print)");
        assert!(print_address_trouble("ipps://p/ipp/print").contains("ipps://"));
    }

    /// เครือข่าย: the Wi-Fi networks in a list, the password box with its eye, the buttons; none of
    /// it on a machine without Wi-Fi, only the power button while Wi-Fi is off.
    #[test]
    fn the_wifi_page() {
        let r = Rect::new(50, 40, 1000, 640);
        let mut l = Live::default();
        let nets = vec![("/n/1".to_string(), "office".to_string(), "เชื่อมต่อแล้ว · สัญญาณดี".to_string(), "ok".to_string()), ("/n/2".into(), "บ้านไผ่".into(), "สัญญาณดีมาก · มีรหัสผ่าน".into(), "key".into())];
        refresh(&mut l, &View { page: 2, wifi_on: Some(true), wifi: nets.clone(), ..View::default() });
        for id in ["wifi", "wifi_pass", "wifi_join", "wifi_scan", "wifi_power"] {
            assert!(!l.hidden.contains(id), "{id}");
        }
        assert!(l.hidden.contains("line3") && l.hidden.contains("apps"));
        assert_eq!(FORM.get("wifi_pass").map(|c| c.class), Some("password"), "dots and the eye");
        assert_eq!(l.lists["wifi"].rows.len(), 2);
        // a row chosen stays chosen when the list is read again
        l.lists.get_mut("wifi").unwrap().chosen = Some(1);
        refresh(&mut l, &View { page: 2, wifi_on: Some(true), wifi: nets.into_iter().rev().collect(), ..View::default() });
        assert_eq!(l.chosen("wifi").map(|r| r.id.as_str()), Some("/n/2"));
        for (id, cp) in [("wifi_join", Cp::WifiJoin), ("wifi_scan", Cp::WifiScan), ("wifi_leave", Cp::WifiLeave), ("wifi_forget", Cp::WifiForget), ("wifi_power", Cp::WifiPower)] {
            let b = FORM.rect(r, id).unwrap();
            assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(cp), "{id}");
        }
        refresh(&mut l, &View { page: 2, wifi_on: Some(false), ..View::default() });
        assert!(l.hidden.contains("wifi") && !l.hidden.contains("wifi_power"));
        assert_eq!(l.text.get("wifi_power").map(String::as_str), Some("เปิด Wi-Fi"));
        refresh(&mut l, &View { page: 2, wifi_on: None, ..View::default() });
        assert!(l.hidden.contains("wifi_power") && l.hidden.contains("wifi"));
        // the cards' addresses are set with or without Wi-Fi
        let b = FORM.rect(r, "open_net").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(Cp::Network));
    }

    /// ออฟฟิศ: in no office, the Servers found, the address, the PIN and เข้าร่วม (a lone Server
    /// chosen at once); in one, only ออกจากออฟฟิศ; an office person, or someone not an owner,
    /// neither; each button asks for its own.
    #[test]
    fn the_office_page() {
        let r = Rect::new(50, 40, 1000, 640);
        let mut l = Live::default();
        let one = vec![("192.168.1.20".to_string(), "phai-office".to_string(), "192.168.1.20 · เซิร์ฟเวอร์ไผ่ 0.1.0".to_string())];
        refresh(&mut l, &View { page: 9, office_may: true, servers: one.clone(), office_note: "พบ".into(), ..View::default() });
        for id in ["servers", "office_addr", "office_pin", "office_join", "office_find", "office_note"] {
            assert!(!l.hidden.contains(id), "{id}");
        }
        assert!(l.hidden.contains("office_leave") && l.hidden.contains("wifi"));
        assert_eq!(l.chosen("servers").map(|r| r.id.as_str()), Some("192.168.1.20"), "the only one chosen");
        assert_eq!(l.text.get("office_note").map(String::as_str), Some("พบ"));
        for (id, cp) in [("office_join", Cp::OfficeJoin), ("office_find", Cp::OfficeFind)] {
            let b = FORM.rect(r, id).unwrap();
            assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(cp), "{id}");
        }
        // its row on บัญชี
        let mut a = Live::default();
        refresh(&mut a, &View { page: ACCOUNTS, ..View::default() });
        let row = FORM.rect(r, "r_office").unwrap();
        assert_eq!(click(r, &mut a, row.x + 5, row.y + 5), Some(Cp::Page(9)));
        assert_eq!(search("PIN", false), Some(9));
        // two found: none chosen for the person
        let mut two = one.clone();
        two.push(("10.0.0.5".into(), "phai-branch".into(), String::new()));
        let mut l = Live::default();
        refresh(&mut l, &View { page: 9, office_may: true, servers: two, ..View::default() });
        assert_eq!(l.chosen("servers"), None);
        // in an office
        refresh(&mut l, &View { page: 9, office_may: true, office: Some("phai-office".into()), ..View::default() });
        assert!(!l.hidden.contains("office_leave") && l.hidden.contains("servers") && l.hidden.contains("office_pin"));
        let b = FORM.rect(r, "office_leave").unwrap();
        assert_eq!(click(r, &mut l, b.x + 5, b.y + 5), Some(Cp::OfficeLeave));
        // not the machine's owner: nothing to press
        refresh(&mut l, &View { page: 9, office_may: false, office: Some("phai-office".into()), ..View::default() });
        assert!(l.hidden.contains("office_leave") && l.hidden.contains("office_join"));
        assert!(l.text.get("office_note").is_some_and(|t| t.contains("เจ้าของเครื่อง")), "told why");
    }

    /// phaid's answers in words people read: the Server's refusals, the way there, phaid itself.
    #[test]
    fn office_words() {
        assert!(office_error("refused (wrong-pin): the PIN is wrong").starts_with("PIN ไม่ถูกต้อง"));
        assert!(office_error("refused (no-pin): no PIN is open").contains("เปิดรับเครื่องใหม่"));
        assert!(office_error("server-changed: another key answers at that address").contains("กุญแจอื่น"));
        assert!(office_error("10.0.0.9:7419: Connection refused (os error 111)").starts_with("ติดต่อเซิร์ฟเวอร์ไม่ได้"));
        assert!(office_error("phai.local: failed to lookup address information").starts_with("ติดต่อเซิร์ฟเวอร์ไม่ได้"));
        assert!(office_error("not-joined: this machine is in no office").contains("ไม่ได้อยู่ในออฟฟิศ"));
        assert!(office_error("something new").starts_with("ทำไม่สำเร็จ"));
        let v = phai_json::parse(r#"{"servers":[{"name":"phai-office","address":"192.168.1.20","version":"0.1.0"},{"name":"x"},{"name":"old","address":"10.0.0.2","version":""}]}"#).unwrap();
        assert_eq!(servers_found(&v), vec![("192.168.1.20".into(), "phai-office".into(), "192.168.1.20 · เซิร์ฟเวอร์ไผ่ 0.1.0".into()), ("10.0.0.2".into(), "old".into(), "10.0.0.2".into())]);
        assert!(servers_found(&phai_json::parse("{}").unwrap()).is_empty());
        assert!(office_doing(Some((true, "phai-office"))).contains("phai-office"));
    }

    /// เข้ารหัสดิสก์: what shows in each state and step, and what it says.
    #[test]
    fn disk_page() {
        let shown = |d: &Disk| {
            let mut l = Live::default();
            let v = View { page: DISK, disk: d.clone(), lines: disk_lines(d), ..Default::default() };
            refresh(&mut l, &v);
            DISK_PAGE.iter().filter(|id| !l.hidden.contains(**id)).map(|s| s.to_string()).collect::<Vec<_>>()
        };
        let mut d = Disk { state: "off".into(), may: true, ..Default::default() };
        let s = shown(&d);
        assert!(s.contains(&"disk_on".into()) && !s.contains(&"disk_off".into()) && !s.contains(&"disk_qr".into()), "{s:?}");
        assert!(!s.contains(&"disk_bkey".into()), "phaid has not said the backups lack a key");
        // the backups without a recovery key (backup-format.md 6): a button for one, and why
        d.backup_key = Some(false);
        assert!(shown(&d).contains(&"disk_bkey".into()));
        assert!(disk_lines(&d)[1].contains("ไฟล์สำรอง"));
        d.backup_key = Some(true);
        assert!(!shown(&d).contains(&"disk_bkey".into()));
        let mut on = Disk { state: "on".into(), may: true, backup_key: Some(false), ..Default::default() };
        assert!(disk_lines(&on)[1].contains("ทำกุญแจกู้คืนใหม่"));
        disk_state(&mut on, &phai_json::parse(r#"{"state":"on","backup_recovery":true}"#).unwrap());
        assert_eq!(on.backup_key, Some(true));
        d.backup_key = None;
        d.step = DiskStep::Key(DiskFor::Encrypt);
        d.key = "000011-000022-000033-000044-000055-000066-000077-051260".into();
        let s = shown(&d);
        assert!(s.contains(&"disk_qr".into()) && s.contains(&"key_kept".into()) && s.contains(&"key_text2".into()) && !s.contains(&"disk_on".into()), "{s:?}");
        d.step = DiskStep::Password(DiskFor::Encrypt);
        let s = shown(&d);
        assert!(s.contains(&"disk_pass2".into()) && s.contains(&"disk_go".into()) && !s.contains(&"disk_qr".into()), "{s:?}");
        d.step = DiskStep::Password(DiskFor::Decrypt);
        assert!(!shown(&d).contains(&"disk_pass2".into()), "one box to turn it off");
        // waiting on phaid: no button to press twice
        d.busy = true;
        assert!(!shown(&d).iter().any(|id| id.starts_with("disk_go") || id == "disk_back"));
        d = Disk { state: "on".into(), may: true, ..Default::default() };
        let s = shown(&d);
        assert!(s.contains(&"disk_off".into()) && s.contains(&"disk_newkey".into()));
        d.state = "restart".into();
        assert!(shown(&d).contains(&"disk_restart".into()));
        assert!(!disk_lines(&d)[1].is_empty(), "the tile beside line 1 never stands alone");
        // a TPM (ข6): what the two lines say once it is on
        let mut t = Disk { state: "on".into(), tpm: "sealed".into(), may: true, ..Default::default() };
        assert!(disk_lines(&t)[0].contains("TPM"));
        t.tpm = "next".into();
        assert!(disk_lines(&t)[1].contains("ครั้งหน้า"));
        disk_state(&mut t, &phai_json::parse(r#"{"state":"on","tpm":"sealed"}"#).unwrap());
        assert_eq!(t.tpm, "sealed");
        disk_state(&mut t, &phai_json::parse(r#"{"state":"on"}"#).unwrap());
        assert_eq!(t.tpm, "");
        assert_eq!(saved_note("/media/tester/PHAIUSB/phai-recovery-phai-server-20261216.txt"), "บันทึกลง USB PHAIUSB แล้ว เก็บไว้แยกจากเครื่อง แล้วกด เก็บแล้ว");
        assert!(saved_note("/media/t/0123456789abcdef0123456789/k.txt").contains("0123456789abcde…"));
        assert!(saved_note("").starts_with("บันทึกลง USB แล้ว"));
        d = Disk { state: "working".into(), permille: 371, seconds_left: 1250, may: true, ..Default::default() };
        let s = shown(&d);
        assert!(s.contains(&"disk_bar".into()) && !s.iter().any(|id| id.starts_with("disk_o")), "{s:?}");
        assert_eq!(disk_lines(&d)[0], "กำลังเข้ารหัส 37 % · เหลือราว 21 นาที");
        d.decrypting = true;
        assert!(disk_lines(&d)[0].starts_with("กำลังถอดการเข้ารหัส 37 %"));
        // someone who may not: told why, nothing to press
        d = Disk { state: "off".into(), ..Default::default() };
        let s = shown(&d);
        assert!(!s.contains(&"disk_on".into()) && s.contains(&"disk_note".into()));
        d.failed = "resize2fs: no room".into();
        assert!(disk_lines(&d)[1].contains("resize2fs: no room"));
        assert_eq!(time_left(0), "");
        assert_eq!(time_left(30), " · เหลือไม่ถึงนาที");
        assert_eq!(time_left(7200), " · เหลือราว 2 ชั่วโมง");
        let mut d = Disk::default();
        disk_state(&mut d, &phai_json::parse(r#"{"state":"working","permille":5000,"seconds_left":-3,"direction":"decrypt"}"#).unwrap());
        assert_eq!((d.state.as_str(), d.permille, d.seconds_left, d.decrypting), ("working", 1000, 0, true));
    }
}
